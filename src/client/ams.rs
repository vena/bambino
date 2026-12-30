#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::ToString;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use crate::ams::ids::{
    AMS_3H_SLOTS, AMS_3H_UNIT_ID, AMS_3P_SLOTS, AMS_3P_UNIT_ID, AMS_EXTERNAL_SPOOL_DEPUTY_ID,
    AMS_SLOTS_PER_UNIT, SLOT_UNLOAD, VALID_AMS_IDS_TEXT, is_ams_3p_id, is_bus_unit_id,
    is_external_spool_id, is_rack_unit_id, is_unit_slot, is_valid_ams_id, normalize_ams_unit_id,
    wire_ams_id,
};
use crate::ams::{LoadExtruderRequirement, load_extruder_requirement};
use crate::diagnostics::{ExtrusionCaliGetRequest, ExtrusionCaliGetResponse, KProfileEntry};
use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::commands::{
    AmsControlOp, AmsControlRequest, AmsGetSlotsRfidRequest, AmsUserOption, AmsUserSettingRequest,
    ChangeTemps, FilamentSpec, SetFilamentWeightRequest, TrayFilamentDetails,
};
use crate::types::VersionInfo;
use crate::types::telemetry::bits::{AMS_FILAMENT_TAB_AUTO_READ_RFID, hex_bit};

use super::MqttView;
use super::{
    AckExpectation, CommandHandle, CommandOutcome, ControlAccess, PrinterClient, Telemetry,
};

use crate::quirks::Support;
use crate::types::telemetry::{AmsTray, AmsUnitModel, NozzleInfo};

/// Diameter the Developer Mode test asks about when the printer has reported none.
///
/// BambuStudio falls back to the same one for a model that lists no diameters [REF-DIAG-KPROF].
const DEFAULT_NOZZLE_DIAMETER: &str = "0.4";

/// How long the Developer Mode test waits for its reply; a P1S answers other commands in 13-57 ms.
const DEVELOPER_MODE_TEST_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(1);

/// `change_filament` slot meaning "load from the single-nozzle external spool".
const SLOT_EXTERNAL_LOAD: u8 = 254;

/// AMS 3H tray `state` (low bits) meaning the filament is in the hotend; `26` is a spool held at
/// the AMS inlet.
///
/// From bambuddy's `_RACK_TRAY_IN_HOTEND` and `rack_loaded_slots` (`bambu_mqtt.py`), taken from an
/// H3C capture.
const AMS_3H_TRAY_STATE_IN_HOTEND: u32 = 27;

/// Mask for the low five bits of a tray `state`, which [`AMS_3H_TRAY_STATE_IN_HOTEND`] is compared
/// against.
///
/// **Inferred, not verified.** ha-bambulab's `MOCK-H3C.json` reports `283` (`0x100 | 27`) on
/// loaded trays, and BambuStudio reads bits 5-7 of `state` as `remain_fetch_status`
/// (`ParseAmsTrayInfo`, `DevFilaSystem.cpp`), so bambuddy's exact `== 27` would miss such a
/// tray.
const TRAY_STATE_LOW_BITS_MASK: u32 = 0x1F;

/// `print.cfg` bit 1: read RFID on startup (`SetDetectOnPowerupEnabled`, `MachineObject::parse_new_info`).
const CFG_AMS_READ_ON_STARTUP: u32 = 1;
/// `print.cfg` bit 0: read the RFID tag on spool insert (`SetDetectOnInsertEnabled`).
const CFG_AMS_READ_ON_INSERT: u32 = 0;
/// `print.cfg` bit 17: update remaining capacity (`SetDetectRemainEnabled`).
const CFG_AMS_REMAINING_CAPACITY: u32 = 17;

/// Whether a tray's `tag_uid` has a non-zero digit, which is BambuStudio's test for a Bambu spool.
///
/// `DevFilaSystem::IsBBL_Filament` (`DevFilaSystem.cpp`): an empty tag, or one of only `0`s, is
/// not.
fn is_bambu_spool(tray: &AmsTray) -> bool {
    tray.tag_uid
        .as_deref()
        .is_some_and(|tag| tag.chars().any(|c| c != '0'))
}

/// `cali_idx` that selects no stored K-profile, so the slot uses the default K.
///
/// BambuStudio's `AMSMaterialsSetting::save_pa_profile_selection` and `reset_calibration` send it.
const CALI_IDX_DEFAULT_K: i32 = -1;

/// What [`PrinterClient::set_tray_filament_with_k_profile`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayFilamentWithKProfile {
    /// The printer's answer to the filament setting.
    pub setting: CommandOutcome,
    /// The K-profile selection, sent only when `setting` is `CommandOutcome::Accepted`.
    ///
    /// Its own outcome is still to come, from [`poll_telemetry`](PrinterClient::poll_telemetry)
    /// or [`await_ack`](PrinterClient::await_ack).
    pub selection: Option<CommandHandle>,
}

/// `ams.tray_now` value meaning no filament is loaded to the toolhead.
const AMS_TRAY_NOW_UNLOADED: &str = "255";

impl<
    MqttRawIO,
    MqttTls,
    MqttFactory,
    Timer,
    FtpsRawIO,
    FtpsTls,
    FtpsFactory,
    CameraRawIO,
    CameraTls,
    CameraFactory,
>
    PrinterClient<
        MqttRawIO,
        MqttTls,
        MqttFactory,
        Timer,
        FtpsRawIO,
        FtpsTls,
        FtpsFactory,
        CameraRawIO,
        CameraTls,
        CameraFactory,
    >
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
{
    /// Triggers a filament load or unload sequence on a physical AMS unit or external spool [REF-AMS-MAP].
    ///
    /// * `ams_id`: AMS unit index (`0..=3`), AMS-HT unit bus ID (`128..=135`), an A2L-attached
    ///   AMS Lite (`6` as telemetry reports it, or its physical `16`), or `254`/`255` for
    ///   external spool (IDEX Ext-L/Ext-R or single-nozzle, respectively). The H3C and P3C also
    ///   take their per-dock external inputs, `247..=253` and `249..=253`
    ///   ([`ModelQuirks::external_spool_ids`](crate::quirks::ModelQuirks::external_spool_ids)).
    ///   The H3C's AMS 3H is unit `32`; the P3C's AMS 3P is unit `33`.
    /// * `slot_id`: Slot within the AMS (`0..=3`, `0..=8` on the AMS 3H, `0..=6` on the AMS 3P), `254` for a
    ///   single-nozzle external-spool load, or `255` to unload/retract (see `ams_change_filament`
    ///   examples in `reference/05_materials_ams.md` §5.3 [REF-AMS-MAP]). A `255` unload on the
    ///   rack AMS (unit `32` or `33`) is the plain sentinel and does not name a slot; use
    ///   [`unload_rack_ams_slot`](Self::unload_rack_ams_slot).
    /// * `curr_temp` / `tar_temp`: Nozzle temperatures (`-1` = let firmware decide).
    ///
    /// The wire's `target` field is derived, not caller-supplied — see
    /// [`AmsChangeFilamentRequest::load`](crate::mqtt::AmsChangeFilamentRequest::load).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for an address no unit answers to, or for a load with
    /// `extruder_id` `None` when [`load_extruder_requirement`](Telemetry::load_extruder_requirement)
    /// is [`Required`](LoadExtruderRequirement::Required). [`Error::InvalidState`] for any load
    /// while it is [`SwitchNotSetUp`](LoadExtruderRequirement::SwitchNotSetUp). Nothing is
    /// published in either case.
    ///
    /// **A load on the AMS 3P (unit `33`) is accepted, but the printer then asks for the filament
    /// to be fed in by hand.** BambuStudio's `devAmsTypeUtil::CanAutoFeed` is false for `ZMULTI_B`,
    /// while bambuddy's `ams_load_filament` sends the load anyway (tested on a P3C). Either rack
    /// unit's unload ends with a hand pull; see
    /// [`unload_rack_ams_slot`](Self::unload_rack_ams_slot).
    ///
    /// `extruder_id` names the hotend a load feeds: `Some(0)` for right/main, `Some(1)` for
    /// left/deputy. Ask [`load_extruder_requirement`](Telemetry::load_extruder_requirement) which a
    /// load needs. Without a Filament Track Switch, pass `None`: the firmware derives the
    /// hotend from the AMS's own extruder binding, and the payload is byte-identical to the
    /// pre-switch form. With a switch (an H2C, for example) every AMS can reach either hotend,
    /// and the firmware **discards a load without `extruder_id` in silence**, so such a load is
    /// refused here instead. A load while the requirement is still
    /// [`Unknown`](LoadExtruderRequirement::Unknown) is published as given. An unload
    /// (`slot_id` `255`) needs no `extruder_id`: neither BambuStudio nor bambuddy sends one,
    /// with or without a switch.
    pub async fn change_filament(
        &mut self,
        ams_id: u8,
        slot_id: u8,
        curr_temp: i32,
        tar_temp: i32,
        extruder_id: Option<u8>,
    ) -> Result<CommandHandle, Error> {
        // The model's own external inputs: `247..=255` on the H3C, `249..=255` on the
        // P3C, `254..=255` elsewhere.
        let is_external = self.quirks().is_external_spool_id(ams_id);
        let slot_valid = match slot_id {
            SLOT_UNLOAD => true,
            // Only meaningful as the external-spool load sentinel. The reference documents an
            // AMS-HT slot only as `{"ams_id": ams_id, "slot_id": 0}`
            // (`reference/05_materials_ams.md` §5.3), so (130, 254) is not a load. Kept to the
            // model-free 254/255: what a load from a rack's other inputs sends is unrecorded.
            SLOT_EXTERNAL_LOAD => is_external_spool_id(ams_id),
            // An external holder takes the local slot range too; a bus unit only its own slots,
            // which for a single-slot AMS-HT is just 0 (#357), matching `resolve_global_tray_id`.
            slot if is_external => slot < AMS_SLOTS_PER_UNIT,
            slot => is_unit_slot(ams_id, slot),
        };
        if !(is_valid_ams_id(ams_id) || is_external) || !slot_valid {
            return Err(Error::InvalidArgument(
                format!(
                    "change_filament: ams_id {ams_id} slot_id {slot_id} is not a load or unload \
                     address (ams_id {VALID_AMS_IDS_TEXT}; slot 0..=3, 0 on AMS-HT, 254 for an \
                     external spool, 255 to unload)"
                )
                .into(),
            ));
        }

        if slot_id != SLOT_UNLOAD {
            match self.telemetry().load_extruder_requirement() {
                LoadExtruderRequirement::Required if extruder_id.is_none() => {
                    return Err(Error::InvalidArgument(
                        "change_filament: a Filament Track Switch is installed, so a load must \
                         name its hotend (extruder_id Some(0) or Some(1)); without one the \
                         firmware discards it"
                            .into(),
                    ));
                }
                LoadExtruderRequirement::SwitchNotSetUp => {
                    return Err(Error::InvalidState(
                        "change_filament: the Filament Track Switch is not set up (an AMS is \
                         not bound to one of its inlets); set it up on the printer"
                            .into(),
                    ));
                }
                _ => {}
            }
        }

        let ams_id = wire_ams_id(ams_id);
        let temps = ChangeTemps {
            current: curr_temp,
            target: tar_temp,
        };
        self.dispatch(|seq| {
            if slot_id == SLOT_UNLOAD {
                crate::mqtt::AmsChangeFilamentRequest::unload(ams_id, temps, extruder_id, seq)
            } else {
                crate::mqtt::AmsChangeFilamentRequest::load(
                    ams_id,
                    slot_id,
                    temps,
                    extruder_id,
                    seq,
                )
            }
        })
        .await
    }

    /// Answers the filament-load prompt with "it came out of the nozzle, continue" (`ams_control` `done`).
    ///
    /// After loading an external spool the printer stops and asks whether filament came out of the
    /// nozzle: `print_error` `07FF_8007`, or `07FE_8007` for the left/deputy hotend (ha-bambulab
    /// `FILAMENT_LOAD_CONFIRMATION_ERRORS`). It waits there for this or
    /// [`retry_filament_load`](Self::retry_filament_load). BambuStudio's error dialog
    /// (`DeviceErrorDialog::on_button_click`, `FILAMENT_EXTRUDED` and `DBL_CHECK_DONE`), bambuddy
    /// and ha-bambulab all send it.
    ///
    /// Not gated on the prompt being up: what the printer does with it at another time is
    /// unrecorded.
    pub async fn confirm_filament_loaded(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(|seq| AmsControlRequest::new(AmsControlOp::Done, seq))
            .await
    }

    /// Answers the filament-load prompt with "not extruded yet, retry" (`ams_control` `resume`).
    ///
    /// The other answer to the prompt described on
    /// [`confirm_filament_loaded`](Self::confirm_filament_loaded); push the filament forward
    /// slightly first, as the prompt says. BambuStudio's dialog sends the same `resume` for its
    /// Continue and "problem solved" retry buttons, so outside this prompt it resumes whatever AMS
    /// step is waiting.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when the job may only be resumed at the printer, as for
    /// [`resume_print`](Self::resume_print). Nothing is published.
    pub async fn retry_filament_load(&mut self) -> Result<CommandHandle, Error> {
        self.core.mqtt.check_remote_resume("retry_filament_load")?;
        self.dispatch(|seq| AmsControlRequest::new(AmsControlOp::Resume, seq))
            .await
    }

    /// Abandons the filament load or change in progress (`ams_control` `abort`).
    ///
    /// BambuStudio sends it from its filament-change stop button, after asking "Exit the filament
    /// loading process?" (`StatusBasePanel::on_fila_change_abort`), from its error dialog's abort
    /// button, and to quit a stuck extruder switch (`DevExtderSystem::CtrlQuitSwitching`). bambuddy
    /// sends it for the same error-dialog button. This method does not ask, and is not gated on a
    /// change being in progress.
    ///
    /// It is not [`stop_print`](Self::stop_print): what it does to a running print is unrecorded.
    pub async fn abort_filament_change(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(|seq| AmsControlRequest::new(AmsControlOp::Abort, seq))
            .await
    }

    /// Retracts one slot of a rack AMS: the H3C's AMS 3H (unit `32`) or the P3C's AMS 3P (unit `33`).
    ///
    /// Sends `slot_id` as `255 - slot_id`. [`change_filament`](Self::change_filament) with
    /// `slot_id` `255` sends the plain unload sentinel, which the firmware reads as "unload
    /// whatever is loaded"; a rack AMS slot needs the `255 - slot` encoding so that slot's own
    /// feeder retracts. BambuStudio's web device page does this for every AMS slot and keeps
    /// `255` only for an external spool (`PageFilament.cpp` `s_command_unload_filament`,
    /// `ViewModelActions.cpp` `command_unload_slot`), and its multi-slot unload encodes units
    /// `32` and `33` alike (`MachineObject::command_multi_slot_ams_change_filament`,
    /// `DeviceManager.cpp`). bambuddy sends it for the AMS 3H (tested on an H3C) and the AMS 3P
    /// (tested on a P3C) (`bambu_mqtt.py` `_rack_change_filament`). **Which other models need
    /// this encoding is unrecorded**, so no other unit has a method for it.
    ///
    /// **Neither unit can rewind the filament**, so the unload ends with pulling it out by hand
    /// (bambuddy's note on the same code). `extruder_id`, `curr_temp` and `tar_temp` are as for
    /// [`change_filament`](Self::change_filament).
    ///
    /// **Wire framing is unverified on hardware** (`slot_id` and `target` as above).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when `ams_id` is not a rack unit (`32` or `33`) or `slot_id` is
    /// not one of that unit's slots (`0..=8` on the AMS 3H, `0..=6` on the AMS 3P).
    pub async fn unload_rack_ams_slot(
        &mut self,
        ams_id: u8,
        slot_id: u8,
        curr_temp: i32,
        tar_temp: i32,
        extruder_id: Option<u8>,
    ) -> Result<CommandHandle, Error> {
        if !is_rack_unit_id(ams_id) || !is_unit_slot(ams_id, slot_id) {
            return Err(Error::InvalidArgument(
                format!(
                    "unload_rack_ams_slot: ams_id {ams_id} slot_id {slot_id} is not a rack AMS \
                     slot (ams_id {AMS_3H_UNIT_ID} (AMS 3H) slot 0..={}, ams_id {AMS_3P_UNIT_ID} \
                     (AMS 3P) slot 0..={})",
                    AMS_3H_SLOTS - 1,
                    AMS_3P_SLOTS - 1,
                )
                .into(),
            ));
        }
        let temps = ChangeTemps {
            current: curr_temp,
            target: tar_temp,
        };
        self.dispatch(|seq| {
            crate::mqtt::AmsChangeFilamentRequest::unload_slot(
                ams_id,
                slot_id,
                temps,
                extruder_id,
                seq,
            )
        })
        .await
    }

    /// Unloads every rack AMS slot (AMS 3H unit `32`, AMS 3P unit `33`) whose filament is in a hotend.
    ///
    /// Reads cached telemetry, so poll it first. How a slot is found differs by unit:
    ///
    /// * **AMS 3H:** the cached tray `state & 0x1F` is `27` (in the hotend); `26`, a spool held at
    ///   the AMS inlet, does not count. The low-five-bit mask is inferred, not verified (see
    ///   `TRAY_STATE_LOW_BITS_MASK`): the H3C capture in ha-bambulab's `MOCK-H3C.json` reports
    ///   `283`, and bambuddy compares `== 27` exactly.
    /// * **AMS 3P:** the tray `state` is never read, because the AMS 3P reports low bits `27` on
    ///   every slot, loaded or not (bambuddy's `test_p3c_ams3p.py` `FRAME`: `283` loaded, `27`
    ///   empty, so the mask cannot tell them apart either). A slot counts when a cached
    ///   `device.nozzle.info[]` entry's [`snow`](crate::types::telemetry::NozzleInfo::snow) names it
    ///   ([`current_ams_slot`](crate::types::telemetry::NozzleInfo::current_ams_slot)), as
    ///   bambuddy's `rack_slot_in_hotend` does (tested on a P3C).
    ///
    /// One slot is sent as a plain `ams_change_filament` ([`unload_rack_ams_slot`](Self::unload_rack_ams_slot)'s
    /// request, `-1` temperatures, no `extruder_id`), as BambuStudio falls back to for a single
    /// slot. Two or more are sent as one `multi_slot_ams_change_filament` with the entries in
    /// ascending (unit, slot) order.
    ///
    /// **Neither unit can rewind the filament**, so the printer asks for the end of each to be
    /// pulled out by hand (bambuddy). **Wire framing is unverified on hardware.**
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when no rack AMS slot reports filament in a hotend, including when
    /// no AMS snapshot, no rack unit, or (for the AMS 3P) no `device.nozzle` has been observed;
    /// nothing is published.
    pub async fn unload_all_rack_ams_slots(&mut self) -> Result<CommandHandle, Error> {
        let mut entries: Vec<(u8, u8)> = Vec::new();
        if let Some(ams) = self.telemetry().ams() {
            let in_hotend_3h = ams
                .unit(AMS_3H_UNIT_ID)
                .and_then(|unit| unit.tray.as_deref())
                .unwrap_or_default()
                .iter()
                .filter(|tray| {
                    tray.state.is_some_and(|s| {
                        s & TRAY_STATE_LOW_BITS_MASK == AMS_3H_TRAY_STATE_IN_HOTEND
                    })
                })
                .filter_map(|tray| tray.slot());
            entries.extend(in_hotend_3h.map(|slot| (AMS_3H_UNIT_ID, slot)));
            if ams.unit(AMS_3P_UNIT_ID).is_some() {
                let nozzles = self
                    .telemetry()
                    .device()
                    .and_then(|device| device.nozzle.as_ref())
                    .and_then(|nozzle| nozzle.info.as_deref())
                    .unwrap_or_default();
                entries.extend(
                    nozzles
                        .iter()
                        .filter_map(NozzleInfo::current_ams_slot)
                        .filter(|&(unit, _)| is_ams_3p_id(unit)),
                );
            }
        }
        entries.retain(|&(unit, slot)| is_unit_slot(unit, slot));
        entries.sort_unstable();
        entries.dedup();
        match entries.as_slice() {
            [] => Err(Error::InvalidState(
                "no rack AMS slot reports filament in a hotend".into(),
            )),
            &[(unit, slot)] => {
                self.dispatch(|seq| {
                    crate::mqtt::AmsChangeFilamentRequest::unload_slot(
                        unit,
                        slot,
                        ChangeTemps::FIRMWARE,
                        None,
                        seq,
                    )
                })
                .await
            }
            _ => {
                self.dispatch(|seq| {
                    crate::mqtt::MultiSlotAmsChangeFilamentRequest::unload(&entries, seq)
                })
                .await
            }
        }
    }

    /// Derives an `ams_mapping2` for `filaments` from the cached AMS telemetry, as BambuStudio does before every send; does no I/O.
    ///
    /// `filaments` is the plate's filament list, from
    /// [`ProjectRead::plate_filaments`](crate::ftps::project::ProjectRead::plate_filaments) from
    /// [`read_project`](crate::ftps::project::read_project) on a file the caller holds, or built by the caller. The whole result goes to
    /// [`PrintJobConfig::with_ams_mapping_result`](crate::mqtt::PrintJobConfig::with_ams_mapping_result).
    /// `ams()`, `vir_slot()` (the external spools of a dual-nozzle model, H3C or P3C; a single-nozzle
    /// model never maps to its own), `filament_switch_installed()` on a dual-nozzle model, and, on
    /// an H3C or P3C, `device().nozzle` (which slots each rack hotend reaches) are what it matches
    /// against, so poll telemetry first: with none cached,
    /// every filament is unmatched, which is not an error. The rack path is single-source
    /// (BambuStudio) and unverified on hardware.
    ///
    /// **[`start_print`](Self::start_print) refuses a result with an
    /// [`unmatched`](crate::ams::AmsMappingResult::unmatched) filament**, with no override, as
    /// BambuStudio's send does (`DevMappingUtil::is_valid_mapping_result`, `DevMapping.cpp`).
    /// Check it first to say which filament is missing; the user's own mapping goes through
    /// [`with_ams_mapping2`](crate::mqtt::PrintJobConfig::with_ams_mapping2), and printing from
    /// the external spool is chosen with
    /// [`external_spool`](crate::mqtt::PrintJobConfig::external_spool).
    /// [`derive_ams_mapping`](crate::ams::derive_ams_mapping) has the match rules and where they
    /// differ from BambuStudio.
    #[must_use]
    pub fn derive_ams_mapping(
        &self,
        filaments: &crate::ftps::project::PlateFilaments,
    ) -> crate::ams::AmsMappingResult {
        crate::ams::derive_ams_mapping(
            filaments,
            self.telemetry().ams(),
            self.telemetry().vir_slot().unwrap_or(&[]),
            crate::ams::MappingNozzles::for_model(
                self.quirks().nozzle_layout(),
                self.telemetry()
                    .device()
                    .and_then(|device| device.nozzle.as_ref()),
                self.telemetry().filament_switch_installed(),
            ),
        )
    }

    /// Scans proprietary RFID tag properties on a specific AMS tray [REF-AMS-MAP].
    ///
    /// * `ams_id`: AMS unit index (`0..=3`), AMS-HT unit bus ID (`128..=135`), or an A2L-attached
    ///   AMS Lite (`6` or its physical `16`; sent as `16`). Only
    ///   documented against a physical bus unit (`reference/03_mqtt_telemetry.md`
    ///   `ams_get_rfid` example) — external spools have no RFID reader node, so no
    ///   external-spool sentinel value applies here.
    /// * `slot_id`: Slot within the AMS (`0..=3`).
    ///
    /// **Two commands, chosen by firmware payload format** — BambuStudio's selector
    /// (`StatusPanel.cpp`). The MQTT transport is the same either way. A printer whose
    /// telemetry shows BambuStudio's "np" format
    /// ([`PrinterTelemetry::reports_np_format`](crate::types::PrinterTelemetry::reports_np_format))
    /// gets `ams_get_rfid`; one whose `push_status` frames don't gets the G-code
    /// `M620 R<global tray>` (`command_ams_refresh_rfid`, `DeviceManager.cpp`), since
    /// older firmware acks `ams_get_rfid` and does nothing. Before any telemetry has arrived the
    /// format is unknown and `ams_get_rfid` is sent — call
    /// [`poll_telemetry()`](Self::poll_telemetry) first on older firmware.
    ///
    /// **Refused while filament is loaded to the toolhead**, because the scan feeds filament to
    /// the reader: returns [`Error::InvalidState`] when the cached `ams.tray_now` is anything but
    /// `255` (unloaded), matching bambuddy (`bambu_mqtt.py`). BambuStudio refuses the
    /// same case with a dialog (`StatusPanel.cpp`). An unobserved `tray_now` passes.
    pub async fn scan_rfid(&mut self, ams_id: u8, slot_id: u8) -> Result<CommandHandle, Error> {
        // `is_unit_slot` keeps AMS-HT to its single slot (#357); without that the np path
        // published a nonexistent slot while the legacy path's `resolve_global_tray_id` rejected
        // the same input.
        if !is_bus_unit_id(ams_id) || !is_unit_slot(ams_id, slot_id) {
            return Err(Error::InvalidArgument(
                format!(
                    "scan_rfid: ams_id {ams_id} slot_id {slot_id} is not an AMS slot (ams_id 0..=3, \
                     6 or 16, 128..=135; slot 0..=3, 0 on AMS-HT)"
                )
                .into(),
            ));
        }
        if self
            .telemetry()
            .ams()
            .and_then(|ams| ams.tray_now.as_deref())
            .is_some_and(|tray_now| tray_now != AMS_TRAY_NOW_UNLOADED)
        {
            return Err(Error::InvalidState(
                "filament is loaded to the toolhead — unload it before scanning RFID".into(),
            ));
        }

        if self.core.mqtt.cache.last_np_format == Some(false) {
            let global_tray =
                crate::ams::resolve_global_tray_id(normalize_ams_unit_id(ams_id), slot_id)
                    .ok_or_else(|| {
                        Error::ProtocolViolation(
                            "AMS address has no global tray index for M620 R".into(),
                        )
                    })?;
            let gcode = format!("M620 R{global_tray}");
            return self
                .dispatch(|seq| crate::mqtt::GCodeRequest::new(&gcode, seq))
                .await;
        }

        let ams_id = i32::from(wire_ams_id(ams_id));
        let slot_id = i32::from(slot_id);
        self.dispatch(|seq| crate::mqtt::AmsGetRfidRequest::new(ams_id, slot_id, seq))
            .await
    }

    /// Asks an AMS 3P to read the RFID tag of every slot now (`ams_get_slots_rfid`, `mode: 1`).
    ///
    /// Only the AMS 3P (unit `33`) is accepted: BambuStudio sends this command only to a
    /// `ZMULTI_B` unit, the AMS 3P's type. Other units are read one slot at a time with
    /// [`scan_rfid`](Self::scan_rfid). On a P3C the AMS 3P reads tags only on request, so this
    /// is how a loaded spool's tag is refreshed. The tags arrive in the next AMS push.
    ///
    /// Single-source (BambuStudio's `command_ams_read_all`); no ack evidence, so the command is
    /// not ack-correlated and the handle settles on publish. Wire framing is unverified on
    /// hardware.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for any `ams_id` but `33`; nothing is published.
    pub async fn read_ams_rfid_tags(&mut self, ams_id: u8) -> Result<CommandHandle, Error> {
        if !is_ams_3p_id(ams_id) {
            return Err(Error::InvalidArgument(
                format!(
                    "read_ams_rfid_tags: ams_id {ams_id} is not an AMS 3P (ams_id {AMS_3P_UNIT_ID}); \
                     use scan_rfid to read one slot of another unit"
                )
                .into(),
            ));
        }
        let ams_id = i32::from(ams_id);
        self.dispatch(|seq| AmsGetSlotsRfidRequest::read_all(ams_id, seq))
            .await
    }

    /// Changes one of the AMS-wide options `ams_user_setting` carries, keeping the other two at their reported values.
    ///
    /// The command always sends all three, so the other two are read from telemetry: the
    /// `print.cfg` bit when the printer has sent `cfg` (bit 1 startup, bit 0 insert, bit 17
    /// remaining capacity), else the `ams` object's `power_on_flag`, `insert_flag` or
    /// `calibrate_remain_flag`. These are BambuStudio's two sources for the same values
    /// (`MachineObject::parse_new_info`, `DevFilaSystemParser::ParseV1_0`). The `ams` flags are
    /// named for other things elsewhere in this crate; BambuStudio reads them as these options.
    ///
    /// Applies to every AMS (`ams_id: -1`). `filament_tab_auto_read_rfid` is not sent. Single-source
    /// (BambuStudio's `command_ams_user_settings`), no ack evidence, wire framing unverified on
    /// hardware. Read the result back from telemetry.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when either of the other two options has not been reported yet:
    /// sending a default for it would silently change the user's setting. Poll telemetry first.
    pub async fn set_ams_user_option(
        &mut self,
        option: AmsUserOption,
        enabled: bool,
    ) -> Result<CommandHandle, Error> {
        let (mut startup, mut insert, mut remain) = self.telemetry().reported_ams_user_options();
        // The option being changed needs no reported value; every other one does.
        let changed = match option {
            AmsUserOption::ReadOnStartup => &mut startup,
            AmsUserOption::ReadOnInsert => &mut insert,
            AmsUserOption::UpdateRemaining => &mut remain,
        };
        *changed = Some(enabled);
        let (Some(startup), Some(insert), Some(remain)) = (startup, insert, remain) else {
            return Err(Error::InvalidState(
                "set_ams_user_option: the printer has not reported the AMS's other options yet; \
                 poll telemetry first so they are sent back unchanged"
                    .into(),
            ));
        };
        self.dispatch(|seq| AmsUserSettingRequest::new(startup, insert, remain, seq))
            .await
    }

    /// Sets the AMS "filament tab auto read RFID" option, keeping the other three options as reported.
    ///
    /// Sends `ams_user_setting` with the three base options at their reported values (the same
    /// sources as [`set_ams_user_option`](Self::set_ams_user_option)) and
    /// `filament_tab_auto_read_rfid`, as BambuStudio's `AMSSetting::on_filament_tab_auto_read_rfid`
    /// does. Single-source, no ack evidence, wire framing unverified on hardware. Read the result
    /// back with [`filament_tab_auto_read_rfid`](Telemetry::filament_tab_auto_read_rfid).
    ///
    /// # Errors
    ///
    /// * [`Error::InvalidState`] when no AMS unit has been reported, or the other three options
    ///   have not been reported. Poll telemetry first.
    /// * [`Error::ModelMismatch`] when units were reported but none has `info` bit 32.
    pub async fn set_filament_tab_auto_read_rfid(
        &mut self,
        enabled: bool,
    ) -> Result<CommandHandle, Error> {
        match self.telemetry().ams_supports_filament_tab_auto_read_rfid() {
            None => {
                return Err(Error::InvalidState(
                    "set_filament_tab_auto_read_rfid: no AMS unit has been reported yet; poll \
                     telemetry first"
                        .into(),
                ));
            }
            Some(false) => {
                return Err(Error::ModelMismatch(
                    "set_filament_tab_auto_read_rfid: no AMS unit reports support (info bit 32)"
                        .into(),
                ));
            }
            Some(true) => {}
        }
        let (Some(startup), Some(insert), Some(remain)) =
            self.telemetry().reported_ams_user_options()
        else {
            return Err(Error::InvalidState(
                "set_filament_tab_auto_read_rfid: the printer has not reported the AMS's other \
                 options yet; poll telemetry first so they are sent back unchanged"
                    .into(),
            ));
        };
        self.dispatch(|seq| {
            AmsUserSettingRequest::new(startup, insert, remain, seq)
                .with_filament_tab_auto_read_rfid(enabled)
        })
        .await
    }

    /// Sets the filament type, colour and nozzle temperature window of an AMS slot or external spool [REF-AMS-MAP].
    ///
    /// Takes the unit and its **local** slot, as [`select_k_profile`](Self::select_k_profile)
    /// does; the wire's `tray_id` is derived by
    /// [`AmsFilamentSettingRequest::new`](crate::mqtt::AmsFilamentSettingRequest::new).
    ///
    /// * `ams_id`: AMS unit index (`0..=3`), AMS-HT unit bus ID (`128..=135`), an A2L-attached
    ///   AMS Lite (`6` or its physical `16`; sent as `16`), or an external spool (on the H3C
    ///   and P3C, any of their inputs, `247..=255` and `249..=255`).
    /// * `slot_id`: Slot within the unit (`0..=3`, `0` on AMS-HT), or `0` for an external spool.
    /// * `filament` / `details`: what to store; see [`FilamentSpec`] and
    ///   [`TrayFilamentDetails`]. For a plain material, `DryingMaterial::generic_filament().spec()`
    ///   ([`DryingMaterial`](crate::types::DryingMaterial)) gives the generic preset BambuStudio
    ///   writes, so the preset code needn't be guessed.
    ///
    /// **External-spool addressing cheat-sheet.** This command (`ams_filament_setting`) uses
    /// different `ams_id`/`tray_id` external-spool addressing than `extrusion_cali_sel`
    /// ([`select_k_profile`](Self::select_k_profile)) — do not reuse one rule for both:
    /// * `extrusion_cali_sel` — Single-Nozzle Platforms: `ams_id: 255` / `tray_id: 255`.
    ///   Dual-Nozzle IDEX: Ext-L requires `ams_id: 254` / `tray_id: 254`; Ext-R requires
    ///   `ams_id: 255` / `tray_id: 255`.
    /// * `ams_filament_setting` (this command) — Single-Nozzle Platforms: `ams_id: 255` /
    ///   `tray_id: 254`. Dual-Nozzle IDEX: both Ext-L (`ams_id: 254`) and Ext-R
    ///   (`ams_id: 255`) require `tray_id: 254`.
    ///
    /// So an external spool is `ams_id` `255` with `slot_id` `0` on every model, and `254` with
    /// `slot_id` `0` only on a model with more than one nozzle
    /// ([`physical_nozzle_count`](crate::quirks::ModelQuirks::physical_nozzle_count)). A
    /// single-nozzle model has only the main external spool, so `254` is refused there.
    ///
    /// **This does not change the slot's K-profile**, so the slot keeps the K value selected for
    /// the previous filament. Use
    /// [`set_tray_filament_with_k_profile`](Self::set_tray_filament_with_k_profile) to send both
    /// and wait for the first, or follow this command's ack with
    /// [`select_k_profile`](Self::select_k_profile), passing `cali_idx` `-1` for the default K.
    ///
    /// **The ack does not say the change took effect.** Read the tray back in the next AMS push:
    /// `tray_type`, `tray_color`, `tray_info_idx` and `nozzle_temp_min`/`nozzle_temp_max`. A P1S
    /// acks `success` while storing a corrupted colour (see
    /// [`AmsFilamentSettingRequest::with_color`](crate::mqtt::AmsFilamentSettingRequest::with_color)),
    /// and `reference/03_mqtt_telemetry.md` ("Effect Signals") lists this command's signal.
    ///
    /// **The printer refuses this in two situations where sending it again later works.** The
    /// refusal's `reason` is empty or meaningless, and this method doesn't check for either case:
    ///
    /// * The slot is feeding the running print (seen on a P3C and an A1 Mini). Send it again when
    ///   the print is over.
    /// * A filament load or purge is running (one report, P3C only). Outside a print, wait until
    ///   the main status in bits 8-15 of
    ///   [`PrinterTelemetry::ams_status`](crate::types::PrinterTelemetry::ams_status) is `0`, with
    ///   a time limit, then send it again. During a print it reads `3`, not `0`.
    ///
    /// See `reference/05_materials_ams.md` ("When `ams_filament_setting` Is Refused").
    ///
    /// **Poll a full status report before setting a colour.** A printer that reports `fun2` bit 23
    /// (the H3C does) keeps the slot's old colour unless the command also carries `cols`/`ctype`.
    /// They are added when
    /// [`Capabilities::manual_multi_color_support`](crate::client::Capabilities::manual_multi_color_support)
    /// is supported, which is unknown, and so treated as false, until the printer has reported
    /// `fun2`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for an address no unit answers to, or for an invalid
    /// `details.color`; nothing is published in either case.
    pub async fn set_tray_filament(
        &mut self,
        ams_id: u8,
        slot_id: u8,
        filament: FilamentSpec<'_>,
        details: TrayFilamentDetails<'_>,
    ) -> Result<CommandHandle, Error> {
        // The model's own external inputs, so a rack's per-dock inputs are addressable too. Studio's
        // `command_ams_filament_settings` gives them `tray_id` = the slot (0), not `254`, which is
        // what `AmsFilamentSettingRequest::new` derives.
        let address_valid = if self.quirks().is_external_spool_id(ams_id) {
            slot_id == 0
                && (ams_id != AMS_EXTERNAL_SPOOL_DEPUTY_ID
                    || self.quirks().physical_nozzle_count() > 1)
        } else {
            is_unit_slot(ams_id, slot_id)
        };
        if !address_valid {
            return Err(Error::InvalidArgument(
                format!(
                    "set_tray_filament: ams_id {ams_id} slot_id {slot_id} is not a filament \
                     address (ams_id 0..=3, 6 or 16, 128..=135; slot 0..=3, 0 on AMS-HT; or an \
                     external spool, slot 0: ams_id 255, or 254 on a model with two nozzles)"
                )
                .into(),
            ));
        }

        let ams_id = i32::from(wire_ams_id(ams_id));
        let slot_id = i32::from(slot_id);
        // Built before dispatch, with a placeholder sequence id the closure replaces, so an
        // invalid colour is refused before anything is sent.
        let mut request =
            crate::mqtt::AmsFilamentSettingRequest::new(ams_id, slot_id, filament, 0u64);
        if let Some(color) = details.color {
            request = if self
                .telemetry()
                .capabilities()
                .manual_multi_color_support()
                .is_supported()
            {
                request.with_color_list(color)?
            } else {
                request.with_color(color)?
            };
        }
        if let Some(sub_brands) = details.sub_brands {
            request = request.with_sub_brands(sub_brands);
        }
        if let Some(setting_id) = details.setting_id {
            request = request.with_setting_id(setting_id);
        }
        self.dispatch(|seq| {
            request.print.sequence_id = seq.into();
            request
        })
        .await
    }

    /// Sets a slot's filament, then selects the K-profile it prints with, as BambuStudio's AMS material dialog does.
    ///
    /// Sends [`set_tray_filament`](Self::set_tray_filament), waits for its ack as
    /// [`await_ack`](Self::await_ack) does, and on `CommandOutcome::Accepted` sends
    /// [`select_k_profile`](Self::select_k_profile). After any other outcome nothing more is sent
    /// and [`selection`](TrayFilamentWithKProfile::selection) is `None`, because the slot may
    /// still hold the old filament. That includes [`CommandOutcome::NoVerdict`]: P1S firmware
    /// 01.10.00.00 answers `ams_filament_setting` that way while refusing it (bambuddy #2732).
    /// BambuStudio sends the two back to back without waiting.
    ///
    /// * `ams_id`, `slot_id`, `filament`, `details`: as for
    ///   [`set_tray_filament`](Self::set_tray_filament). A single-nozzle model's external spool is
    ///   `255`.
    /// * `nozzle_diameter`: the diameter of the nozzle the slot feeds, for example `"0.4"`.
    /// * `profile`: an entry from [`get_k_profiles`](Self::get_k_profiles) stored for this
    ///   filament and nozzle, or `None` for the default K. The selection carries the entry's own
    ///   `filament_id`, which is not compared with `filament.preset`.
    ///
    /// **Blocks the caller's event loop for up to the command timeout.** An event loop that must
    /// not block sends the two commands itself.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] as for [`set_tray_filament`](Self::set_tray_filament), with
    /// nothing published. A transport error can come from either command or the wait between them,
    /// so after one, read the tray back to see whether the filament changed.
    pub async fn set_tray_filament_with_k_profile(
        &mut self,
        ams_id: u8,
        slot_id: u8,
        filament: FilamentSpec<'_>,
        details: TrayFilamentDetails<'_>,
        nozzle_diameter: &str,
        profile: Option<&KProfileEntry>,
    ) -> Result<TrayFilamentWithKProfile, Error> {
        // Checked here so a bad address is refused before the filament is changed.
        crate::diagnostics::kprofile::CaliSelAddress::new_for(self.quirks(), ams_id, slot_id)?;

        let handle = self
            .set_tray_filament(ams_id, slot_id, filament, details)
            .await?;
        let setting = self.await_ack(&handle).await?;
        let selection = if setting == CommandOutcome::Accepted {
            let (cali_idx, filament_id, rack_nozzle) = match profile {
                Some(entry) => (
                    entry.cali_idx,
                    entry.filament_id.as_str(),
                    entry.rack_nozzle(),
                ),
                None => (CALI_IDX_DEFAULT_K, filament.preset, None),
            };
            Some(
                self.select_k_profile(
                    ams_id,
                    slot_id,
                    cali_idx,
                    filament_id,
                    nozzle_diameter,
                    rack_nozzle,
                )
                .await?,
            )
        } else {
            None
        };
        Ok(TrayFilamentWithKProfile { setting, selection })
    }

    /// Sets a tray's spool weight and the weight left on it, as BambuStudio's AMS material dialog does.
    ///
    /// Takes the unit and its **local** slot, addressed as [`set_tray_filament`](Self::set_tray_filament)
    /// does.
    ///
    /// * `total`: the full spool weight in grams.
    /// * `remain`: the weight left in grams.
    ///
    /// The pair must satisfy BambuStudio's `DevFilamentWeight::Validate`: `remain <= total`, and
    /// both `1..=10000`, so a `remain` of `0` is refused. BambuStudio's dialog also caps `remain`
    /// at `1000` g on a Bambu RFID spool; that is an input limit, not a rule of the command, and
    /// is not enforced here.
    ///
    /// **Gated as BambuStudio's dialog is** (`AMSMaterialsSetting::can_edit_filament_weight`); see
    /// [`filament_weight_edit_support`](Telemetry::filament_weight_edit_support). BambuStudio
    /// offers it on the H3C and P3C only. Whether the tray holds a Bambu spool comes from its
    /// cached `tag_uid`; an uncached tray counts as not Bambu.
    /// Read the result back from the tray's `remain_g` and `tray_weight` in the next AMS push;
    /// the ack is not tracked.
    ///
    /// **On a slot with no filament set, set the filament first.** Send
    /// [`set_tray_filament`](Self::set_tray_filament) and wait for `CommandOutcome::Accepted`
    /// before this. BambuStudio does that for such a slot and drops the weight after any other
    /// answer (`DevFilaSystem::CtrlSetFilamentWeightAfter`). This method does not check it.
    ///
    /// **The printer may drop the weight when the spool is taken out**: bambuddy saw an untagged
    /// tray come back as `remain: -1`.
    ///
    /// BambuStudio and bambuddy send the same fields; bambino's own framing is unverified on
    /// hardware. An external spool is accepted because BambuStudio's dialog edits one with this
    /// command too, but its choice of `slot_id` is not verified; `0` is sent as for
    /// `ams_filament_setting`. bambuddy doesn't send this command for an external spool, because
    /// that addressing has not been captured.
    ///
    /// # Errors
    ///
    /// * [`Error::InvalidArgument`] for an address no unit answers to, or a weight pair that
    ///   breaks a rule above.
    /// * [`Error::ModelMismatch`] when the model doesn't support it, or the printer reports the
    ///   needed flag `false`.
    ///
    /// Nothing is published in any of these cases.
    pub async fn set_filament_weight(
        &mut self,
        ams_id: u8,
        slot_id: u8,
        total: i32,
        remain: i32,
    ) -> Result<CommandHandle, Error> {
        let address_valid = if self.quirks().is_external_spool_id(ams_id) {
            slot_id == 0
                && (ams_id != AMS_EXTERNAL_SPOOL_DEPUTY_ID
                    || self.quirks().physical_nozzle_count() > 1)
        } else {
            is_unit_slot(ams_id, slot_id)
        };
        if !address_valid {
            return Err(Error::InvalidArgument(
                format!(
                    "set_filament_weight: ams_id {ams_id} slot_id {slot_id} is not a tray address \
                     (ams_id 0..=3, 6 or 16, 128..=135; slot 0..=3, 0 on AMS-HT; or an external \
                     spool, slot 0: ams_id 255, or 254 on a model with two nozzles)"
                )
                .into(),
            ));
        }
        // Built before the gate and before dispatch, with a placeholder sequence id the closure
        // replaces, so an invalid weight pair is refused first and nothing is sent.
        let mut request = SetFilamentWeightRequest::new(
            i32::from(wire_ams_id(ams_id)),
            i32::from(slot_id),
            total,
            remain,
            0u64,
        )?;
        let rfid_spool = self
            .telemetry()
            .cached_tray(ams_id, slot_id)
            .is_some_and(is_bambu_spool);
        let support = self.telemetry().filament_weight_edit_support(rfid_spool);
        if !support.is_supported() {
            let reason = match support {
                Support::Reported(_) => format!(
                    "the printer reports no support for editing the weight of {} \
                     (support_filament_remain_edit{})",
                    if rfid_spool {
                        "a Bambu RFID spool"
                    } else {
                        "this tray"
                    },
                    if rfid_spool { "_rfid" } else { "" },
                ),
                Support::Inferred(_) | Support::Assumed(_) => format!(
                    "BambuStudio doesn't offer editing a tray's weight on the {}, and the printer \
                     hasn't reported support for it (support_filament_remain_edit)",
                    self.model()
                ),
            };
            return Err(Error::ModelMismatch(
                format!("set_filament_weight: {reason}").into(),
            ));
        }
        self.dispatch(|seq| {
            request.print.sequence_id = seq.into();
            request
        })
        .await
    }

    /// Binds a stored K-profile calibration entry to an AMS material slot [REF-AMS-MAP].
    ///
    /// **IDEX External-Spool Addressing Cheat-Sheet:** this command (`extrusion_cali_sel`)
    /// uses different `ams_id`/`tray_id` external-spool addressing than
    /// `ams_filament_setting` (filament configuration) — do not reuse one rule for both:
    /// * `extrusion_cali_sel` (this command) — Single-Nozzle Platforms: `ams_id: 255` /
    ///   `tray_id: 255`, as BambuStudio sends (`AMSMaterialsSetting::save_pa_profile_selection`);
    ///   `254` is also accepted and sent as given. Dual-Nozzle IDEX: Ext-L requires `ams_id: 254` / `tray_id: 254`;
    ///   Ext-R requires `ams_id: 255` / `tray_id: 255`. **Warning:** targeting the wrong
    ///   address for Ext-R on IDEX machines mis-routes the pressure advance profile to
    ///   the left carriage (Ext-L) EEPROM, leaving the primary right carriage completely
    ///   uncalibrated.
    /// * `ams_filament_setting` — Single-Nozzle Platforms: `ams_id: 255` / `tray_id: 254`.
    ///   Dual-Nozzle IDEX: both Ext-L (`ams_id: 254`) and Ext-R (`ams_id: 255`) require
    ///   `tray_id: 254`.
    ///
    /// Takes the unit and its **local** slot; the global `tray_id` the wire carries is derived by
    /// [`CaliSelAddress`](crate::diagnostics::kprofile::CaliSelAddress). Taking the global id
    /// from the caller used to let `(2, 1)` bind unit 0's tray 1 while claiming unit 2 (#397).
    ///
    /// `rack_nozzle` is the physical nozzle the profile belongs to: pass the chosen entry's
    /// [`KProfileEntry::rack_nozzle()`](crate::diagnostics::KProfileEntry::rack_nozzle), which is
    /// `None` when the printer filed the profile under no nozzle.
    pub async fn select_k_profile(
        &mut self,
        ams_id: u8,
        slot_id: u8,
        cali_idx: i32,
        filament_id: &str,
        nozzle_diameter: &str,
        rack_nozzle: Option<crate::diagnostics::RackNozzle<'_>>,
    ) -> Result<CommandHandle, Error> {
        let address =
            crate::diagnostics::kprofile::CaliSelAddress::new_for(self.quirks(), ams_id, slot_id)?;
        self.dispatch(|seq| {
            let request = crate::diagnostics::ExtrusionCaliSelRequest::new(
                address,
                cali_idx,
                filament_id,
                nozzle_diameter,
                seq,
            );
            match rack_nozzle {
                Some(nozzle) => request.with_rack_nozzle(nozzle),
                None => request,
            }
        })
        .await
    }

    /// Queries the printer's expansion bus version database and returns typed module info.
    ///
    /// Sends a `get_version` command and waits for the response, buffering any
    /// telemetry messages that arrive in the interim. Wrap in a platform-specific
    /// timeout if you need a shorter deadline than the command timeout. An event loop
    /// that must not block uses [`request_version()`](Self::request_version) instead.
    ///
    /// # Errors
    ///
    /// [`Error::Timeout`] when no reply arrives; [`Error::Serialization`] when the reply matches
    /// the request but doesn't parse (issue #52).
    pub async fn get_version(&mut self) -> Result<VersionInfo, Error> {
        self.mqtt_view().get_version().await
    }

    /// Sends a `get_version` command without waiting, returning the handle that names it.
    ///
    /// The reply arrives from [`poll_telemetry()`](Self::poll_telemetry) as
    /// [`TelemetryEvent::Command`](super::TelemetryEvent::Command) carrying this handle and the
    /// message. Decode the message with [`VersionInfo::from_reply`]. The event's
    /// [`CommandOutcome`] is not the answer: a `get_version` reply carries
    /// no `result`, so it reads as [`NoVerdict`](super::CommandOutcome::NoVerdict).
    ///
    /// The firmware version cache is updated when the reply is read by `poll_telemetry()`.
    pub async fn request_version(&mut self) -> Result<CommandHandle, Error> {
        self.mqtt_view().request_version().await
    }

    /// Requests a dump of the printer's stored K-profile calibration database [REF-DIAG-KPROF].
    ///
    /// Automatically sends a priming request on the first call after connection, because the
    /// firmware silently ignores the initial `extrusion_cali_get` command. Use
    /// [`set_k_profile_primed(true)`](Self::set_k_profile_primed) to skip the automatic prime
    /// if you handle it yourself.
    ///
    /// `nozzle_diameter` scopes the query to one diameter; that reply is the complete table for
    /// the diameter *requested*, not a reflection of installed hardware. Passing `None` sends the
    /// bare request, which BambuStudio relies on to return the full table on multi-extruder and
    /// nozzle-rack machines. On other machines BambuStudio calls once per diameter the model
    /// supports and merges the results — see [REF-DIAG-KPROF].
    ///
    /// `filament_id` scopes the query the same way, to a single filament preset id. `None` omits
    /// the field entirely; `Some("")` is the "every filament" form `reference/07_diagnostics_hms.md`
    /// documents, and is distinct from omitting it. Exposed here because the alternative was to
    /// bypass this wrapper and hand-manage the priming quirk through
    /// [`set_k_profile_primed()`](Self::set_k_profile_primed), forfeiting the automatic priming
    /// this method exists to guarantee.
    ///
    /// An event loop that must not block uses
    /// [`request_k_profiles()`](Self::request_k_profiles) instead.
    ///
    /// # Errors
    ///
    /// [`Error::Timeout`] when no reply arrives; [`Error::Serialization`] when the reply matches
    /// the request but doesn't parse; [`Error::ProtocolViolation`] when the printer refuses the
    /// query because it isn't signed, which a printer with Developer Mode off does.
    pub async fn get_k_profiles(
        &mut self,
        filament_id: Option<&str>,
        nozzle_diameter: Option<&str>,
    ) -> Result<ExtrusionCaliGetResponse, Error> {
        let handle = self
            .request_k_profiles(filament_id, nozzle_diameter)
            .await?;
        let msg = self.await_reply(&handle).await?;
        ExtrusionCaliGetResponse::from_reply(&msg.payload).ok_or_else(|| {
            Error::ProtocolViolation(
                "extrusion_cali_get reply did not read as an extrusion_cali_get reply".into(),
            )
        })?
    }

    /// Sends an `extrusion_cali_get` command without waiting, returning the handle that names it.
    ///
    /// Takes the same arguments as [`get_k_profiles()`](Self::get_k_profiles) and primes the
    /// firmware the same way: on the first call after connection, a priming request goes out
    /// first, with no handle. It carries no echo key, so the prime's lost answer cannot arm
    /// write-zombie detection (#718); the handle returned is the real request's.
    ///
    /// The reply arrives from [`poll_telemetry()`](Self::poll_telemetry) as
    /// [`TelemetryEvent::Command`](super::TelemetryEvent::Command) carrying this handle and the
    /// message. Decode the message with [`ExtrusionCaliGetResponse::from_reply`].
    pub async fn request_k_profiles(
        &mut self,
        filament_id: Option<&str>,
        nozzle_diameter: Option<&str>,
    ) -> Result<CommandHandle, Error> {
        self.ensure_mqtt().await?;
        if !self.core.config.k_profile_caller_primes && !self.core.mqtt.k_profile_primed {
            let mut view = self.mqtt_view();
            let prime_seq = view.next_sequence_id();
            view.publish_k_profile_query(filament_id, nozzle_diameter, prime_seq)
                .await?;
            view.state.k_profile_primed = true;
        }
        self.dispatch(|seq| {
            crate::diagnostics::ExtrusionCaliGetRequest::new(filament_id, nozzle_diameter, seq)
        })
        .await
    }

    /// Returns what to pass [`get_k_profiles()`](Self::get_k_profiles) and [`select_k_profile()`](Self::select_k_profile) for a slot, and how to filter the profiles it returns.
    ///
    /// Resolves the slot's filament id and the diameter string of the nozzle it feeds the way
    /// BambuStudio's AMS material dialog does (`AMSMaterialsSetting::get_slot_nozzle`,
    /// `slot_nozzle_diameter_str`); see [`KProfileScope`](crate::diagnostics::KProfileScope) and
    /// the `kprofile_scope` module for the rules. Takes either spelling of an A2L-attached AMS
    /// Lite. Does no I/O: it reads cached telemetry, so poll first.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when no tray answers to that address. [`Error::InvalidState`]
    /// when a report the answer needs has not arrived, the slot is empty, the nozzle's diameter is
    /// unknown, or the nozzle cannot be determined from the slot: a unit behind a Filament Track
    /// Switch, a hotend rack that is not directly connected, a unit bound to no extruder.
    /// BambuStudio asks the user in those cases.
    pub fn k_profile_scope(
        &self,
        ams_id: u8,
        slot_id: u8,
    ) -> Result<crate::diagnostics::KProfileScope, Error> {
        crate::diagnostics::kprofile::CaliSelAddress::new_for(self.quirks(), ams_id, slot_id)?;
        let ams_id = normalize_ams_unit_id(ams_id);
        let device = self.telemetry().device();
        let legacy = self.telemetry().legacy_nozzle().0;
        crate::diagnostics::kprofile_scope::resolve(
            &crate::diagnostics::kprofile_scope::ScopeInputs {
                ams_id,
                external: self.quirks().is_external_spool_id(ams_id),
                tray: self.telemetry().cached_tray(ams_id, slot_id),
                any_tray_report: self.telemetry().ams().is_some()
                    || self.telemetry().vt_tray().is_some()
                    || self.telemetry().vir_slot().is_some(),
                ams: self.telemetry().ams(),
                device,
                legacy_diameter: legacy,
                layout: self.quirks().nozzle_layout(),
                rack_supported: self.telemetry().nozzle_rack_supported(),
                filament_switch: self.telemetry().filament_switch_installed(),
            },
        )
    }

    /// Controls whether `get_k_profiles()` and `request_k_profiles()` send an automatic priming request.
    ///
    /// Set to `true` to skip the firmware priming quirk — useful if you handle priming
    /// yourself or target firmware that does not require it. The setting holds across
    /// reconnects and may be made before the first connect. The firmware ignores the first
    /// `extrusion_cali_get` of every connection, so a caller that primes does so on each one.
    ///
    /// `false` (the default) restores automatic priming, and the next query primes again.
    pub fn set_k_profile_primed(&mut self, primed: bool) {
        self.core.config.k_profile_caller_primes = primed;
        if !primed {
            self.core.mqtt.k_profile_primed = false;
        }
    }
}

impl<'a> Telemetry<'a> {
    /// Whether this printer supports remote AMS drying — the printer-side half of the gate.
    ///
    /// Supplies this client's [`quirk_context()`](Self::quirk_context) to
    /// [`ModelQuirks::ams_remote_drying_support`](crate::quirks::ModelQuirks::ams_remote_drying_support),
    /// which resolves the printer's own reported answer against the model's rules. This is the
    /// call to gate a UI on: it is the identical value a drying cycle's
    /// [`send()`](crate::client::DryingCycle::send) checks, so a control offered on the strength
    /// of it cannot then be refused.
    ///
    /// Shorthand for
    /// [`capabilities().supports_ams_remote_drying()`](crate::client::Capabilities::supports_ams_remote_drying);
    /// see there for how the answer is resolved and what has to be polled first.
    #[must_use]
    pub fn supports_ams_remote_drying(&self) -> bool {
        self.capabilities().supports_ams_remote_drying()
    }

    /// Returns what a filament load's `extruder_id` must be, from the cached Filament Track Switch and AMS state.
    ///
    /// One answer covers every load address, external spools included, since BambuStudio asks
    /// for a hotend on every load once a switch is installed. Unloads need no `extruder_id`.
    /// [`change_filament`](PrinterClient::change_filament) applies this before publishing a load. It is
    /// read from `print.aux` bit 29 ([`filament_switch_installed`](Self::filament_switch_installed))
    /// and each unit's inlet binding ([`AmsUnit::filament_switch_inlet`](crate::types::telemetry::AmsUnit::filament_switch_inlet)),
    /// so poll telemetry first. Before either has been seen, the answer is
    /// [`Unknown`](LoadExtruderRequirement::Unknown).
    ///
    /// **Unverified on hardware here.** The `aux` bit and the readiness rule follow
    /// BambuStudio's `DevFilaSwitch` (`DevFilaSwitch.cpp`); bambuddy's load path agrees and
    /// was tested on an H2C, though it detects the switch from `device.fila_switch` instead.
    pub fn load_extruder_requirement(&self) -> LoadExtruderRequirement {
        load_extruder_requirement(self.filament_switch_installed(), self.ams())
    }

    /// Looks up the cached [`AmsUnitModel`] for the unit at `ams_id`, if one has been observed.
    ///
    /// `None` covers three distinct cases that all mean the same thing to a caller — no AMS
    /// snapshot has arrived yet, no unit answers to this address, or the unit reports a type
    /// newer than this crate knows — and all three read as "don't assume a capability".
    ///
    /// Matches on the unit's own `id`, which is already normalized on deserialize (the A2L's AMS
    /// Lite reports physical `16` and is stored as `6`), so a caller-supplied physical `16` is
    /// normalized the same way before comparing.
    pub fn ams_unit_model(&self, ams_id: u8) -> Option<AmsUnitModel> {
        self.ams()?
            .unit(normalize_ams_unit_id(ams_id))?
            .unit_model()
    }

    /// The reported `(startup, insert, remaining-capacity)` AMS options, each `None` until seen.
    pub(super) fn reported_ams_user_options(&self) -> (Option<bool>, Option<bool>, Option<bool>) {
        let cfg = self.state.cache.last_cfg.as_deref();
        let ams = self.ams();
        let reported =
            |cfg_bit: u32, flag: Option<bool>| cfg.and_then(|cfg| hex_bit(cfg, cfg_bit)).or(flag);
        (
            reported(CFG_AMS_READ_ON_STARTUP, ams.and_then(|a| a.power_on_flag)),
            reported(CFG_AMS_READ_ON_INSERT, ams.and_then(|a| a.insert_flag)),
            reported(
                CFG_AMS_REMAINING_CAPACITY,
                ams.and_then(|a| a.calibrate_remain_flag),
            ),
        )
    }

    /// The AMS "filament tab auto read RFID" option's current value, from `print.cfg` bit 54.
    ///
    /// `None` until a `cfg` has been seen (printers without `cfg` never report it). This is the
    /// option's state, not whether a unit supports it; see
    /// [`ams_supports_filament_tab_auto_read_rfid`](Self::ams_supports_filament_tab_auto_read_rfid).
    #[must_use]
    pub fn filament_tab_auto_read_rfid(&self) -> Option<bool> {
        AMS_FILAMENT_TAB_AUTO_READ_RFID.read(self.state.cache.last_cfg.as_deref(), None)
    }

    /// Whether any reported AMS unit supports the filament-tab auto-read RFID option.
    ///
    /// `None` until AMS telemetry has been seen; `Some(false)` when units were seen and none has
    /// `info` bit 32. BambuStudio's `DevAmsSystemSetting::SupportsFilamentTabAutoReadRfid`
    /// (`DevFilaAmsSetting.cpp`) is the same any-unit test.
    #[must_use]
    pub fn ams_supports_filament_tab_auto_read_rfid(&self) -> Option<bool> {
        let units = self.ams()?.units();
        if units.is_empty() {
            return None;
        }
        Some(
            units
                .iter()
                .any(|unit| unit.supports_filament_tab_auto_read_rfid() == Some(true)),
        )
    }

    /// Whether the printer lets this tray's weight be edited, as BambuStudio decides it.
    ///
    /// BambuStudio's `AMSMaterialsSetting::can_edit_filament_weight` needs
    /// `support_filament_remain_edit`, and for a Bambu RFID spool (`rfid_spool`, a non-zero
    /// `tag_uid`) also `support_filament_remain_edit_rfid`. Both come from BambuStudio's printer
    /// profile, so the answer is normally the model rule
    /// ([`ModelQuirks::supports_filament_weight_edit`](crate::quirks::ModelQuirks::supports_filament_weight_edit)),
    /// as [`Support::Inferred`], and needs no telemetry. A flag the printer did send overrides
    /// the rule, as in BambuStudio, and is [`Support::Reported`]. This is the check
    /// [`set_filament_weight`](PrinterClient::set_filament_weight) applies.
    #[must_use]
    pub fn filament_weight_edit_support(&self, rfid_spool: bool) -> Support {
        let cache = &self.state.cache;
        let resolve = |reported: Option<bool>, rfid: bool| {
            reported.map_or_else(
                || Support::Inferred(self.quirks().supports_filament_weight_edit(rfid)),
                Support::Reported,
            )
        };
        let any_tray = resolve(cache.last_support_filament_remain_edit, false);
        if any_tray.is_supported() && rfid_spool {
            resolve(cache.last_support_filament_remain_edit_rfid, true)
        } else {
            any_tray
        }
    }

    /// The cached tray at `ams_id`/`slot_id`: an AMS slot, or an external holder named by id.
    pub(super) fn cached_tray(&self, ams_id: u8, slot_id: u8) -> Option<&'a AmsTray> {
        let ams_id = normalize_ams_unit_id(ams_id);
        if let Some(tray) = self.ams().and_then(|ams| ams.tray(ams_id, slot_id)) {
            return Some(tray);
        }
        let id = ams_id.to_string();
        self.vir_slot()
            .and_then(|holders| holders.iter().find(|tray| tray.id == id))
            .or_else(|| self.vt_tray().filter(|_| is_external_spool_id(ams_id)))
    }
}

impl<MqttRawIO, MqttTls, MqttFactory, Timer> MqttView<'_, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
{
    /// Publishes an `extrusion_cali_get` that arms no write-zombie detection and gets no handle.
    ///
    /// No echo key: the firmware ignores a connection's first one, so an armed write-zombie timer
    /// would never be answered (#718).
    async fn publish_k_profile_query(
        &mut self,
        filament_id: Option<&str>,
        nozzle_diameter: Option<&str>,
        seq: u64,
    ) -> Result<(), Error> {
        let request = ExtrusionCaliGetRequest::new(filament_id, nozzle_diameter, seq);
        let payload = super::serialize(&request)?;
        self.publish_payload(&payload, None).await
    }

    /// Publishes an `extrusion_cali_get` whose reply the caller must never see, and returns the handle that matches it.
    async fn publish_silent_k_profile_query(
        &mut self,
        nozzle_diameter: &str,
    ) -> Result<CommandHandle, Error> {
        let seq = self.next_sequence_id();
        // `next_sequence_id` stays below `i32::MAX`, so the cast is lossless.
        let handle = CommandHandle::new(
            ExtrusionCaliGetRequest::COMMAND.to_string(),
            seq as u32,
            AckExpectation::Echoes,
        );
        self.state.commands.track_silent(handle.clone());
        self.publish_k_profile_query(None, Some(nozzle_diameter), seq)
            .await?;
        Ok(handle)
    }

    /// Asks a printer that never sends `fun` whether Developer Mode is on, ignoring failure.
    ///
    /// Sends the read-only K-profile query, which a P1S refuses as unsigned with Developer Mode
    /// off and answers otherwise, and waits up to `DEVELOPER_MODE_TEST_TIMEOUT` for the reply. A
    /// reply that comes later still counts. Sends nothing when the mode is already known or set by
    /// the caller, or without a real clock to bound the wait.
    ///
    /// Primes the connection's K-profile queries as `request_k_profiles` does. When the caller
    /// primes them itself, only the one query goes out, and firmware that ignores it leaves the
    /// mode unknown.
    ///
    /// Only the explicit connects call this, for the reasons `prime_firmware_version` gives.
    pub(crate) async fn test_developer_mode(&mut self) {
        let unknown = self
            .state
            .access
            .current(self.state.connection_generation, self.config.developer_mode)
            == ControlAccess::Unknown;
        // A session `prime_firmware_version` found broken is left for the next command to redial.
        if !unknown
            || !self.quirks().omits_fun()
            || !self.timer.has_real_clock()
            || !super::telemetry::session_is_live(self.client)
        {
            return;
        }
        if let Err(e) = self.query_developer_mode().await {
            log::debug!("Developer Mode test got no answer ({e:?}); control access stays unknown");
        }
    }

    async fn query_developer_mode(&mut self) -> Result<(), Error> {
        let diameter = self
            .telemetry()
            .legacy_nozzle()
            .0
            .filter(|diameter| !diameter.is_empty())
            .unwrap_or(DEFAULT_NOZZLE_DIAMETER)
            .to_string();
        if !self.config.k_profile_caller_primes && !self.state.k_profile_primed {
            self.publish_silent_k_profile_query(&diameter).await?;
            self.state.k_profile_primed = true;
        }
        let handle = self.publish_silent_k_profile_query(&diameter).await?;
        self.claim_silent_reply(&handle, DEVELOPER_MODE_TEST_TIMEOUT)
            .await
    }

    /// Same as [`PrinterClient::get_version`](super::PrinterClient::get_version).
    pub(crate) async fn get_version(&mut self) -> Result<VersionInfo, Error> {
        let handle = self.request_version().await?;
        let msg = self.await_reply(&handle).await?;
        let info = VersionInfo::from_reply(&msg.payload).ok_or_else(|| {
            Error::ProtocolViolation("get_version reply did not read as a get_version reply".into())
        })??;
        Ok(info)
    }

    /// Same as [`PrinterClient::request_version`](super::PrinterClient::request_version).
    pub(crate) async fn request_version(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(crate::mqtt::GetVersionRequest::new).await
    }
}
