//! Print job dispatch (file selection, AMS material mapping, plate/timelapse config).

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use core::ops::RangeInclusive;

use serde::Serialize;

use crate::ams::ids::{AMS_EXTERNAL_SPOOL_DEPUTY_ID, AMS_EXTERNAL_SPOOL_MAIN_ID};
use crate::ams::mapping::{AmsMapping2Entry, flat_channel_id_for_entry};
use crate::ams::{is_external_spool_safety_valid, is_external_spool_safety_valid_flat};
use crate::error::Error;
use crate::models::PrinterModel;
use crate::quirks::NozzleLayout;

use super::ClampedTaskId;

/// Folds flat `ams_mapping` channel ids outside the documented space to the `-1` unmapped
/// sentinel, logging each one.
///
/// Valid ids are `-1` (unmapped), `0..=15` (4 standard units × 4 slots), `28..=36` (the AMS 3H's
/// nine slots), `37..=43` (the AMS 3P's seven slots) and `128..=135` (AMS-HT). Firmware rejects
/// anything else — `254`/`255` in particular — with a visible
/// `0700_8012`/`07FF_8012` error (`reference/05_materials_ams.md`, "External Spool Flat-Mapping
/// Restrictions").
///
/// Called from both `PrintJobConfig::with_ams` and `ProjectFileRequest::from_config`: the
/// builder is only a convenience, and `from_config` is the actual enforcement point, since
/// `ams_mapping` is a public field on a struct that is not `#[non_exhaustive]` (issue #120).
fn sanitize_flat_mapping(mapping: Vec<i32>, ctx: &str) -> Vec<i32> {
    mapping
        .into_iter()
        .map(|v| {
            if v == -1 || crate::ams::mapping::is_physical_flat_channel(v) {
                v
            } else {
                log::warn!("{ctx}: out-of-range flat channel id {v}, mapping to -1 (unmapped)");
                -1
            }
        })
        .collect()
}

/// Tri-state calibration setting: force every print, skip entirely, or let the firmware decide
/// based on whether the relevant calibration ran recently [REF-MQTT-LIFECYCLE].
///
/// Mirrors BambuStudio's own `getValueInt()` encoding for these fields (confirmed in
/// `bambu_networking.hpp`'s `auto_bed_leveling` member and `SelectMachine.cpp`'s
/// `ops_auto`-driven checkboxes): `Off` = 0, `On` = 1, `Auto` = 2 (skip if not needed recently).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CalibrationMode {
    /// Never run this calibration.
    Off,
    /// Always run this calibration.
    #[default]
    On,
    /// Let the firmware run it only if it wasn't done recently.
    Auto,
}

impl CalibrationMode {
    fn as_wire_i32(self) -> i32 {
        match self {
            CalibrationMode::Off => 0,
            CalibrationMode::On => 1,
            CalibrationMode::Auto => 2,
        }
    }

    fn as_wire_bool(self) -> bool {
        matches!(self, CalibrationMode::On)
    }
}

impl From<bool> for CalibrationMode {
    fn from(enabled: bool) -> Self {
        if enabled {
            CalibrationMode::On
        } else {
            CalibrationMode::Off
        }
    }
}
/// Physical nozzle ID of the H2C's fixed hotend.
///
/// **Not its extruder index.** The two namespaces overlap at these low numbers and mean
/// different things — see [`resolve_rack_nozzle_mapping`].
pub(crate) const RACK_FIXED_NOZZLE_ID: i32 = 1;
/// Extruder index of the H2C's fixed hotend, as it appears in a slot-to-extruder mapping.
pub(crate) const RACK_FIXED_EXTRUDER_ID: i32 = 1;
/// Extruder index of the H2C's swappable rack carriage.
pub(crate) const RACK_RACK_EXTRUDER_ID: i32 = 0;
/// Fixed length of the `nozzle_mapping` array on the wire, padded with `-1`.
pub(crate) const RACK_WIRE_SLOTS: usize = 32;

/// Returns whether `id` is a dock id in `ids`.
fn rack_id_in_range(id: i32, ids: &RangeInclusive<u8>) -> bool {
    (i32::from(*ids.start())..=i32::from(*ids.end())).contains(&id)
}

/// Translates a per-slot extruder mapping into an H2C `nozzle_mapping` of physical nozzle IDs.
///
/// `slot_extruders` holds one extruder index per filament slot, with any negative value meaning
/// "this slot is not printed". `rack_nozzle_id` is the physical ID of the rack position the
/// printer currently reports as live, which only the caller can know — the mounted hotend can
/// change between slicing and dispatch.
///
/// Returns a 32-slot vector of physical IDs (the fixed wire length), or `None` when it cannot
/// be resolved with confidence. **`None` means "omit the field entirely" and is the deliberate
/// failure mode, not an error path.** Omitting it returns the firmware to its own nozzle pick,
/// which is merely suboptimal; a *wrong* physical ID makes the printer level with one nozzle and
/// print with another millimetres off the bed. Upstream reached that failure twice, so this
/// declines rather than guesses when any of the following holds:
///
/// - the slot list is empty, or longer than the wire format carries;
/// - `layout` is not a [`NozzleLayout::Rack`] with a fixed hotend (the H2C), or `rack_nozzle_id`
///   is outside its dock ids. A rack with no fixed hotend (H3C, P3C) binds each hotend to its own
///   slots, so one caller-given rack nozzle can't route its filaments. BambuStudio sends those
///   printers only the mapping their firmware returns for `get_auto_nozzle_mapping`
///   (`DevNozzleMappingCtrl`, `DeviceCore/DevMappingNozzle.cpp`), and no mapping when it has none
///   (`SelectMachineDialog::on_send_print`);
/// - no slot actually needs the rack — BambuStudio omits `nozzle_mapping` for a fixed-hotend-only
///   plate, so this matches rather than naming a nozzle it need not name;
/// - a slot names a carriage an H2C does not have, meaning the file was mapped for another
///   machine and forwarding the value raw would name a physical nozzle by a foreign index.
///
/// # The two namespaces
///
/// Extruder indices and physical nozzle IDs overlap numerically and mean different things. On an
/// H2C the *fixed* hotend is extruder index `1` and physical ID `1`; the *rack* is extruder index
/// `0` and physical IDs `16..=21`. Passing an index where an ID belongs is the entire bug class
/// this function exists to prevent.
///
/// `layout` is the model's [`NozzleLayout`], which sets the dock range
/// ([`NozzleLayout::rack_nozzle_ids`]: `16..=21` on an H2C).
///
/// **Unverified on hardware here** — no H2C is available. Every value above is taken from
/// bambuddy's hardware-measured constants; see `reference/03_mqtt_telemetry.md` for the
/// measurements and the two corrections upstream made to them.
pub fn resolve_rack_nozzle_mapping(
    slot_extruders: &[i32],
    rack_nozzle_id: i32,
    layout: NozzleLayout,
) -> Option<Vec<i32>> {
    let NozzleLayout::Rack {
        fixed_hotend: true, ..
    } = layout
    else {
        return None;
    };
    let rack_nozzle_ids = layout.rack_nozzle_ids()?;
    if slot_extruders.is_empty() || slot_extruders.len() > RACK_WIRE_SLOTS {
        return None;
    }
    if !rack_id_in_range(rack_nozzle_id, &rack_nozzle_ids) {
        return None;
    }
    if !slot_extruders.contains(&RACK_RACK_EXTRUDER_ID) {
        return None;
    }

    // Built via `resize` rather than the `vec!` macro, which is only in the prelude under `std`
    // and would need a separate `alloc::vec` import on the no_std targets.
    let mut wire: Vec<i32> = Vec::with_capacity(RACK_WIRE_SLOTS);
    wire.resize(RACK_WIRE_SLOTS, -1);
    for (index, &extruder) in slot_extruders.iter().enumerate() {
        if extruder < 0 {
            continue;
        }
        wire[index] = match extruder {
            RACK_RACK_EXTRUDER_ID => rack_nozzle_id,
            RACK_FIXED_EXTRUDER_ID => RACK_FIXED_NOZZLE_ID,
            _ => return None,
        };
    }
    Some(wire)
}

/// Where a print job's AMS routing comes from: one mapping form or the other, never both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AmsSource {
    /// A flat `ams_mapping` channel array (one entry per project filament, `-1` = unmapped).
    /// No `ams_mapping2` is sent.
    Flat(Vec<i32>),
    /// Structured `ams_mapping2` entries. The flat array is derived from them, so the two
    /// wire arrays always agree index for index [REF-AMS-MAP].
    Structured(Vec<AmsMapping2Entry>),
}

/// Tool-changer rack routing for a print job: both inputs [`resolve_rack_nozzle_mapping`] needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NozzleRack {
    /// Extruder index per filament slot, negative for unprinted slots.
    pub slot_extruders: Vec<i32>,
    /// Physical nozzle ID of the rack position the printer currently reports as live, in the
    /// model's [`rack_nozzle_ids`](crate::quirks::ModelQuirks::rack_nozzle_ids) (`16..=21` on an
    /// H2C, `16..=24` on an H3C). The caller must supply this because
    /// the mounted hotend can change between slicing and dispatch, and bambino does not model
    /// rack telemetry.
    pub rack_nozzle_id: i32,
}

/// Where the printer finds a job's `.3mf`, which decides the start command's `url` [REF-MQTT-LIFECYCLE].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JobFileLocation {
    /// On the SD card or USB stick, uploaded over FTPS: `ftp://<name>`.
    #[default]
    Card,
    /// On internal storage, uploaded through the port-6000 file tunnel to `emmc`: `brtc://emmc/<name>`.
    ///
    /// The URL Bambu's own plugin sends after a tunnel upload to internal storage
    /// (open-bamboo-networking capture on a P2S), and the dispatch URL bambuddy records for H2,
    /// P2S and X2D jobs sent there (`print_storage.py`). Not yet sent by bambino to a printer.
    InternalStorage,
}

/// Which printer model a job's `.3mf` was sliced for, as [`PrinterClient::start_print`](crate::client::PrinterClient::start_print) checks it.
///
/// A slicer writes the printer type id into the file (`printer_model_id` in
/// `Metadata/slice_info.config`), and a file sliced for another model carries that model's start
/// G-code. An A1 file started on a P1S commanded X -48.2 with the soft endstops off, where the
/// P1S's own start G-code never goes below X 18, and the printer made loud grinding noises
/// (#657; the carriage hitting the frame is inferred, not observed). BambuStudio blocks that
/// send (`SelectMachineDialog::is_blocking_printing`,
/// `SelectMachine.cpp`), for a fresh slice and for a file already on the printer, whose plate
/// `printer_model_id` it fetches through the file tunnel; bambino refuses where Studio blocks.
///
/// Read the id with [`read_sliced_for`](crate::ftps::project::read_sliced_for), or take
/// [`PrinterFile::sliced_for`](crate::client::PrinterFile::sliced_for) from
/// [`PrinterClient::upload_file`](crate::client::PrinterClient::upload_file), and pass it to
/// [`PrintJobConfig::sliced_for`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SlicedFor {
    /// The caller gave no model for the file, so [`start_print`](crate::client::PrinterClient::start_print)
    /// looks it up on the printer. The default.
    ///
    /// BambuStudio checks a file already on the printer by fetching its `slice_info.config`
    /// through the file tunnel, and `start_print` does the same on a printer that serves the
    /// tunnel (needs `.with_file_tunnel()`): it lists the models on the file's storage, finds
    /// `job_filename`, and reads that member. A printer without the tunnel (P1 and A1 series),
    /// or any failure of that read, is refused with [`Error::ModelMismatch`], and the caller then
    /// supplies the id or overrides with [`PrintJobConfig::model_unchecked`]. FTPS can only read
    /// the member by downloading the whole file (FTPS has no `REST`), which `start_print` doesn't
    /// do. **The tunnel lookup is not verified on hardware (#637).**
    #[default]
    NotSupplied,
    /// The file's own `printer_model_id`, or `None` for a sliced file that records none.
    ///
    /// `Some(id)` is refused unless the printer's model accepts it
    /// ([`ModelQuirks::accepts_sliced_for`](crate::quirks::ModelQuirks::accepts_sliced_for)),
    /// and `None` is refused outright: a file that doesn't say what it was sliced for can't be
    /// told from a mismatched one.
    Model(Option<String>),
    /// The caller overrode the check, so the job is sent with a `log::warn!`.
    ///
    /// See [`PrintJobConfig::model_unchecked`] before using it.
    Unchecked,
}

/// The `url` prefix of a job on internal storage, after its file name is appended.
const INTERNAL_STORAGE_URL_PREFIX: &str = "brtc://emmc/";
/// The `url` prefix of a job on the card.
const CARD_URL_PREFIX: &str = "ftp://";

/// Structured configuration for submitting a print job [REF-MQTT-LIFECYCLE].
///
/// Replaces the positional parameter list on `start_print()` with named fields and sensible
/// defaults for calibration flags.
#[derive(Debug, Clone)]
pub struct PrintJobConfig {
    /// Filename of the `.3mf` file (e.g. "job.3mf"), on the card unless [`file_location`](Self::file_location) says otherwise.
    pub job_filename: String,
    /// Sliced plate gcode path inside the `.3mf` (e.g. "Metadata/plate_1.gcode").
    pub plate_gcode_path: String,
    /// User-friendly label for the print queue task.
    pub subtask_name: String,
    /// Unique 32-bit tracking identifier before clamping (see `ClampedTaskId`).
    pub raw_subtask_id: u64,
    /// Bed plate type, as BambuStudio's `bed_type_to_gcode_string` (`libslic3r/PrintConfig.hpp`) spells it.
    ///
    /// `"textured_plate"`, `"hot_plate"` (smooth PEI), `"cool_plate"`, `"eng_plate"`,
    /// `"supertack_plate"` or `"3d_effect_plate"`; bambuddy sends `"auto"`.
    pub bed_type: String,
    /// Whether to run automatic bed leveling before the print.
    pub bed_leveling: CalibrationMode,
    /// Whether to run dynamic flow calibration before the print.
    pub run_flow_calibration: CalibrationMode,
    /// Whether to run vibration compensation calibration before the print. Defaults to `Off`
    /// on every model, matching BambuStudio, which always sends `false` (see
    /// `reference/03_mqtt_telemetry.md`, "Default (`vibration_cali`)"). No tri-state companion
    /// field exists on the wire for this one, so `Auto` serializes identically to `Off` via
    /// `as_wire_bool()`.
    pub run_vibration_compensation: CalibrationMode,
    /// Whether timelapse capture is enabled.
    pub timelapse: bool,
    /// Whether to run first-layer inspection during the print.
    pub layer_inspect: bool,
    /// `None` defers to the quirks engine default in `PrinterClient::start_print()`.
    pub nozzle_offset_cali: Option<CalibrationMode>,
    /// AMS routing; `None` prints from the external spool (`use_ams: false`).
    pub ams: Option<AmsSource>,
    /// Tool-changer rack routing, set via [`PrintJobConfig::with_nozzle_rack`].
    ///
    /// Only consulted on a model whose quirks report [`has_nozzle_rack`].
    ///
    /// [`has_nozzle_rack`]: crate::quirks::ModelQuirks::has_nozzle_rack
    pub nozzle_rack: Option<NozzleRack>,
    /// BambuStudio's per-job "Nozzles and filaments of the same type share the same PA profile" switch; `None` sends nothing.
    ///
    /// Set it with [`pa_profile_sharing`](Self::pa_profile_sharing), which describes the wire
    /// encoding and its sources.
    pub pa_profile_shared_by_type: Option<bool>,
    /// Where the printer finds the file; [`JobFileLocation::Card`] unless
    /// [`from_internal_storage`](Self::from_internal_storage) was called.
    pub file_location: JobFileLocation,
    /// The printer model the file was sliced for, which
    /// [`start_print`](crate::client::PrinterClient::start_print) checks against the printer's own.
    ///
    /// [`SlicedFor::NotSupplied`] until [`sliced_for`](Self::sliced_for) or
    /// [`model_unchecked`](Self::model_unchecked) is called. While it is `NotSupplied`,
    /// `start_print` reads the file's `slice_info.config` through the port-6000 file tunnel where
    /// the printer serves it, and refuses where it doesn't or the read fails. A caller can instead
    /// read a local copy with [`read_sliced_for`](crate::ftps::project::read_sliced_for) or
    /// override. The tunnel lookup is not verified on hardware (#637).
    pub sliced_for: SlicedFor,
}

impl PrintJobConfig {
    /// Builds a job config with these defaults: bed leveling and flow calibration on,
    /// **timelapse recording and first-layer inspection on**, vibration compensation off, AMS
    /// disabled, and the model's own nozzle-offset-calibration default.
    ///
    /// **AMS disabled means the external spool.** A job sliced for AMS slots and started with
    /// this default prints from the external spool. No sender leaves the mapping out:
    /// BambuStudio derives one from the file's filaments and the loaded trays before every
    /// send, and bambuddy computes one when a job has none. Pass the mapping through
    /// [`with_ams`](Self::with_ams) or [`with_ams_mapping2`](Self::with_ams_mapping2). A caller
    /// that doesn't ask the user can derive one: read the plate's filaments with
    /// [`read_plate_filaments`](crate::ftps::project::read_plate_filaments) from a file it holds,
    /// then [`PrinterClient::derive_ams_mapping`](crate::client::PrinterClient::derive_ams_mapping),
    /// and check the result for unmatched filaments before sending. See
    /// `reference/05_materials_ams.md`, "Choosing a Mapping When the User Is Not Asked".
    pub fn new(
        job_filename: &str,
        plate_gcode_path: &str,
        subtask_name: &str,
        raw_subtask_id: u64,
        bed_type: &str,
    ) -> Self {
        Self {
            job_filename: String::from(job_filename),
            plate_gcode_path: String::from(plate_gcode_path),
            subtask_name: String::from(subtask_name),
            raw_subtask_id,
            bed_type: String::from(bed_type),
            bed_leveling: CalibrationMode::On,
            run_flow_calibration: CalibrationMode::On,
            run_vibration_compensation: CalibrationMode::Off,
            timelapse: true,
            layer_inspect: true,
            nozzle_offset_cali: None,
            ams: None,
            nozzle_rack: None,
            pa_profile_shared_by_type: None,
            file_location: JobFileLocation::Card,
            sliced_for: SlicedFor::NotSupplied,
        }
    }

    /// Supplies the printer type id the file was sliced for, so [`start_print`](crate::client::PrinterClient::start_print) can refuse a file for another model.
    ///
    /// `Some(id)` is the file's `printer_model_id`, from
    /// [`read_sliced_for`](crate::ftps::project::read_sliced_for) or
    /// [`PrinterFile::sliced_for`](crate::client::PrinterFile::sliced_for). `None` says the file
    /// was read and records no id, which is refused like a mismatch. See [`SlicedFor`].
    #[must_use]
    pub fn sliced_for(mut self, printer_model_id: Option<String>) -> Self {
        self.sliced_for = SlicedFor::Model(printer_model_id);
        self
    }

    /// Sends the job even when the file was sliced for another model, or records none.
    ///
    /// Also what to call when the file's id can't be had: a `.3mf` already on a printer without
    /// the file tunnel (P1 and A1 series), when no local copy is at hand for
    /// [`read_sliced_for`](crate::ftps::project::read_sliced_for).
    ///
    /// **Don't add this casually.** A file's start G-code is written for the model it was sliced
    /// for. An A1 file started on a P1S turned the soft endstops off and commanded X -48.2, 66 mm
    /// past anything the P1S's own start G-code commands, and the printer made loud grinding
    /// noises (#657). Use it only when the printer's own model really accepts the file, such as a
    /// model BambuStudio doesn't list as compatible but you know is.
    #[must_use]
    pub fn model_unchecked(mut self) -> Self {
        self.sliced_for = SlicedFor::Unchecked;
        self
    }

    /// Prints `job_filename` from internal storage, where [`FileTunnelClient::upload`](crate::file_tunnel::FileTunnelClient::upload) to `emmc` put it, instead of from the card.
    ///
    /// Sends `url: "brtc://emmc/<job_filename>"`; see [`JobFileLocation::InternalStorage`].
    #[must_use]
    pub fn from_internal_storage(mut self) -> Self {
        self.file_location = JobFileLocation::InternalStorage;
        self
    }

    /// Enables AMS and sets the flat slot-mapping array (`ams_mapping`).
    ///
    /// Values outside the documented flat channel space (`0..=15` standard AMS, `128..=135`
    /// AMS-HT, or `-1` unmapped) are folded to `-1` with a `log::warn!` — firmware rejects
    /// out-of-range values (254/255 in particular) with a visible error (`0700_8012`/
    /// `07FF_8012`; `reference/05_materials_ams.md`, "External Spool Flat-Mapping Restrictions").
    /// The `with_ams_mapping2`-derived path
    /// already sanitizes via `flat_channel_id_for_entry`; this mirrors it for the raw path
    /// (issue #56).
    ///
    /// This is a convenience, not the enforcement point: `ams` is a public field, so
    /// `ProjectFileRequest::from_config` re-runs the same sanitization at serialization time
    /// (issue #120). Bypassing this builder cannot produce an out-of-range flat channel on the
    /// wire.
    ///
    /// Replaces any mapping set by [`with_ams_mapping2`](Self::with_ams_mapping2).
    #[must_use]
    pub fn with_ams(mut self, mapping: Vec<i32>) -> Self {
        self.ams = Some(AmsSource::Flat(sanitize_flat_mapping(mapping, "with_ams")));
        self
    }

    /// Enables AMS with structured per-nozzle sub-mappings (`ams_mapping2`); the flat array is
    /// derived from them.
    ///
    /// Replaces any mapping set by [`with_ams`](Self::with_ams).
    #[must_use]
    pub fn with_ams_mapping2(mut self, mapping2: Vec<AmsMapping2Entry>) -> Self {
        self.ams = Some(AmsSource::Structured(mapping2));
        self
    }

    /// Enables or disables automatic bed leveling for this job.
    #[must_use]
    pub fn bed_leveling(mut self, mode: impl Into<CalibrationMode>) -> Self {
        self.bed_leveling = mode.into();
        self
    }

    /// Enables or disables flow calibration for this job.
    ///
    /// This is the printer's automatic flow dynamics (pressure advance) calibration. Whether the
    /// printer runs it is [`Capabilities::pa_calibration_support`](crate::client::Capabilities::pa_calibration_support);
    /// the field is sent either way, as before that answer existed. `CalibrationMode::Auto` is
    /// narrower: [`PrinterClient::start_print`](crate::client::PrinterClient::start_print) refuses
    /// it unless [`Capabilities::pa_calibration_auto_support`](crate::client::Capabilities::pa_calibration_auto_support)
    /// allows it.
    ///
    /// With calibration Off, each slot's manually set K-value (PA profile) applies instead; see
    /// [`pa_profile_sharing`](Self::pa_profile_sharing) for which ones.
    #[must_use]
    pub fn flow_calibration(mut self, mode: impl Into<CalibrationMode>) -> Self {
        self.run_flow_calibration = mode.into();
        self
    }

    /// Enables or disables vibration compensation calibration for this job. No tri-state
    /// companion field exists on the wire for this one, so `CalibrationMode::Auto` serializes
    /// identically to `Off`.
    #[must_use]
    pub fn vibration_compensation(mut self, mode: impl Into<CalibrationMode>) -> Self {
        self.run_vibration_compensation = mode.into();
        self
    }

    /// Enables or disables timelapse capture for this job.
    #[must_use]
    pub fn timelapse(mut self, enabled: bool) -> Self {
        self.timelapse = enabled;
        self
    }

    /// Enables or disables first-layer inspection for this job.
    #[must_use]
    pub fn layer_inspect(mut self, enabled: bool) -> Self {
        self.layer_inspect = enabled;
        self
    }

    /// Supplies the tool-changer rack routing for this job (H2C only).
    ///
    /// `slot_extruders` is one extruder index per filament slot (negative = slot not printed);
    /// `rack_nozzle_id` is the physical ID of the live rack position, checked against `model`'s
    /// [`rack_nozzle_ids`](crate::quirks::ModelQuirks::rack_nozzle_ids). See
    /// [`resolve_rack_nozzle_mapping`] for how they combine and when the resulting
    /// `nozzle_mapping` is deliberately omitted. Ignored entirely on non-rack models, where
    /// `rack_nozzle_id` is not checked.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidArgument`] when `model` has a rack and `rack_nozzle_id` is outside its
    ///   dock ids, rather than silently sending no mapping.
    /// - [`Error::InvalidArgument`] on a rack with no fixed hotend (H3C, P3C), where each hotend
    ///   feeds its own slots and one rack nozzle can't route the job: see
    ///   [`resolve_rack_nozzle_mapping`].
    pub fn with_nozzle_rack(
        mut self,
        slot_extruders: Vec<i32>,
        rack_nozzle_id: i32,
        model: PrinterModel,
    ) -> Result<Self, Error> {
        if let NozzleLayout::Rack {
            fixed_hotend: false,
            ..
        } = model.quirks().nozzle_layout()
        {
            return Err(Error::InvalidArgument(
                format!(
                    "{model} binds each rack hotend to its own slots, so a single rack nozzle \
                     can't route its filaments: start the job without with_nozzle_rack"
                )
                .into(),
            ));
        }
        if let Some(ids) = model.quirks().rack_nozzle_ids()
            && !rack_id_in_range(rack_nozzle_id, &ids)
        {
            return Err(Error::InvalidArgument(
                format!(
                    "rack_nozzle_id {rack_nozzle_id} is not a rack position on {model} ({}..={})",
                    ids.start(),
                    ids.end()
                )
                .into(),
            ));
        }
        self.nozzle_rack = Some(NozzleRack {
            slot_extruders,
            rack_nozzle_id,
        });
        Ok(self)
    }

    /// Sets BambuStudio's per-job PA profile switch, sent as `extrude_cali_manual_mode`.
    ///
    /// It decides which manually set K-values apply when flow dynamics calibration is Off
    /// (Bambu Lab wiki, *Flow Dynamics Calibration*, the H2C section):
    ///
    /// * `true` (the switch on, BambuStudio's default): a slot's K-value applies when the slot's
    ///   filament *type* and the bound nozzle *type* match its PA profile.
    /// * `false`: only when the filament and nozzle are exactly the ones in the profile.
    ///
    /// The wiki introduces it for the H2C's multi-nozzle rack, where the nozzle a slot prints
    /// with isn't known when its profile is chosen. BambuStudio's Send dialog labels it
    /// "Nozzles and filaments of the same type share the same PA profile", sends `0` when on and
    /// `1` when off (`SelectMachineDialog`, `m_pa_value_switch`), and shows it only when flow
    /// dynamics calibration is off and the printer reports `fun2` bit 3.
    ///
    /// The key is `extrude_cali_manual_mode`: BambuStudio puts it under that name in a `print`
    /// command (`DevNozzleMappingCtrl::CtrlGetAutoNozzleMappingV0`) and bambuddy sends it in
    /// every `project_file` as a constant `0` (`bambu_mqtt.py`). BambuStudio's own
    /// `project_file` is assembled by its closed-source plugin, so its name there is inferred.
    ///
    /// [`PrinterClient::start_print`](crate::client::PrinterClient::start_print) refuses a job
    /// that sets this unless
    /// [`pa_mode_support`](crate::client::Capabilities::pa_mode_support) allows it.
    #[must_use]
    pub fn pa_profile_sharing(mut self, shared_by_type: bool) -> Self {
        self.pa_profile_shared_by_type = Some(shared_by_type);
        self
    }

    /// Overrides the model's default nozzle-offset-calibration behavior for this job.
    #[must_use]
    pub fn nozzle_offset_calibration(mut self, mode: impl Into<CalibrationMode>) -> Self {
        self.nozzle_offset_cali = Some(mode.into());
        self
    }
}

/// Represents the conditional, polymorphic typing needed for the `ams_mapping` key [REF-MQTT-LIFECYCLE].
///
/// **The Polymorphic Mapping Rule:**
/// * When `use_ams` is `false` (external spool mode), the key must serialize to an empty string `""`.
/// * When `use_ams` is `true` (AMS active mode), the key must serialize as an integer array (e.g. `[0, -1, 1]`).
///
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AmsMappingTable {
    /// External-spool mode: serializes to an empty string.
    Inactive,
    /// AMS active mode: serializes to an integer slot-mapping array.
    Active(Vec<i32>),
}

impl Serialize for AmsMappingTable {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Inactive => serializer.serialize_str(""),
            Self::Active(mapping) => mapping.serialize(serializer),
        }
    }
}

/// Payload layout to submit and execute a physical `.3mf` print from MicroSD card storage.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectFilePayload {
    /// Wire command name, always `"project_file"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Target file path of the internal sliced plate payload (e.g. "Metadata/plate_1.gcode").
    pub param: String,
    /// User-friendly label associated with the print queue task.
    pub subtask_name: String,
    /// Unique 32-bit tracking identifier (Clamped to prevent overflow lockups).
    pub subtask_id: String,
    /// Dynamic flow (pressure advance) calibration flag, duplicating `extrude_cali_flag` under
    /// its own key. bambuddy cites a real production incident (#1478) where a
    /// consumer relying on the wrong one of these two calibration flags silently skipped
    /// calibration — both are sent so no observer can pick the wrong field.
    pub flow_cali: bool,
    /// Slicer preset profile ID. Always `"0"` — confirmed against bambuddy and pybambu, both
    /// of which hardcode this value; no observed non-zero case.
    pub profile_id: &'static str,
    /// Per-submission project tracking ID. Set equal to `subtask_id` — bambuddy's
    /// `send_start_print_command` (`bambu_mqtt.py`) mints one fresh ID per
    /// submission and reuses it for `subtask_id`/`project_id`/`task_id` alike; bambino's
    /// `subtask_id` already carries the same "fresh per submission" contract via its own doc
    /// comment, so reusing it here satisfies the same invariant bambuddy's fix relies on
    /// (avoiding the task-continuation firmware bug, #1042/#1011) without inventing a second
    /// ID-minting mechanism.
    pub project_id: String,
    /// Per-submission task tracking ID. See `project_id`'s doc comment — same value, same
    /// reasoning.
    pub task_id: String,
    /// The job's `.3mf` file name (e.g., "job.3mf"); `url` says where it is stored.
    pub file: String,
    /// Where the printer finds the file: `ftp://<name>` on the card, or `brtc://emmc/<name>` on internal storage ([`JobFileLocation`]) [REF-MQTT-LIFECYCLE].
    pub url: String,
    /// Whether timelapse capture is enabled for this job.
    pub timelapse: bool,
    /// Bed plate type used for the print; see [`PrintJobConfig::bed_type`] for the values.
    pub bed_type: String,
    /// Whether to run automatic bed leveling before the print. `true` only for `CalibrationMode::On`
    /// — `Auto` is carried by the companion `auto_bed_leveling` int, not by setting this `true`.
    pub bed_leveling: bool,
    /// Tri-state companion to `bed_leveling`: `0`=off, `1`=on, `2`=auto (skip if leveled recently).
    /// bed_leveling itself must stay a strict JSON bool on every model — real captures showed
    /// integer-encoding it disrupts flow calibration on H2S (see reference/03_mqtt_telemetry.md);
    /// this separate int field is how BambuStudio expresses Auto instead
    /// (`bambu_networking.hpp`'s `auto_bed_leveling` member, confirmed against bambuddy's wire capture).
    pub auto_bed_leveling: i32,
    /// Controls dynamic flow calibration: `0`=off, `1`=on, `2`=auto (skip if calibrated recently).
    pub extrude_cali_flag: i32,
    /// Active nozzle offset verification flag (Used primarily on IDEX and tool-changers):
    /// `0`=off, `1`=on, `2`=auto (skip if calibrated recently).
    pub nozzle_offset_cali: i32,
    /// Whether vibration compensation calibration ran as part of this job.
    pub vibration_cali: bool,
    /// Physical nozzle ID per filament slot on tool-changer models, `-1` for unprinted slots.
    ///
    /// Omitted from the wire entirely when `None`, which is the case for every non-rack model and
    /// for a rack model whose routing could not be resolved with confidence — firmware then picks
    /// the nozzle itself. See [`resolve_rack_nozzle_mapping`] for why omission beats guessing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_mapping: Option<Vec<i32>>,
    /// Whether layer inspection (first-layer scan) ran as part of this job.
    pub layer_inspect: bool,
    /// Triggers physical AMS multiplexer material routing. Must strictly be serialized as a boolean.
    pub use_ams: bool,
    /// Polymorphic representation enforcing empty strings on external spools vs integer arrays on standard channels.
    pub ams_mapping: AmsMappingTable,
    /// Structured sub-mappings for advanced material and multi-AMS routing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ams_mapping2: Option<Vec<AmsMapping2Entry>>,
    /// PA profile switch: `0` = same-type nozzles and filaments share one PA profile, `1` = they don't.
    ///
    /// Omitted unless [`PrintJobConfig::pa_profile_sharing`] set it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extrude_cali_manual_mode: Option<i32>,
}

/// Submits a `.3mf` print job from the SD card for execution.
pub type ProjectFileRequest = super::Print<ProjectFilePayload>;

impl ProjectFileRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "project_file";

    /// Constructs a print job request from a `PrintJobConfig`, model, and sequence ID.
    ///
    /// `nozzle_offset_cali` is gated on the model's `supports_nozzle_offset_calibration()`
    /// quirk as a hard ceiling, not a default: it is enabled automatically on IDEX and
    /// tool-changer platforms when the caller left it `None`, and forced off on every
    /// single-nozzle model even when the caller explicitly asked for it — the printer has no
    /// second carriage to calibrate.
    ///
    /// **Polymorphic Warning [REF-MQTT-LIFECYCLE]:**
    /// `use_ams` is serialized strictly as a JSON boolean. On dual-nozzle IDEX systems,
    /// serializing this field as an integer (e.g., `1` / `0`) causes the printer's JSON engine
    /// to treat the value as the physical carriage index (Target nozzle 1) instead of material
    /// routing parameters.
    pub fn from_config(
        config: &PrintJobConfig,
        sequence_id: impl Into<ClampedTaskId>,
        model: PrinterModel,
    ) -> Self {
        let url = match config.file_location {
            JobFileLocation::Card => format!("{CARD_URL_PREFIX}{}", config.job_filename),
            JobFileLocation::InternalStorage => {
                format!("{INTERNAL_STORAGE_URL_PREFIX}{}", config.job_filename)
            }
        };

        let quirks = model.quirks();
        let is_single_nozzle = quirks.physical_nozzle_count() == 1;

        // Normalize before anything reads it. `ams` is a public field, so a caller can set
        // `MaterialSource::ExternalSpoolLeft`'s `{254, 0}` — documented IDEX-only — on a
        // single-nozzle printer, where `reference/05_materials_ams.md` ("Virtual Slot Remapping on
        // Single-Nozzle Platforms") says the payload must
        // always carry `255`: transmitting `254` targets physical AMS tray 0 instead of the
        // external spool and yields firmware error `0700_8012` (issue #119).
        let mapping2 = match &config.ams {
            Some(AmsSource::Structured(mapping2)) => {
                let mut mapping2 = mapping2.clone();
                if is_single_nozzle {
                    for entry in mapping2
                        .iter_mut()
                        .filter(|e| e.ams_id == AMS_EXTERNAL_SPOOL_DEPUTY_ID)
                    {
                        log::warn!(
                            "from_config: ams_mapping2 entry uses the IDEX deputy external-spool id {} on a single-nozzle model; normalizing to {}",
                            AMS_EXTERNAL_SPOOL_DEPUTY_ID,
                            AMS_EXTERNAL_SPOOL_MAIN_ID
                        );
                        entry.ams_id = AMS_EXTERNAL_SPOOL_MAIN_ID;
                    }
                }
                Some(mapping2)
            }
            _ => None,
        };

        // The flat array is derived from `ams_mapping2` whenever that is the source, so the two
        // keep the 1:1 index pairing the firmware relies on [REF-AMS-MAP]. The raw path is
        // sanitized here rather than trusting `with_ams` to have done it: `ams` is public, so
        // `AmsSource::Flat(vec![255])` bypasses the builder entirely (issue #120). The
        // mapping2-derived branch is already sanitized by `flat_channel_id_for_entry`.
        let use_ams = match (&config.ams, &mapping2) {
            (Some(_), Some(mapping2)) => is_external_spool_safety_valid(is_single_nozzle, mapping2),
            (Some(AmsSource::Flat(flat)), None) => {
                is_external_spool_safety_valid_flat(is_single_nozzle, flat)
            }
            _ => false,
        };
        let mapping = match (&config.ams, &mapping2) {
            _ if !use_ams => AmsMappingTable::Inactive,
            (_, Some(mapping2)) => {
                AmsMappingTable::Active(mapping2.iter().map(flat_channel_id_for_entry).collect())
            }
            (Some(AmsSource::Flat(flat)), _) => {
                AmsMappingTable::Active(sanitize_flat_mapping(flat.clone(), "from_config"))
            }
            _ => AmsMappingTable::Inactive,
        };

        // Hard gate, not a default: `reference/03_mqtt_telemetry.md` restricts
        // `nozzle_offset_cali` to multi-nozzle platforms and upstream bambuddy blocks it the
        // same way. Consulting the quirk only inside `unwrap_or_else` meant an explicit
        // `.nozzle_offset_calibration(true)` serialized `nozzle_offset_cali: 1` to a P1S/A1/X1
        // that has no second carriage to calibrate.
        let nozzle_offset = if quirks.supports_nozzle_offset_calibration() {
            config.nozzle_offset_cali.unwrap_or(CalibrationMode::On)
        } else {
            CalibrationMode::Off
        };

        // Resolved through the quirks engine rather than a model match, per the Key Invariants.
        // Both inputs are required and the resolver declines rather than guesses — every path
        // that cannot name the right physical nozzle with confidence lands on `None`, which omits
        // the field and returns firmware to its own pick.
        let nozzle_mapping = config.nozzle_rack.as_ref().and_then(|rack| {
            resolve_rack_nozzle_mapping(
                &rack.slot_extruders,
                rack.rack_nozzle_id,
                quirks.nozzle_layout(),
            )
        });

        // subtask_id/project_id/task_id all share one value — bambuddy mints a
        // single fresh ID per submission and reuses it for all three; see ProjectFilePayload's
        // `project_id` doc comment for why reusing bambino's own subtask_id here is equivalent.
        let submission_id = ClampedTaskId::from(config.raw_subtask_id).to_string();

        Self {
            print: ProjectFilePayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                param: config.plate_gcode_path.clone(),
                subtask_name: config.subtask_name.clone(),
                subtask_id: submission_id.clone(),
                flow_cali: config.run_flow_calibration.as_wire_bool(),
                profile_id: "0",
                project_id: submission_id.clone(),
                task_id: submission_id,
                file: config.job_filename.clone(),
                url,
                timelapse: config.timelapse,
                bed_type: config.bed_type.clone(),
                bed_leveling: config.bed_leveling.as_wire_bool(),
                auto_bed_leveling: config.bed_leveling.as_wire_i32(),
                extrude_cali_flag: config.run_flow_calibration.as_wire_i32(),
                nozzle_offset_cali: nozzle_offset.as_wire_i32(),
                vibration_cali: config.run_vibration_compensation.as_wire_bool(),
                nozzle_mapping,
                layer_inspect: config.layer_inspect,
                use_ams,
                ams_mapping: mapping,
                // Gated on the *computed* `use_ams` (not `config.use_ams`) so a tripped
                // `is_external_spool_safety_valid` interlock can never leave the wire payload
                // internally contradictory (`use_ams: false` alongside a populated
                // `ams_mapping2` array) — see [REF-MQTT-LIFECYCLE] for the firmware error
                // (`0700_8012`) this shape causes.
                ams_mapping2: mapping2.filter(|_| use_ams),
                extrude_cali_manual_mode: config
                    .pa_profile_shared_by_type
                    .map(|shared| if shared { 0 } else { 1 }),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_flat_mapping_keeps_ams_3h_channels() {
        // The AMS 3H's flat channels are its global tray ids 28..=36.
        let kept: Vec<i32> = (28..=36).collect();
        assert_eq!(sanitize_flat_mapping(kept.clone(), "test"), kept);
        assert_eq!(
            sanitize_flat_mapping(vec![27, 44, 28, 254], "test"),
            vec![-1, -1, 28, -1]
        );
    }

    #[test]
    fn sanitize_flat_mapping_keeps_ams_3p_channels() {
        // The AMS 3P's flat channels are its global tray ids 37..=43.
        let kept: Vec<i32> = (37..=43).collect();
        assert_eq!(sanitize_flat_mapping(kept.clone(), "test"), kept);
        assert_eq!(
            sanitize_flat_mapping(vec![36, 44, 37], "test"),
            vec![36, -1, 37]
        );
    }

    #[test]
    fn url_follows_the_file_location() {
        let config =
            PrintJobConfig::new("job.gcode.3mf", "Metadata/plate_1.gcode", "job", 1, "auto");
        let card = ProjectFileRequest::from_config(&config, 1u64, PrinterModel::P2S);
        assert_eq!(card.print.url, "ftp://job.gcode.3mf");
        let internal = ProjectFileRequest::from_config(
            &config.from_internal_storage(),
            1u64,
            PrinterModel::P2S,
        );
        assert_eq!(internal.print.url, "brtc://emmc/job.gcode.3mf");
        assert_eq!(internal.print.file, "job.gcode.3mf");
    }
}
