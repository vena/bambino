//! Hotend rack control (`nozzle_exchange`, `nozzle_holder_ctrl`, `nozzle_info_confirm`,
//! `holder_nozzle_refresh`).
//!
//! Every method here moves the toolhead or the rack, or makes the rack re-read its hotends, and
//! refuses client-side in the states BambuStudio guards against. The commands are single-source
//! (BambuStudio, `DeviceCore/DevNozzleRackCtrl.cpp`), have no capture, and are not ack-correlated:
//! each settles on publish, and the printer's reply is unverified.
//!
//! BambuStudio shows a "the toolhead and hotend rack may move" dialog before every command here
//! except `nozzle_info_confirm`. A caller of these methods owns that warning.
//!
//! The motion guards are **stricter than BambuStudio**, which sends on an unknown rack status and
//! on an unobserved print state: here both must be observed, the print state not busy and the rack
//! status `Idle`. Every motion is also refused while the rack is reading hotends, where BambuStudio
//! checks that only for the rack moves and the read of every hotend. Until `device.holder` has been reported (the H3C, P3C and H2C send it in a
//! `pushall`; ha-bambulab's captures), these methods refuse.

#[cfg(not(feature = "std"))]
use alloc::format;

use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::commands::{
    AbRackPosition, DirectRackPosition, HolderNozzleRefreshRequest, NozzleExchangeRequest,
    NozzleHolderCtrlRequest, NozzleInfoConfirmRequest, RackPosition,
};
use crate::quirks::RACK_NOZZLE_ID_BASE;
use crate::types::control::PrintStatus;
use crate::types::telemetry::{NozzleInfo, NozzleTool, RackStatus};

use super::hardware::require;
use super::{CommandHandle, PrinterClient};

/// Bit of `device.extruder.state` BambuStudio reads as `IsBusyLoading` (`ExtderSystemParser::ParseV2_0`).
const EXTRUDER_STATE_BUSY_LOADING_BIT: u32 = 19;
/// `nozzle.info` id of the hotend on the main extruder, BambuStudio's `MAIN_EXTRUDER_ID`.
const MAIN_EXTRUDER_NOZZLE_ID: u8 = 0;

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
    /// Moves a hotend between the toolhead and a rack dock.
    ///
    /// Leaves the printer's own chamber-temperature check on: when the chamber is too hot to take
    /// a hotend that still has filament at its inlet, the printer can refuse. Use
    /// [`exchange_hotend_skipping_temper_check`](Self::exchange_hotend_skipping_temper_check) to
    /// skip it. BambuStudio's own check before sending (`MachineObject::check_chamber_soft_temp`
    /// compares the chamber with the filament's softening temperature from its slicer presets)
    /// is not reproduced.
    ///
    /// **Unverified on hardware**, and the printer's ack is unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack.
    ///
    /// [`Error::InvalidArgument`] unless exactly one of `from` and `to` is
    /// [`RackPosition::Toolhead`] (BambuStudio sends no other move, and what the firmware does
    /// with one is unknown), or when a [`RackPosition::Dock`] is not a dock of this model's rack.
    ///
    /// [`Error::InvalidState`] while the cached print state is busy (preparing, slicing, running
    /// or paused), when no print state has been observed, unless the rack has reported status
    /// idle, or while it is reading hotends (`device.nozzle.state` reading count above 0; a
    /// missing count passes). Stricter than BambuStudio, which sends on an unknown rack status: a
    /// rack that never reports `device.holder` can't be moved here. Whether the printer is
    /// upgrading is not modelled, so that guard of BambuStudio's is not applied.
    pub async fn exchange_hotend(
        &mut self,
        from: RackPosition,
        to: RackPosition,
    ) -> Result<CommandHandle, Error> {
        self.check_hotend_exchange(from, to)?;
        self.dispatch(|seq| NozzleExchangeRequest::new(from, to, seq))
            .await
    }

    /// Moves a hotend like [`exchange_hotend`](Self::exchange_hotend) but sends `temper_check: false`.
    ///
    /// **This skips the printer's chamber-temperature check.** That check keeps the printer from
    /// taking a hotend with filament at its inlet while the chamber is hot enough to soften the
    /// filament. Call this only after the caller has seen the chamber temperature and accepted
    /// the risk; BambuStudio sends it only after the user confirms a warning. Same guards and
    /// errors as `exchange_hotend`.
    pub async fn exchange_hotend_skipping_temper_check(
        &mut self,
        from: RackPosition,
        to: RackPosition,
    ) -> Result<CommandHandle, Error> {
        self.check_hotend_exchange(from, to)?;
        self.dispatch(|seq| NozzleExchangeRequest::new_skipping_temper_check(from, to, seq))
            .await
    }

    /// Moves a directly connected hotend rack (H3C, P3C) up, down or to the centre.
    ///
    /// `Centre` is this rack's home. **Unverified on hardware**, and the printer's ack is
    /// unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack, or the rack's reported type is
    /// not a directly connected one (the H2C's AB rack takes
    /// [`move_ab_rack`](Self::move_ab_rack)).
    ///
    /// [`Error::InvalidState`] while the cached print state is busy or unobserved, when the rack
    /// type has not been reported (so the meaning of the move is unknown), unless the rack has
    /// reported status idle (stricter than BambuStudio, which sends on unknown), or while it is
    /// reading hotends.
    pub async fn move_direct_rack(
        &mut self,
        position: DirectRackPosition,
    ) -> Result<CommandHandle, Error> {
        self.check_rack_holder_move(true)?;
        self.dispatch(|seq| NozzleHolderCtrlRequest::direct(position, seq))
            .await
    }

    /// Moves the H2C's AB hotend rack to row A or row B on top, or home.
    ///
    /// **Unverified on hardware**, and the printer's ack is unverified.
    ///
    /// # Errors
    ///
    /// As [`move_direct_rack`](Self::move_direct_rack), but [`Error::ModelMismatch`] when the
    /// reported rack is directly connected.
    pub async fn move_ab_rack(&mut self, position: AbRackPosition) -> Result<CommandHandle, Error> {
        self.check_rack_holder_move(false)?;
        self.dispatch(|seq| NozzleHolderCtrlRequest::ab(position, seq))
            .await
    }

    /// Confirms the information the printer holds for the hotend in rack dock `dock` (counted from 0).
    ///
    /// Unlike the motion commands this is not gated on print or rack state; BambuStudio does not
    /// gate it. **Unverified on hardware**, and the printer's ack is unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack.
    ///
    /// [`Error::InvalidArgument`] when `dock` is not a dock of this model's rack.
    pub async fn confirm_rack_hotend(&mut self, dock: u8) -> Result<CommandHandle, Error> {
        self.check_rack_present()?;
        self.check_rack_position(RackPosition::Dock(dock))?;
        self.dispatch(|seq| NozzleInfoConfirmRequest::dock(dock, seq))
            .await
    }

    /// Confirms the information the printer holds for every rack hotend.
    ///
    /// Same errors and caveats as [`confirm_rack_hotend`](Self::confirm_rack_hotend).
    pub async fn confirm_all_rack_hotends(&mut self) -> Result<CommandHandle, Error> {
        self.check_rack_present()?;
        self.dispatch(NozzleInfoConfirmRequest::all).await
    }

    /// Makes the rack re-read the hotend in dock `dock` (counted from 0).
    ///
    /// **Unverified on hardware**, and the printer's ack is unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack.
    ///
    /// [`Error::InvalidArgument`] when `dock` is not a dock of this model's rack.
    ///
    /// [`Error::InvalidState`] while the cached print state is busy or unobserved, unless the rack
    /// has reported status idle (stricter than BambuStudio, which sends on unknown), while the
    /// rack is already reading hotends (`device.nozzle.state` reading count above 0; a missing
    /// count passes), or when no hotend is reported for that dock, or the reported one is absent
    /// or not a hotend (BambuStudio's `CrtlRackReadNozzle` check).
    pub async fn refresh_rack_hotend(&mut self, dock: u8) -> Result<CommandHandle, Error> {
        self.check_rack_motion()?;
        self.check_rack_position(RackPosition::Dock(dock))?;
        let is_hotend = self
            .telemetry()
            .device()
            .and_then(|device| {
                let nozzles = device.nozzle.as_ref()?;
                let info = nozzles
                    .info
                    .as_deref()?
                    .iter()
                    .find(|info| rack_dock_of(info) == Some(dock))?;
                Some(
                    nozzles.is_present(info) != Some(false)
                        && info.tool() == Some(NozzleTool::Hotend),
                )
            })
            .unwrap_or(false);
        if !is_hotend {
            return Err(Error::InvalidState(
                format!("rack dock {dock} has no hotend reported; nothing to refresh").into(),
            ));
        }
        self.dispatch(|seq| HolderNozzleRefreshRequest::dock(dock, seq))
            .await
    }

    /// Makes the rack re-read every hotend.
    ///
    /// Applies BambuStudio's `CtrlCanReadAll`. **Unverified on hardware**, and the printer's ack
    /// is unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack.
    ///
    /// [`Error::InvalidState`] while the cached print state is busy or unobserved, unless the rack reports
    /// status idle (an absent or unknown status is refused here, as BambuStudio does), unless a
    /// hotend is reported on the rack or on the main extruder (id 0; the H2C's fixed left hotend,
    /// id 1, doesn't count), while the extruder is busy loading
    /// (`device.extruder.state` bit 19), or while the rack is already reading
    /// (`device.nozzle.state` reading count above 0). A missing reading count or extruder state
    /// passes, as BambuStudio defaults them. Not applied: whether the printer is upgrading is not
    /// modelled, and nor is BambuStudio's `ams_status` main state of filament change, which the
    /// client does not cache.
    pub async fn refresh_all_rack_hotends(&mut self) -> Result<CommandHandle, Error> {
        self.check_rack_present()?;
        self.check_not_printing()?;
        let device = self.telemetry().device();
        let status = self.rack_status();
        if status != RackStatus::Idle {
            return Err(Error::InvalidState(
                format!("rack status is {status:?}, not Idle; refusing to read every hotend")
                    .into(),
            ));
        }
        let nozzles = device.and_then(|device| device.nozzle.as_ref());
        let has_hotend = nozzles.is_some_and(|nozzles| {
            nozzles
                .info
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|info| {
                    (info.is_rack_stored() || info.id == MAIN_EXTRUDER_NOZZLE_ID)
                        && nozzles.is_present(info) != Some(false)
                })
        });
        if !has_hotend {
            return Err(Error::InvalidState(
                "no hotend is reported on the rack or the main extruder".into(),
            ));
        }
        let busy_loading = device
            .and_then(|device| device.extruder.as_ref())
            .and_then(|extruder| extruder.state)
            .is_some_and(|state| (state >> EXTRUDER_STATE_BUSY_LOADING_BIT) & 1 != 0);
        if busy_loading {
            return Err(Error::InvalidState(
                "a filament change is in progress; refusing to read every hotend".into(),
            ));
        }
        if self.rack_is_reading() {
            return Err(Error::InvalidState(
                "the rack is already reading hotends".into(),
            ));
        }
        self.dispatch(HolderNozzleRefreshRequest::all).await
    }

    /// Refuses unless this model has a hotend rack.
    fn check_rack_present(&self) -> Result<(), Error> {
        require(self.quirks().has_nozzle_rack(), || {
            "hotend rack control not available on this model".into()
        })
    }

    /// The guards of a `nozzle_exchange`: the motion guards, and one side the toolhead and the other a dock.
    fn check_hotend_exchange(&self, from: RackPosition, to: RackPosition) -> Result<(), Error> {
        self.check_rack_motion()?;
        if (from == RackPosition::Toolhead) == (to == RackPosition::Toolhead) {
            return Err(Error::InvalidArgument(
                format!(
                    "a hotend moves between the toolhead and a rack dock, not from {from:?} to {to:?}"
                )
                .into(),
            ));
        }
        self.check_rack_position(from)?;
        self.check_rack_position(to)
    }

    /// Refuses a [`RackPosition::Dock`] that is not a dock of this model's rack.
    fn check_rack_position(&self, position: RackPosition) -> Result<(), Error> {
        let RackPosition::Dock(dock) = position else {
            return Ok(());
        };
        let in_range = u16::from(RACK_NOZZLE_ID_BASE) + u16::from(dock);
        let valid = self
            .quirks()
            .rack_nozzle_ids()
            .is_some_and(|ids| u8::try_from(in_range).is_ok_and(|id| ids.contains(&id)));
        if valid {
            Ok(())
        } else {
            Err(Error::InvalidArgument(
                format!("rack dock {dock} is not a dock of this model's rack").into(),
            ))
        }
    }

    /// Refuses unless the cached print state is observed and not busy.
    ///
    /// Stricter than BambuStudio, which treats an unobserved state as not printing.
    fn check_not_printing(&self) -> Result<(), Error> {
        match self.telemetry().print_status() {
            Some(PrintStatus::Unknown) | None => Err(Error::InvalidState(
                "no print state has been observed, so an idle printer can't be confirmed; \
                 poll telemetry (or request_pushall) first"
                    .into(),
            )),
            Some(status) if status.is_busy() => Err(Error::InvalidState(
                format!("rack control refused while the printer is busy (print state {status:?})")
                    .into(),
            )),
            Some(_) => Ok(()),
        }
    }

    /// The guards every rack motion command shares: a rack, an observed idle print state, an
    /// observed rack status of `Idle`, and no hotend read in progress.
    ///
    /// Stricter than BambuStudio, which sends on an unknown rack status.
    fn check_rack_motion(&self) -> Result<(), Error> {
        self.check_rack_present()?;
        self.check_not_printing()?;
        let status = self.rack_status();
        if status == RackStatus::Unknown {
            return Err(Error::InvalidState(
                "no Idle rack status has been reported (device.holder.stat); poll telemetry \
                 (or request_pushall) first"
                    .into(),
            ));
        }
        if status != RackStatus::Idle {
            return Err(Error::InvalidState(
                format!("rack status is {status:?}, not Idle; refusing to move it").into(),
            ));
        }
        if self.rack_is_reading() {
            return Err(Error::InvalidState(
                "the rack is reading hotends; refusing to move it".into(),
            ));
        }
        Ok(())
    }

    /// Refuses a print start while the hotend rack is reading hotends or moving.
    ///
    /// BambuStudio disables Send in both states (`SelectMachineDialog::CheckErrorRackStatus`).
    /// Unlike [`check_rack_motion`](Self::check_rack_motion), and as there, a model without a
    /// rack and a rack that hasn't been reported both pass. So does a value reported on an
    /// earlier connection or on a poisoned session: this runs before the send redials, so
    /// refusing on it would never clear.
    pub(super) fn check_rack_allows_print(&self) -> Result<(), Error> {
        if !self.quirks().has_nozzle_rack() {
            return Ok(());
        }
        let cache = &self.core.mqtt.cache;
        if self.on_live_session(cache.last_rack_reading_generation) && self.rack_is_reading() {
            return Err(Error::InvalidState(
                "the rack is reading hotends; refusing to start a print until it has finished"
                    .into(),
            ));
        }
        let status = self.rack_status();
        if self.on_live_session(cache.last_rack_stat_generation)
            && !matches!(status, RackStatus::Idle | RackStatus::Unknown)
        {
            return Err(Error::InvalidState(
                format!("rack status is {status:?}; refusing to start a print until it is Idle")
                    .into(),
            ));
        }
        Ok(())
    }

    /// Whether a value stamped with `generation` was reported on the MQTT session still in use.
    fn on_live_session(&self, generation: Option<u32>) -> bool {
        self.mqtt.as_ref().is_some_and(|mqtt| !mqtt.is_poisoned())
            && generation == Some(self.core.mqtt.connection_generation)
    }

    /// Whether the rack reports a hotend read in progress.
    ///
    /// A missing reading count is no read, as BambuStudio defaults it to 0.
    fn rack_is_reading(&self) -> bool {
        self.telemetry()
            .device()
            .and_then(|device| device.nozzle.as_ref())
            .and_then(|nozzles| nozzles.rack_reading_count())
            .is_some_and(|count| count > 0)
    }

    /// The cached rack status; [`RackStatus::Unknown`] when no `device.holder` was reported.
    fn rack_status(&self) -> RackStatus {
        self.telemetry()
            .device()
            .and_then(|device| device.holder.as_deref())
            .map_or(RackStatus::Unknown, |holder| holder.status())
    }

    /// The guards of a `nozzle_holder_ctrl` move, and that the rack kind matches `direct`.
    fn check_rack_holder_move(&self, direct: bool) -> Result<(), Error> {
        self.check_rack_motion()?;
        let holder = self
            .telemetry()
            .device()
            .and_then(|device| device.holder.as_deref());
        let Some(holder) = holder.filter(|holder| holder.rack_type().is_some()) else {
            return Err(Error::InvalidState(
                "the rack type has not been reported, so the meaning of a holder move is unknown"
                    .into(),
            ));
        };
        if holder.is_direct_connected() != direct {
            return Err(Error::ModelMismatch(
                if direct {
                    "this rack is not directly connected; use move_ab_rack"
                } else {
                    "this rack is directly connected; use move_direct_rack"
                }
                .into(),
            ));
        }
        Ok(())
    }
}

/// The rack dock a nozzle entry belongs to: its `addr_id`, else the low nibble of a rack-stored `id`.
fn rack_dock_of(info: &NozzleInfo) -> Option<u8> {
    match info.addr_id {
        Some(addr) => u8::try_from(addr).ok(),
        None => info.is_rack_stored().then_some(info.id & 0xF),
    }
}
