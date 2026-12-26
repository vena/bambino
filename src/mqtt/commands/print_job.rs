//! Print job dispatch (file selection, AMS material mapping, plate/timelapse config).

#[cfg(not(feature = "std"))]
use alloc::collections::BTreeMap;
#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use core::ops::RangeInclusive;
#[cfg(feature = "std")]
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ams::ids::{
    AMS_EXTERNAL_INPUT_ID_MIN, AMS_EXTERNAL_SPOOL_DEPUTY_ID, AMS_EXTERNAL_SPOOL_MAIN_ID,
    is_external_spool_id, normalize_ams_unit_id,
};
use crate::ams::mapping::{
    AMS_MAX_PROJECT_FILAMENTS, AmsMapping2Entry, MaterialSource, flat_channel_id_for_entry,
};
use crate::ams::{
    AmsMappingResult, is_external_spool_safety_valid, is_external_spool_safety_valid_flat,
};
use crate::client::{PrinterFile, StorageKind};
use crate::error::Error;
use crate::ftps::project::{PlateFilaments, SlicedNozzle};
use crate::models::PrinterModel;
use crate::quirks::{NozzleLayout, RACK_NOZZLE_ID_BASE};
use crate::types::telemetry::{
    AmsStatusReport, AmsTray, NozzleCollection, NozzleFlow, NozzleInfo, VirtualTray,
    deserialize_permissive_opt_int, deserialize_permissive_opt_string,
    deserialize_permissive_string,
};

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
/// `keep_input` also keeps an external input id. A rack printer's `247..=253` goes out as its own
/// id, as BambuStudio's `SelectMachineDialog::get_ams_mapping_result` (`SelectMachine.cpp`)
/// writes it, which turns only `254`/`255` into `-1` (#698).
///
/// Called from both `PrintJobConfig::with_ams` and `ProjectFileRequest::from_config`: the
/// builder is only a convenience, and `from_config` is the actual enforcement point, since
/// `ams_mapping` is a public field on a struct that is not `#[non_exhaustive]` (issue #120).
/// `with_ams` has no model, so it keeps every `247..=253`. `from_config` keeps only the model's
/// own inputs.
fn sanitize_flat_mapping(
    mapping: Vec<i32>,
    ctx: &str,
    keep_input: impl Fn(u8) -> bool,
) -> Vec<i32> {
    mapping
        .into_iter()
        .map(|v| {
            if v == -1 || is_sent_flat_channel(v, &keep_input) {
                v
            } else {
                log::warn!("{ctx}: out-of-range flat channel id {v}, mapping to -1 (unmapped)");
                -1
            }
        })
        .collect()
}

/// Whether flat channel `v` goes out as itself and feeds a filament; anything else is sent as `-1`.
///
/// `keep_input` says which of the external inputs `247..=253` count.
pub(crate) fn is_sent_flat_channel(v: i32, keep_input: impl Fn(u8) -> bool) -> bool {
    crate::ams::mapping::is_physical_flat_channel(v)
        || u8::try_from(v).is_ok_and(|id| is_rack_input_id(id) && keep_input(id))
}

/// Whether `id` is a per-hotend external input outside the legacy `254`/`255`: `247..=253`.
fn is_rack_input_id(id: u8) -> bool {
    id >= AMS_EXTERNAL_INPUT_ID_MIN && !is_external_spool_id(id)
}

/// The flat `ams_mapping` channel for `entry` on `quirks`'s model.
///
/// As [`flat_channel_id_for_entry`], except that one of the model's own inputs `247..=253` is
/// its own id rather than `-1`, as BambuStudio's `get_ams_mapping_result` sends it (#698).
fn flat_channel_for_model(entry: &AmsMapping2Entry, quirks: &crate::quirks::ModelQuirks) -> i32 {
    if is_rack_input_id(entry.ams_id) && quirks.is_external_spool_id(entry.ams_id) {
        i32::from(entry.ams_id)
    } else {
        flat_channel_id_for_entry(entry)
    }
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
/// BambuStudio's `MAX_PHYSICAL_FILAMENT_COUNT`: the most filaments its printer protocol addresses.
///
/// It caps the `nozzle_mapping` a job sends and bounds the filament ids of a
/// `get_auto_nozzle_mapping` request.
pub(crate) const NOZZLE_MAPPING_MAX_ENTRIES: usize = 32;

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
///   (`SelectMachineDialog::on_send_print`). bambino's equivalent is
///   [`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping)
///   with [`PrintJobConfig::with_nozzle_mapping`];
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

/// The bed plate type a job sends as `bed_type`.
///
/// The wire strings are BambuStudio's `bed_type_to_gcode_string` (`libslic3r/PrintConfig.hpp`).
/// [`Auto`](Self::Auto) is what bambuddy's `start_print` and ha-bambulab's `PRINT_PROJECT_FILE`
/// (`pybambu/commands.py`) send to every model. What the firmware does with each value is not
/// verified on hardware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum BedType {
    /// `"auto"`: the printer uses the plate it has.
    #[default]
    Auto,
    /// `"cool_plate"`.
    CoolPlate,
    /// `"eng_plate"`.
    EngineeringPlate,
    /// `"hot_plate"`, the smooth PEI plate.
    HighTempPlate,
    /// `"textured_plate"`.
    TexturedPeiPlate,
    /// `"supertack_plate"`.
    SupertackPlate,
    /// `"3d_effect_plate"`.
    Effect3dPlate,
}

impl BedType {
    /// The string the `project_file` command carries as `bed_type`.
    #[must_use]
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::CoolPlate => "cool_plate",
            Self::EngineeringPlate => "eng_plate",
            Self::HighTempPlate => "hot_plate",
            Self::TexturedPeiPlate => "textured_plate",
            Self::SupertackPlate => "supertack_plate",
            Self::Effect3dPlate => "3d_effect_plate",
        }
    }

    /// Parses the slicer's config spelling of a bed type, as a `.3mf` records it.
    ///
    /// The names are BambuStudio's `s_keys_map_BedType` (`PrintConfig.cpp`): `"Cool Plate"`,
    /// `"Engineering Plate"`, `"High Temp Plate"`, `"Textured PEI Plate"`,
    /// `"Supertack Plate"` and `"3D Effect Plate"`. `"Default Plate"` and any other name is
    /// `None`.
    #[must_use]
    pub fn from_slicer_name(name: &str) -> Option<Self> {
        match name {
            "Cool Plate" => Some(Self::CoolPlate),
            "Engineering Plate" => Some(Self::EngineeringPlate),
            "High Temp Plate" => Some(Self::HighTempPlate),
            "Textured PEI Plate" => Some(Self::TexturedPeiPlate),
            "Supertack Plate" => Some(Self::SupertackPlate),
            "3D Effect Plate" => Some(Self::Effect3dPlate),
            _ => None,
        }
    }

    /// Parses a plate type in its wire spelling, as `Metadata/plate_<N>.json` records a plate's `bed_type`.
    ///
    /// BambuStudio writes it with `bed_type_to_gcode_string` (`Plater::priv::generate_first_layer_bbox`),
    /// the spelling [`as_wire`](Self::as_wire) gives. `"auto"` names no plate, so it is `None`, as
    /// is any other string.
    pub(crate) fn from_plate_name(name: &str) -> Option<Self> {
        [
            Self::CoolPlate,
            Self::EngineeringPlate,
            Self::HighTempPlate,
            Self::TexturedPeiPlate,
            Self::SupertackPlate,
            Self::Effect3dPlate,
        ]
        .into_iter()
        .find(|bed| bed.as_wire() == name)
    }
}

/// The print queue label for a file: its name without a trailing `.gcode.3mf`, else without a trailing `.3mf`, else unchanged.
///
/// BambuStudio's `SelectMachineDialog::on_send_print` (`SelectMachine.cpp`), `FROM_SDCARD_VIEW`
/// branch.
fn default_subtask_name(job_filename: &str) -> &str {
    job_filename
        .strip_suffix(".gcode.3mf")
        .or_else(|| job_filename.strip_suffix(".3mf"))
        .unwrap_or(job_filename)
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

impl AmsSource {
    /// The first filament (1-based) past the 32-entry limit that this mapping feeds from a tray on `quirks`'s model.
    ///
    /// `None` means [`ProjectFileRequest::from_config`] can cut the array without losing a
    /// filament. A flat channel the command would send as `-1` feeds nothing.
    pub(crate) fn mapped_past_limit(&self, quirks: &crate::quirks::ModelQuirks) -> Option<usize> {
        let past_limit = match self {
            Self::Flat(flat) => flat
                .iter()
                .skip(AMS_MAX_PROJECT_FILAMENTS)
                .position(|&v| is_sent_flat_channel(v, |id| quirks.is_external_spool_id(id))),
            Self::Structured(entries) => entries
                .iter()
                .skip(AMS_MAX_PROJECT_FILAMENTS)
                .position(|entry| *entry != AmsMapping2Entry::UNMAPPED),
        };
        past_limit.map(|index| AMS_MAX_PROJECT_FILAMENTS + index + 1)
    }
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

/// How a print job's `nozzle_mapping` is chosen: the H2C's rack routing, or what the printer's firmware returned.
///
/// Set by [`PrintJobConfig::with_nozzle_rack`] or [`PrintJobConfig::with_nozzle_mapping`]; the
/// last of the two called wins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NozzleRouting {
    /// The H2C's rack routing, resolved by [`resolve_rack_nozzle_mapping`].
    Rack(NozzleRack),
    /// A `mapping` the firmware returned for `get_auto_nozzle_mapping`, sent as `nozzle_mapping`
    /// as it is, on a model with a nozzle rack.
    ///
    /// From [`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping).
    Firmware(Vec<i32>),
}

/// Where the printer finds a job's `.3mf`, which decides the start command's `url` [REF-MQTT-LIFECYCLE].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JobFileLocation {
    /// At the root of the SD card or USB stick, uploaded over FTPS: `ftp://<name>`.
    ///
    /// `start_print` refuses a name in a folder. [`PrintJobConfig::for_file`] starts a folder
    /// file listed through the file tunnel, or over FTPS on a model whose card mount is known.
    #[default]
    Card,
    /// On internal storage, uploaded through the port-6000 file tunnel to `emmc`: `brtc://emmc/<name>`.
    ///
    /// The URL Bambu's own plugin sends after a tunnel upload to internal storage
    /// (open-bamboo-networking capture on a P2S), and the dispatch URL bambuddy records for H2,
    /// P2S and X2D jobs sent there (`print_storage.py`). Not yet sent by bambino to a printer.
    InternalStorage,
    /// A file the printer's file system listed through the file tunnel, on the given storage: `file://<absolute path>`.
    ///
    /// [`PrintJobConfig::for_file`] sets it, and `job_filename` then holds the listed absolute
    /// path (`/media/usb0/x.3mf`, `/userdata/model/history/x.gcode.3mf`), so the url is
    /// `file:///media/usb0/x.3mf`. BambuStudio's "Print" on a file in the device file system
    /// (`MediaFilePanel.cpp`, an `F_MODEL` file) strips the leading `/` from the listed path and
    /// runs `SelectMachineDialog` as `from_sdcard_view`; the network plugin rebuilds the url as
    /// `file://` + `/` + that path (open-bamboo-networking `print_job_naming.cpp`
    /// `build_file_url`, used by `Agent::run_sdcard_print_job`). That project's
    /// `research/08.08-print-abi.md`, "URL schemes for model location", records
    /// `file:///media/usb0/cache/<name>` captured on a secured X2D ("open exactly that file,
    /// typical for Print from Device"), and bambuddy's `_capture_report_project_file`
    /// (`bambu_mqtt.py`) saw an H2S screen start echo `file:///userdata/model/history/<name>.gcode.3mf`.
    /// **Unverified on bambino's own hardware: no printer with the file tunnel was available.**
    /// The storage decides which tunnel label `start_print`'s model lookup lists.
    DevicePath(StorageKind),
    /// A card file at the absolute path an FTPS listing gave (`/cache/x.3mf`): `file://<card mount><path>`.
    ///
    /// [`PrintJobConfig::for_file`] sets it for a file listed over FTPS, with `job_filename` the
    /// listed path. The card's mount point is the model's
    /// [`card_mount_path`](crate::quirks::ModelQuirks::card_mount_path), so on a P1S the url is
    /// `file:///sdcard/cache/x.3mf`. Measured on a P1S (`01.10.00.00`, #765): that form starts
    /// a file in `/cache` and one at the root, while `ftp://cache/x.3mf` and `ftp:///cache/x.3mf`
    /// raise `0500_4003` or `0500_C010` seconds after a `success` ack, because `ftp://` reaches
    /// only the card root. On a model without a known mount the url falls back to
    /// `ftp://<path>`, which is right only for a root file, so
    /// [`start_print`](crate::client::PrinterClient::start_print) refuses a file in a folder there.
    CardPath,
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
/// Read the id with [`ProjectRead::sliced_for`](crate::ftps::project::ProjectRead::sliced_for)
/// from [`read_project`](crate::ftps::project::read_project), or take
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
    /// `job_filename`, and reads that member. A printer without the tunnel (P1 and A1 series)
    /// streams the card file over FTPS instead: the model named at the front of the file
    /// answers when a supported model carries that name, and otherwise, since FTPS has no
    /// `REST`, the file is read until `slice_info.config` has passed, about a full download. Any failure of either read is refused with [`Error::ModelMismatch`], and
    /// the caller then supplies the id or overrides with [`PrintJobConfig::model_unchecked`].
    /// Supplying the id skips the read. **The tunnel lookup is not verified on hardware
    /// (#637), nor is the FTPS read's timing (#717).**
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
/// The `url` prefix of a job at an absolute path in the printer's file system.
const DEVICE_PATH_URL_PREFIX: &str = "file://";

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
    ///
    /// [`PrintJobConfig::new`] derives it from `job_filename`; set it with
    /// [`subtask_name`](Self::subtask_name).
    pub subtask_name: String,
    /// The tracking identifier shared by `subtask_id`, `project_id` and `task_id`, before clamping (see `ClampedTaskId`).
    ///
    /// `None` (the default) uses the start request's own sequence id, which is fresh per
    /// submission. Set it with [`subtask_id`](Self::subtask_id). It stays an unclamped `u64`
    /// until `start_print` builds the request.
    pub raw_subtask_id: Option<u64>,
    /// The bed plate type sent as `bed_type`; [`BedType::Auto`] by default.
    ///
    /// What BambuStudio sends for a file already on the printer is the bed type of the plate
    /// open in its own project (`PrintJob::process`, `curr_plate->get_bed_type(true)` when
    /// `plate_data.is_valid` is false), not the file's, so `Auto` is the default. A caller that
    /// wants the file's plate type reads it from the file with
    /// [`ProjectRead::bed_type`](crate::ftps::project::ProjectRead::bed_type) (from
    /// [`PrinterClient::read_project`](crate::client::PrinterClient::read_project) or
    /// [`read_print_dialog`](crate::client::PrinterClient::read_print_dialog)). The file records
    /// it in `Metadata/model_settings.config` per plate (`bed_type`, only when the plate
    /// overrides) or `Metadata/project_settings.config` (`curr_bed_type`), BambuStudio
    /// `_add_model_config_file_to_archive` (`bbs_3mf.cpp`); [`BedType::from_slicer_name`] parses
    /// the spelling. **What the firmware does with each value is not verified on hardware.**
    pub bed_type: BedType,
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
    ///
    /// Opt-in: `false` by default on every model, regardless of what BambuStudio does.
    pub timelapse: bool,
    /// Whether to run first-layer inspection during the print.
    pub layer_inspect: bool,
    /// Nozzle-offset calibration before the print; `None` sends `Auto` where the model supports it.
    ///
    /// A model with one nozzle always gets `Off`, whatever is set here.
    pub nozzle_offset_cali: Option<CalibrationMode>,
    /// AMS routing, set by [`with_ams`](Self::with_ams), [`with_ams_mapping2`](Self::with_ams_mapping2) or [`with_ams_mapping_result`](Self::with_ams_mapping_result).
    ///
    /// `None` is a job with no mapping, which `start_print` refuses unless
    /// [`external_spool`](Self::external_spool) chose the external spool: that job is sent with
    /// `use_ams: false`.
    pub ams: Option<AmsSource>,
    /// Whether [`external_spool`](Self::external_spool) chose to print with no AMS mapping.
    ///
    /// Distinguishes "no mapping and no choice" (refused by `start_print`) from "external spool
    /// chosen". Meaningful only while [`ams`](Self::ams) is `None`.
    pub(crate) external_spool_chosen: bool,
    /// The filament ids a [`with_ams_mapping_result`](Self::with_ams_mapping_result) mapping left unmatched.
    ///
    /// `start_print` refuses a job while this is non-empty and [`ams`](Self::ams) is still
    /// the mapping in [`unmatched_mapping`](Self::unmatched_mapping). Cleared by
    /// [`with_ams`](Self::with_ams), [`with_ams_mapping2`](Self::with_ams_mapping2) and
    /// [`external_spool`](Self::external_spool), which are the caller's own choice.
    pub(crate) unmatched_filaments: Vec<u32>,
    /// The mapping `unmatched_filaments` belongs to.
    ///
    /// `ams` is a public field, so a caller can replace the mapping after
    /// `with_ams_mapping_result` without clearing `unmatched_filaments`; the unmatched refusal
    /// applies only while `ams` is still `Structured` with exactly this mapping.
    pub(crate) unmatched_mapping: Vec<AmsMapping2Entry>,
    /// The plate's filaments [`require_matching_materials`](Self::require_matching_materials) set, or `None` when the job doesn't ask for the material check.
    ///
    /// While set, `start_print` compares the mapping with these filaments and the cached trays,
    /// and refuses on a blocking finding. Not cleared by the mapping builders: the check follows
    /// whichever mapping the job ends up with.
    pub(crate) required_filaments: Option<PlateFilaments>,
    /// Tool-changer nozzle routing, set via [`PrintJobConfig::with_nozzle_rack`] or [`PrintJobConfig::with_nozzle_mapping`].
    ///
    /// Only consulted on a model whose quirks report [`has_nozzle_rack`].
    ///
    /// [`has_nozzle_rack`]: crate::quirks::ModelQuirks::has_nozzle_rack
    pub nozzle_routing: Option<NozzleRouting>,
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
    /// the printer serves it, over FTPS (a read of the whole file) where it doesn't, and refuses
    /// when the read fails. A caller can instead read a local copy with
    /// [`read_project`](crate::ftps::project::read_project) or override. The tunnel lookup
    /// is not verified on hardware (#637), nor is the FTPS read's timing (#717).
    pub sliced_for: SlicedFor,
    /// Whether [`for_file`](Self::for_file) built the config, which sends only the file's base name as `file`.
    pub(crate) from_listed_file: bool,
}

impl PrintJobConfig {
    /// Builds a job config for a file and plate, with the defaults below.
    ///
    /// Bed leveling and flow calibration are on, first-layer inspection is on, **timelapse
    /// recording is off** (opt in with [`timelapse`](Self::timelapse)), vibration compensation is
    /// off, there is no AMS mapping, and nozzle-offset calibration is `Auto` on a model with more than one nozzle (the printer
    /// runs it only if the offsets weren't calibrated recently) and off on the others.
    ///
    /// For a file already on the printer, the three values a job needs besides its name and
    /// plate default as follows (`reference/03_mqtt_telemetry.md`, "Defaults for a file already
    /// on the printer"):
    ///
    /// - `subtask_name` is `job_filename` without a trailing `.gcode.3mf`, else without a
    ///   trailing `.3mf`, as BambuStudio derives it. Override with
    ///   [`subtask_name`](Self::subtask_name).
    /// - the task id is the start request's own sequence id. Override with
    ///   [`subtask_id`](Self::subtask_id).
    /// - `bed_type` is [`BedType::Auto`]. Override with [`bed_type`](Self::bed_type).
    ///
    /// **A config with no mapping is refused by `start_print`.** A job sliced for AMS slots and
    /// sent with `use_ams: false` prints from the external spool, and BambuStudio keeps Send
    /// disabled until a mapping is valid. Pass the mapping through
    /// [`with_ams_mapping_result`](Self::with_ams_mapping_result) (a
    /// [`derive_ams_mapping`](crate::client::PrinterClient::derive_ams_mapping) result),
    /// [`with_ams_mapping2`](Self::with_ams_mapping2) or [`with_ams`](Self::with_ams), or choose
    /// the external spool explicitly with [`external_spool`](Self::external_spool). Read the
    /// plate's filaments for a derived mapping with
    /// [`ProjectRead::plate_filaments`](crate::ftps::project::ProjectRead::plate_filaments). See
    /// `reference/05_materials_ams.md`, "Choosing a Mapping When the User Is Not Asked".
    ///
    /// The job is for a file at the card root unless the location is changed:
    /// `start_print` refuses a folder path here; see [`JobFileLocation::Card`].
    pub fn new(job_filename: &str, plate_gcode_path: &str) -> Self {
        Self {
            job_filename: String::from(job_filename),
            plate_gcode_path: String::from(plate_gcode_path),
            subtask_name: String::from(default_subtask_name(job_filename)),
            raw_subtask_id: None,
            bed_type: BedType::Auto,
            bed_leveling: CalibrationMode::On,
            run_flow_calibration: CalibrationMode::On,
            run_vibration_compensation: CalibrationMode::Off,
            // Opt-in, deliberately: never on by default on any model, regardless of what
            // BambuStudio does. Don't change this to follow it (owner decision, #806).
            timelapse: false,
            layer_inspect: true,
            nozzle_offset_cali: None,
            ams: None,
            external_spool_chosen: false,
            unmatched_filaments: Vec::new(),
            unmatched_mapping: Vec::new(),
            required_filaments: None,
            nozzle_routing: None,
            pa_profile_shared_by_type: None,
            file_location: JobFileLocation::Card,
            sliced_for: SlicedFor::NotSupplied,
            from_listed_file: false,
        }
    }

    /// Builds a job config for a file the printer listed, deriving where the printer finds it from the listing.
    ///
    /// Takes the defaults of [`new`](Self::new). The file's own address decides the rest:
    ///
    /// - A card file listed over FTPS (a P1 or A1, or any printer without the file tunnel) is
    ///   [`JobFileLocation::CardPath`], with `job_filename` the listed path. It sends
    ///   `url: "file://<card mount><path>"`, so on a P1S `/cache/x.3mf` is
    ///   `file:///sdcard/cache/x.3mf` and `/x.3mf` is `file:///sdcard/x.3mf` (measured, #765).
    ///   On a model whose card mount isn't known it sends `ftp://<path without its leading />`,
    ///   which reaches only the card root, so `start_print` refuses a file in a folder there.
    /// - A file the file tunnel listed, on the card or internal storage, sends
    ///   `url: "file://<listed path>"` ([`JobFileLocation::DevicePath`], unverified on hardware);
    ///   `job_filename` is the listed absolute path.
    ///
    /// `file` is the base name in both cases, as BambuStudio sends it. `start_print`'s model
    /// lookup finds the file by its listed address, not its name, so two files with one name in
    /// different folders can't be mixed up.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for a file whose url the crate can't vouch for: one whose name
    /// isn't a `.3mf`, a card path that isn't
    /// absolute, or a tunnel listing that gave no absolute `path`.
    pub fn for_file(file: &PrinterFile, plate_gcode_path: &str) -> Result<Self, Error> {
        let (job_filename, file_location) = file.job_target()?;
        let mut config = Self::new(&job_filename, plate_gcode_path);
        config.subtask_name = String::from(default_subtask_name(&file.name));
        config.file_location = file_location;
        config.from_listed_file = true;
        Ok(config)
    }

    /// Sets the print queue task's label, replacing the one [`new`](Self::new) derived from the file name.
    #[must_use]
    pub fn subtask_name(mut self, name: &str) -> Self {
        self.subtask_name = String::from(name);
        self
    }

    /// Sets the identifier shared by the job's `subtask_id`, `project_id` and `task_id`, instead of the request's own sequence id.
    ///
    /// It must be fresh per submission: bambuddy mints one per start and reuses it for all three
    /// because the firmware continues a task whose id repeats (bambuddy #1042/#1011). Clamped to
    /// the 32-bit signed range when the request is built.
    #[must_use]
    pub fn subtask_id(mut self, id: u64) -> Self {
        self.raw_subtask_id = Some(id);
        self
    }

    /// Sets the bed plate type the job sends; see [`bed_type`](Self::bed_type) for what the default is and why.
    #[must_use]
    pub fn bed_type(mut self, bed_type: BedType) -> Self {
        self.bed_type = bed_type;
        self
    }

    /// Chooses to print from the external spool, with no AMS mapping (`use_ams: false`).
    ///
    /// The explicit opt-in [`start_print`](crate::client::PrinterClient::start_print) requires
    /// when a job has no mapping. BambuStudio on a printer without an AMS maps each filament to
    /// the external spool explicitly. Replaces any mapping set before it.
    #[must_use]
    pub fn external_spool(mut self) -> Self {
        self.ams = None;
        self.unmatched_filaments.clear();
        self.unmatched_mapping.clear();
        self.external_spool_chosen = true;
        self
    }

    /// Takes the mapping of a [`derive_ams_mapping`](crate::client::PrinterClient::derive_ams_mapping) result and remembers which filaments it left unmatched.
    ///
    /// Sends what [`with_ams_mapping2`](Self::with_ams_mapping2) would send for the same
    /// `mapping2`. [`start_print`](crate::client::PrinterClient::start_print) refuses the job
    /// while any filament is unmatched, with no override: BambuStudio's send refuses a mapping
    /// that doesn't place every filament on a tray the printer reports
    /// (`DevMappingUtil::is_valid_mapping_result`, `DeviceCore/DevMapping.cpp`). A mapping the
    /// user chose by hand goes through [`with_ams_mapping2`](Self::with_ams_mapping2).
    ///
    /// Replaces any other mapping, and any [`external_spool`](Self::external_spool) choice.
    #[must_use]
    pub fn with_ams_mapping_result(mut self, result: AmsMappingResult) -> Self {
        self.unmatched_filaments = result.unmatched().map(|m| m.filament_id).collect();
        self.unmatched_mapping = result.mapping2().to_vec();
        self.ams = Some(AmsSource::Structured(result.mapping2().to_vec()));
        self.external_spool_chosen = false;
        self
    }

    /// Makes [`start_print`](crate::client::PrinterClient::start_print) refuse a mapping that feeds one of `filaments` from a tray that can't print it.
    ///
    /// `filaments` is the plate this job prints, from
    /// [`ProjectRead::plate_filaments`](crate::ftps::project::ProjectRead::plate_filaments), from
    /// [`read_project`](crate::ftps::project::read_project) or
    /// [`PrinterClient::read_project`](crate::client::PrinterClient::read_project); its
    /// [`plate`](PlateFilaments::plate) must be the one `plate_gcode_path` names, or `start_print`
    /// refuses with [`Error::InvalidArgument`]. After its other mapping checks `start_print` runs
    /// [`check_ams_mapping`](crate::client::PrinterClient::check_ams_mapping)'s comparison and
    /// refuses with [`Error::MappingMismatch`] on a blocking finding (an unmapped filament, a tray
    /// the printer doesn't report, an empty tray, a tray of another material), publishing
    /// nothing. The warnings (an external spool of another type, one spool shared by several
    /// kinds of filament, a flat channel that names no single tray) are sent and come back in
    /// [`PrintStarted::findings`](crate::client::PrintStarted::findings).
    ///
    /// Without this, a mismatching mapping is sent.
    #[must_use]
    pub fn require_matching_materials(mut self, filaments: PlateFilaments) -> Self {
        self.required_filaments = Some(filaments);
        self
    }

    /// Supplies the printer type id the file was sliced for, so [`start_print`](crate::client::PrinterClient::start_print) can refuse a file for another model.
    ///
    /// `Some(id)` is the file's `printer_model_id`, from
    /// [`ProjectRead::sliced_for`](crate::ftps::project::ProjectRead::sliced_for) or
    /// [`PrinterFile::sliced_for`](crate::client::PrinterFile::sliced_for). `None` says the file
    /// was read and records no id, which is refused like a mismatch. See [`SlicedFor`].
    #[must_use]
    pub fn sliced_for(mut self, printer_model_id: Option<String>) -> Self {
        self.sliced_for = SlicedFor::Model(printer_model_id);
        self
    }

    /// Sends the job even when the file was sliced for another model, or records none.
    ///
    /// A job that never calls [`sliced_for`](Self::sliced_for) doesn't need this:
    /// [`start_print`](crate::client::PrinterClient::start_print) reads the id from the printer
    /// itself, through the file tunnel where the printer serves it and over FTPS on one without
    /// (P1 and A1 series). Call this only when that read fails and no local copy is at hand for
    /// [`read_project`](crate::ftps::project::read_project), or for a model you know accepts
    /// the file though BambuStudio doesn't list it.
    ///
    /// **Don't add this casually.** A file's start G-code is written for the model it was sliced
    /// for. An A1 file started on a P1S turned the soft endstops off and commanded X -48.2, 66 mm
    /// past anything the P1S's own start G-code commands, and the printer made loud grinding
    /// noises (#657). Use it only when the printer's own model really accepts the file.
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
    /// Values outside the documented flat channel space are folded to `-1` with a `log::warn!`.
    /// The space is `0..=15` standard AMS, `28..=36` AMS 3H, `37..=43` AMS 3P, `128..=135`
    /// AMS-HT, and `-1` unmapped. Firmware rejects out-of-range values (254/255 in particular)
    /// with a visible error (`0700_8012`/`07FF_8012`; `reference/05_materials_ams.md`, "External
    /// Spool Flat-Mapping Restrictions").
    ///
    /// A rack printer's external input `247..=253` is kept here. `start_print` sends it only
    /// to a model that has that input, and sends `-1` elsewhere (#698).
    /// The `with_ams_mapping2`-derived path
    /// already sanitizes via `flat_channel_id_for_entry`; this mirrors it for the raw path
    /// (issue #56).
    ///
    /// This is a convenience, not the enforcement point: `ams` is a public field, so
    /// `start_print` re-runs the same sanitization when it builds the request (issue #120). Bypassing this builder cannot produce an out-of-range flat channel on the
    /// wire.
    ///
    /// A flat mapping has no unit, so `start_print` can't confirm that its channels name reported
    /// trays. To cover every filament and its material, use
    /// [`require_matching_materials`](Self::require_matching_materials), or call
    /// [`check_ams_mapping`](crate::client::PrinterClient::check_ams_mapping) first; both resolve a
    /// flat channel to its tray where it names one.
    ///
    /// At most 32 entries are sent. Unmapped entries past the 32nd are cut, and `start_print`
    /// refuses a mapping that names a tray there.
    ///
    /// Replaces any mapping set by [`with_ams_mapping2`](Self::with_ams_mapping2).
    #[must_use]
    pub fn with_ams(mut self, mapping: Vec<i32>) -> Self {
        self.ams = Some(AmsSource::Flat(sanitize_flat_mapping(
            mapping,
            "with_ams",
            |_| true,
        )));
        self.unmatched_filaments.clear();
        self.unmatched_mapping.clear();
        self.external_spool_chosen = false;
        self
    }

    /// Enables AMS with structured per-nozzle sub-mappings (`ams_mapping2`); the flat array is
    /// derived from them.
    ///
    /// This is the hand-picked path, and it gets only three checks:
    /// [`start_print`](crate::client::PrinterClient::start_print) refuses a mapping with nothing
    /// mapped, one naming a tray the printer doesn't report, or one naming a tray past the 32nd
    /// entry (unmapped entries past it are cut). **An entry left
    /// [`UNMAPPED`](AmsMapping2Entry::UNMAPPED) is sent**: it can't be told from a filament index
    /// the plate doesn't use, so you are responsible for mapping every filament the plate uses,
    /// each to a tray of the file's material. [`require_matching_materials`](Self::require_matching_materials)
    /// makes `start_print` check both, and
    /// [`check_ams_mapping`](crate::client::PrinterClient::check_ams_mapping) reports them without
    /// sending.
    /// For a [`derive_ams_mapping`](crate::client::PrinterClient::derive_ams_mapping) result use
    /// [`with_ams_mapping_result`](Self::with_ams_mapping_result), which is refused while any
    /// filament is unmatched.
    ///
    /// Replaces any mapping set by [`with_ams`](Self::with_ams).
    #[must_use]
    pub fn with_ams_mapping2(mut self, mapping2: Vec<AmsMapping2Entry>) -> Self {
        self.ams = Some(AmsSource::Structured(mapping2));
        self.unmatched_filaments.clear();
        self.unmatched_mapping.clear();
        self.external_spool_chosen = false;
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
    ///
    /// Opt-in: off by default on every model, regardless of what BambuStudio does. Note that
    /// BambuStudio forces it off on a bed-slinger (A1, A1 mini, A2L) unless the printer reports
    /// [`Capabilities::timelapse_memory_support`](crate::client::Capabilities::timelapse_memory_support).
    /// This doesn't check.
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
    ///   [`resolve_rack_nozzle_mapping`]. Ask the printer instead with
    ///   [`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping)
    ///   and pass the reply to [`with_nozzle_mapping`](Self::with_nozzle_mapping).
    ///
    /// Replaces any mapping set by [`with_nozzle_mapping`](Self::with_nozzle_mapping).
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
                     can't route its filaments: ask the printer with \
                     PrinterClient::get_auto_nozzle_mapping and pass the reply to \
                     PrintJobConfig::with_nozzle_mapping, or start the job without a mapping"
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
        self.nozzle_routing = Some(NozzleRouting::Rack(NozzleRack {
            slot_extruders,
            rack_nozzle_id,
        }));
        Ok(self)
    }

    /// Supplies the `nozzle_mapping` the printer's firmware chose, from [`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping).
    ///
    /// `mapping` is the reply's `mapping`, one nozzle position per filament index, and is sent
    /// as it is. Only the first 32 entries are kept, BambuStudio's `MAX_PHYSICAL_FILAMENT_COUNT`
    /// cap in `SelectMachineDialog::on_send_print`. It is sent only to a model with a nozzle rack
    /// ([`has_nozzle_rack`](crate::quirks::ModelQuirks::has_nozzle_rack)), and an empty one sends
    /// none, which leaves the choice to the firmware.
    ///
    /// Single-source (BambuStudio) and unverified on hardware.
    ///
    /// Replaces any routing set by [`with_nozzle_rack`](Self::with_nozzle_rack).
    #[must_use]
    pub fn with_nozzle_mapping(mut self, mut mapping: Vec<i32>) -> Self {
        mapping.truncate(NOZZLE_MAPPING_MAX_ENTRIES);
        self.nozzle_routing = Some(NozzleRouting::Firmware(mapping));
        self
    }

    /// The `extrude_cali_manual_mode` this job sends: `0` when same-type nozzles and filaments share a PA profile, `1` when they don't, `None` when the job doesn't say.
    ///
    /// Shared by `project_file` and the `get_auto_nozzle_mapping` request, which BambuStudio
    /// gives the same value.
    pub(crate) fn extrude_cali_manual_mode(&self) -> Option<i32> {
        self.pa_profile_shared_by_type.map(|shared| {
            if shared {
                PA_PROFILE_SHARED_BY_TYPE
            } else {
                PA_PROFILE_EXACT_MATCH
            }
        })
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
    ///
    /// An H3C refuses a job that uses several hotends when this is `Off` (HMS `0502-4014`,
    /// `reference/03_mqtt_telemetry.md`, "Nozzle Offset Calibration Flag").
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
pub(crate) enum AmsMappingTable {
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
pub(crate) struct ProjectFilePayload {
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
    /// Where the printer finds the file: `ftp://<name>` at the card root, `file://<path>` at a path, or `brtc://emmc/<name>` on internal storage ([`JobFileLocation`]) [REF-MQTT-LIFECYCLE].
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
///
/// Crate-private with its payload, so [`start_print`](crate::client::PrinterClient::start_print)
/// and its checks are the only way a consumer gets one built (#897).
pub(crate) type ProjectFileRequest = super::Print<ProjectFilePayload>;

impl ProjectFileRequest {
    /// Wire command name.
    pub(crate) const COMMAND: &'static str = "project_file";

    /// Constructs a print job request from a `PrintJobConfig`, model, and sequence ID.
    ///
    /// `nozzle_offset_cali` is gated on the model's `supports_nozzle_offset_calibration()`
    /// quirk as a hard ceiling, not a default: it is `Auto` on IDEX and tool-changer
    /// platforms when the caller left it `None`, and forced off on every
    /// single-nozzle model even when the caller explicitly asked for it — the printer has no
    /// second carriage to calibrate.
    ///
    /// `ams_mapping` and `ams_mapping2` are cut to 32 entries when every later one is unmapped: an
    /// H3C or H2D sent a longer array hangs at the start of the print
    /// (`reference/05_materials_ams.md`, "At most 32 entries"). A mapping that names a tray past
    /// the 32nd entry is **not** cut, since that would drop a filament;
    /// [`start_print`](crate::client::PrinterClient::start_print) refuses it before building this.
    ///
    /// **Polymorphic Warning [REF-MQTT-LIFECYCLE]:**
    /// `use_ams` is serialized strictly as a JSON boolean. On dual-nozzle IDEX systems,
    /// serializing this field as an integer (e.g., `1` / `0`) causes the printer's JSON engine
    /// to treat the value as the physical carriage index (Target nozzle 1) instead of material
    /// routing parameters.
    pub(crate) fn from_config(
        config: &PrintJobConfig,
        sequence_id: impl Into<ClampedTaskId>,
        model: PrinterModel,
    ) -> Self {
        let url = match config.file_location {
            JobFileLocation::Card => format!("{CARD_URL_PREFIX}{}", config.job_filename),
            JobFileLocation::InternalStorage => {
                format!("{INTERNAL_STORAGE_URL_PREFIX}{}", config.job_filename)
            }
            JobFileLocation::DevicePath(_) => format!(
                "{DEVICE_PATH_URL_PREFIX}/{}",
                config.job_filename.trim_start_matches('/')
            ),
            JobFileLocation::CardPath => {
                let path = config.job_filename.trim_start_matches('/');
                match model.quirks().card_mount_path() {
                    Some(mount) => format!("{DEVICE_PATH_URL_PREFIX}{mount}/{path}"),
                    None => format!("{CARD_URL_PREFIX}{path}"),
                }
            }
        };
        // A path-addressed job sends the base name as `file`, as BambuStudio does, whether
        // `for_file` built the config or a caller set `DevicePath` on one from `new`.
        let file = if config.from_listed_file
            || matches!(
                config.file_location,
                JobFileLocation::DevicePath(_) | JobFileLocation::CardPath
            ) {
            String::from(
                config
                    .job_filename
                    .rsplit('/')
                    .next()
                    .unwrap_or(&config.job_filename),
            )
        } else {
            config.job_filename.clone()
        };

        let quirks = model.quirks();
        let is_single_nozzle = quirks.physical_nozzle_count() == 1;

        let max_entries = match config
            .ams
            .as_ref()
            .and_then(|ams| ams.mapped_past_limit(quirks))
        {
            Some(filament) => {
                log::warn!(
                    "from_config: filament {filament} is mapped past the {AMS_MAX_PROJECT_FILAMENTS}-entry limit; sending the mapping uncut"
                );
                usize::MAX
            }
            None => AMS_MAX_PROJECT_FILAMENTS,
        };

        // Normalize before anything reads it. `ams` is a public field, so a caller can set
        // `MaterialSource::ExternalSpoolLeft`'s `{254, 0}` — documented IDEX-only — on a
        // single-nozzle printer, where `reference/05_materials_ams.md` ("Virtual Slot Remapping on
        // Single-Nozzle Platforms") says the payload must
        // always carry `255`: transmitting `254` targets physical AMS tray 0 instead of the
        // external spool and yields firmware error `0700_8012` (issue #119).
        let mapping2 = match &config.ams {
            Some(AmsSource::Structured(mapping2)) => {
                let mut mapping2 = mapping2.clone();
                mapping2.truncate(max_entries);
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
            (_, Some(mapping2)) => AmsMappingTable::Active(
                mapping2
                    .iter()
                    .map(|entry| flat_channel_for_model(entry, quirks))
                    .collect(),
            ),
            (Some(AmsSource::Flat(flat)), _) => {
                let mut flat = flat.clone();
                flat.truncate(max_entries);
                AmsMappingTable::Active(sanitize_flat_mapping(flat, "from_config", |id| {
                    quirks.is_external_spool_id(id)
                }))
            }
            _ => AmsMappingTable::Inactive,
        };

        // Hard gate, not a default: `reference/03_mqtt_telemetry.md` restricts
        // `nozzle_offset_cali` to multi-nozzle platforms and upstream bambuddy blocks it the
        // same way. Consulting the quirk only inside `unwrap_or_else` meant an explicit
        // `.nozzle_offset_calibration(true)` serialized `nozzle_offset_cali: 1` to a P1S/A1/X1
        // that has no second carriage to calibrate.
        let nozzle_offset = if quirks.supports_nozzle_offset_calibration() {
            config.nozzle_offset_cali.unwrap_or(CalibrationMode::Auto)
        } else {
            CalibrationMode::Off
        };

        // Resolved through the quirks engine rather than a model match, per the Key Invariants.
        // Both inputs are required and the resolver declines rather than guesses — every path
        // that cannot name the right physical nozzle with confidence lands on `None`, which omits
        // the field and returns firmware to its own pick.
        let nozzle_mapping = match &config.nozzle_routing {
            Some(NozzleRouting::Rack(rack)) => resolve_rack_nozzle_mapping(
                &rack.slot_extruders,
                rack.rack_nozzle_id,
                quirks.nozzle_layout(),
            ),
            // The firmware's own answer, sent as it is, but only to a printer that has a rack: a
            // job for another model never asked for one, and BambuStudio sends none for an empty
            // reply.
            Some(NozzleRouting::Firmware(mapping))
                if quirks.has_nozzle_rack() && !mapping.is_empty() =>
            {
                Some(mapping.clone())
            }
            _ => None,
        };

        // subtask_id/project_id/task_id all share one value — bambuddy mints a
        // single fresh ID per submission and reuses it for all three; see ProjectFilePayload's
        // `project_id` doc comment for why reusing bambino's own subtask_id here is equivalent.
        let sequence_id: ClampedTaskId = sequence_id.into();
        let submission_id = config
            .raw_subtask_id
            .map_or(sequence_id, ClampedTaskId::from)
            .to_string();

        Self {
            print: ProjectFilePayload {
                command: Self::COMMAND,
                sequence_id,
                param: config.plate_gcode_path.clone(),
                subtask_name: config.subtask_name.clone(),
                subtask_id: submission_id.clone(),
                flow_cali: config.run_flow_calibration.as_wire_bool(),
                profile_id: "0",
                project_id: submission_id.clone(),
                task_id: submission_id,
                file,
                url,
                timelapse: config.timelapse,
                bed_type: String::from(config.bed_type.as_wire()),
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
                extrude_cali_manual_mode: config.extrude_cali_manual_mode(),
            },
        }
    }
}

// ============================================================================
// get_auto_nozzle_mapping
// ============================================================================

/// The `version` a version 1 `get_auto_nozzle_mapping` request names; version 0 sends none.
const NOZZLE_MAPPING_VERSION_1: u32 = 1;
/// The value of an `ams_mapping` entry no filament maps to, which the printer asks to be filled in.
const AMS_MAPPING_UNSET: i32 = 0xFFFF;
/// `extrude_cali_manual_mode` when same-type nozzles and filaments share a PA profile, BambuStudio's default.
const PA_PROFILE_SHARED_BY_TYPE: i32 = 0;
/// `extrude_cali_manual_mode` when a PA profile applies only to its exact filament and nozzle.
const PA_PROFILE_EXACT_MATCH: i32 = 1;
/// The `ams_mapping` entry of a filament that matched no tray: BambuStudio's `tray_id` for it.
const AMS_MAPPING_UNMATCHED: i32 = -1;
/// Shift that packs the unit id above the slot in an `ams_mapping` entry.
const AMS_MAPPING_UNIT_SHIFT: u32 = 8;
/// The `filament_seq` entry of a filament that never appears in the change sequence.
const FILAMENT_SEQ_UNSET: i32 = -1;
/// A `<nozzle>`'s `extruder_id` for the left extruder, as the file writes it (1-based).
const NOZZLE_EXTRUDER_LEFT: u32 = 1;
/// A `<nozzle>`'s `extruder_id` for the right extruder, as the file writes it (1-based).
const NOZZLE_EXTRUDER_RIGHT: u32 = 2;
/// A `fila_info` entry's `direction` for a nozzle on the left extruder.
const DIRECTION_LEFT: u8 = 1;
/// A `fila_info` entry's `direction` for a nozzle on the right extruder.
const DIRECTION_RIGHT: u8 = 2;
/// The bits of `nozzle.exist` are indexed by an entry's raw `id`, so only this many exist.
const NOZZLE_EXIST_BITS: u8 = 32;
/// Shift of the `stat` field that reports a hotend as abnormal or unknown.
const NOZZLE_STAT_FAULT_SHIFT: u32 = 1;
/// Mask of that field, two bits. `DevNozzle::IsNormal` wants it zero (`DevNozzleSystem.cpp`).
const NOZZLE_STAT_FAULT_MASK: u32 = 0x3;
/// An entry's `id` carries its position in the low nibble, as `NozzleInfo::is_rack_stored` reads it.
const NOZZLE_ID_POSITION_MASK: u8 = 0xF;
/// The `pos` of the main extruder's hotend, which `nozzle.tar_id` stands in for during a swap.
const NOZZLE_POS_MAIN_EXTRUDER: i32 = 0;

/// One `group_info` entry of a version 1 request: a logical nozzle group the slice used.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NozzleGroupInfo {
    /// The group id, a `<nozzle>`'s `id`.
    pub id: u32,
    /// The extruder, the file's 1-based `extruder_id`.
    pub ext: u32,
    /// The nozzle diameter in mm.
    pub dia: f64,
    /// The flow: `"Standard"`, `"High Flow"`, `"TPU Flow"` (BambuStudio's spelling) or `"E3D High Flow"`.
    pub vol: &'static str,
}

/// One `fila_info` entry of a version 0 request: a filament and one nozzle group it prints with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FilamentNozzleInfo {
    /// The project filament id, 1-based.
    pub id: u32,
    /// `1` for a nozzle on the left extruder, `2` otherwise.
    pub direction: u8,
    /// The nozzle's group id.
    pub group: u32,
    /// The nozzle diameter with two decimals, such as `"0.40"`.
    pub nozzle_d: String,
    /// The nozzle's flow, `"Standard"`, `"High Flow"`, `"TPU High Flow"`, `"TPU285"` or `"E3D High Flow"`; empty for a mixed one.
    pub nozzle_v: String,
    /// The `tray_info_idx` of the tray the filament matched, else the filament's own.
    pub cate: String,
    /// The matched tray's `tray_color`; empty when the filament matched none.
    pub color: String,
}

/// One `nozzle_info` entry of a version 0 request: a hotend the printer reports as normal.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HotendInfo {
    /// The hotend's position: its carriage index, or `0x10` above its rack dock.
    pub pos: i32,
    /// The diameter with two decimals.
    pub nozzle_d: String,
    /// The flow, as in [`FilamentNozzleInfo::nozzle_v`]; empty when the hotend reports none.
    pub nozzle_v: String,
    /// The wear value.
    pub wear: f32,
    /// The `fila_id` of the filament in the hotend.
    pub cate: String,
    /// The `color_m` of the filament in the hotend.
    pub color: String,
}

/// Payload of the `get_auto_nozzle_mapping` request, in either of its two versions.
///
/// Version 1 sends `version` and `group_info`; version 0 sends the rest and no `version`. Build
/// it with [`AutoNozzleMappingRequest::v1`] or [`AutoNozzleMappingRequest::v0`]. Single-source
/// (BambuStudio's `DevNozzleMappingCtrl`, `DeviceCore/DevMappingNozzle.cpp`) and unverified on
/// hardware.
#[derive(Debug, Clone, Serialize)]
pub struct AutoNozzleMappingPayload {
    /// Wire command name, always `"get_auto_nozzle_mapping"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// `1` for a version 1 request, absent for version 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// Version 1: one entry per distinct nozzle group of the slice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_info: Option<Vec<NozzleGroupInfo>>,
    /// Version 0: the job's flow calibration, `0` off, `1` on, `2` auto.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calibration: Option<i32>,
    /// Version 0: the job's `extrude_cali_manual_mode`, or BambuStudio's default `0` (profiles shared by type) when the job sets none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extrude_cali_manual_mode: Option<i32>,
    /// Version 0: the position in the change sequence each filament first appears at, indexed by
    /// 1-based filament id, `-1` for one that doesn't; `[-1]` for no sequence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament_seq: Option<Vec<i32>>,
    /// Version 0: 33 entries indexed by 1-based filament id, `(ams_id << 8) | slot_id` for a matched filament, `-1` for an unmatched one and `65535` for an index no filament uses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ams_mapping: Option<Vec<i32>>,
    /// Version 0: one entry per filament and nozzle group it prints with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fila_info: Option<Vec<FilamentNozzleInfo>>,
    /// Version 0: the printer's hotends that report normal, carriage first, then rack.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_info: Option<Vec<HotendInfo>>,
}

/// Asks the printer's firmware which nozzle each filament should use [REF-MQTT-LIFECYCLE].
///
/// Single-source (BambuStudio) and unverified on hardware: no reply was ever captured. In
/// `ACK_CORRELATED_COMMANDS` on BambuStudio's reply matching alone. The reply is the answer:
/// decode it with [`AutoNozzleMappingReply::from_reply`], not the event's outcome.
/// [`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping)
/// matches it by `sequence_id`.
pub type AutoNozzleMappingRequest = super::Print<AutoNozzleMappingPayload>;

/// What a version 0 `get_auto_nozzle_mapping` request is built from.
///
/// Every field is data the caller already holds, so [`AutoNozzleMappingRequest::v0`] does no I/O.
#[derive(Debug, Clone, Copy)]
pub struct AutoNozzleMappingV0Input<'a> {
    /// The job the mapping is for, which supplies the flow calibration and PA switch.
    pub job: &'a PrintJobConfig,
    /// The plate's filaments and `<nozzle>` elements.
    pub plate: &'a PlateFilaments,
    /// The plate's filament change order, 1-based, from
    /// [`ProjectRead::filament_sequence`](crate::ftps::project::ProjectRead::filament_sequence).
    pub filament_sequence: &'a [u32],
    /// The AMS mapping [`derive_ams_mapping`](crate::client::PrinterClient::derive_ams_mapping) found.
    pub ams: &'a AmsMappingResult,
    /// The cached AMS telemetry, which supplies the matched trays' preset and colour.
    pub ams_report: Option<&'a AmsStatusReport>,
    /// The cached external spools (`vir_slot`).
    pub external_spools: &'a [VirtualTray],
    /// The cached `device.nozzle` telemetry, which supplies `nozzle_info`.
    pub nozzles: Option<&'a NozzleCollection>,
}

impl AutoNozzleMappingRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "get_auto_nozzle_mapping";

    /// Builds a version 1 request from the plate's `<nozzle>` elements, `None` when it has none.
    ///
    /// BambuStudio's `CtrlGetAutoNozzleMappingV1`: one `group_info` entry per distinct group id,
    /// in order. An entry with an empty diameter is skipped, and so is one whose volume type
    /// BambuStudio can't name here (`TPU285`, `Hybrid`). The first nozzle of a group decides
    /// whether the group is skipped.
    #[must_use]
    pub fn v1(plate: &PlateFilaments, sequence_id: impl Into<ClampedTaskId>) -> Option<Self> {
        if plate.nozzles.is_empty() {
            return None;
        }
        let mut seen: Vec<u32> = Vec::new();
        let mut group_info = Vec::new();
        for nozzle in &plate.nozzles {
            if seen.contains(&nozzle.group_id) {
                continue;
            }
            seen.push(nozzle.group_id);
            if nozzle.diameter.is_empty() {
                log::debug!("get_auto_nozzle_mapping: empty nozzle diameter, skipped");
                continue;
            }
            let Some(vol) = group_volume(nozzle) else {
                log::debug!(
                    "get_auto_nozzle_mapping: volume type {:?} has no version 1 spelling, skipped",
                    nozzle.volume_type
                );
                continue;
            };
            group_info.push(NozzleGroupInfo {
                id: nozzle.group_id,
                ext: nozzle.extruder_id,
                dia: nozzle.diameter.trim().parse().unwrap_or_default(),
                vol,
            });
        }
        Some(Self {
            print: AutoNozzleMappingPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                version: Some(NOZZLE_MAPPING_VERSION_1),
                group_info: Some(group_info),
                calibration: None,
                extrude_cali_manual_mode: None,
                filament_seq: None,
                ams_mapping: None,
                fila_info: None,
                nozzle_info: None,
            },
        })
    }

    /// Builds a version 0 request, `None` where BambuStudio sends nothing.
    ///
    /// BambuStudio's `CtrlGetAutoNozzleMappingV0`. Nothing is sent when no `<nozzle>` is on the
    /// right extruder (`extruder_id` 2), or when the AMS mapping is empty. A filament id outside
    /// `1..=32` is left out of `ams_mapping` and `fila_info`, and out of `filament_seq`.
    #[must_use]
    pub fn v0(
        input: &AutoNozzleMappingV0Input<'_>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Option<Self> {
        let uses_right_extruder = input
            .plate
            .nozzles
            .iter()
            .any(|n| n.extruder_id == NOZZLE_EXTRUDER_RIGHT);
        if !uses_right_extruder || input.ams.matches.is_empty() {
            return None;
        }
        Some(Self {
            print: AutoNozzleMappingPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                version: None,
                group_info: None,
                calibration: Some(input.job.run_flow_calibration.as_wire_i32()),
                // BambuStudio always sends it, from a switch that defaults to on (`0`), so an
                // unset job sends that default rather than leaving it out as `project_file` does.
                extrude_cali_manual_mode: Some(
                    input
                        .job
                        .extrude_cali_manual_mode()
                        .unwrap_or(PA_PROFILE_SHARED_BY_TYPE),
                ),
                filament_seq: Some(filament_seq(input.filament_sequence)),
                ams_mapping: Some(ams_mapping_entries(input.ams)),
                fila_info: Some(filament_nozzle_infos(input)),
                nozzle_info: Some(input.nozzles.map(hotend_infos).unwrap_or_default()),
            },
        })
    }
}

/// The `vol` of a version 1 `group_info` entry, `None` for a volume type that gets no entry.
fn group_volume(nozzle: &SlicedNozzle) -> Option<&'static str> {
    match slice_flow(nozzle) {
        Some(NozzleFlow::Standard) => Some("Standard"),
        Some(NozzleFlow::HighFlow) => Some("High Flow"),
        // BambuStudio's own spelling, not the `TPU High Flow` of everything else.
        Some(NozzleFlow::TpuHighFlow) => Some("TPU Flow"),
        Some(NozzleFlow::E3dHighFlow) => Some("E3D High Flow"),
        // `Hybrid` and `TPU285` are asserted against in BambuStudio and skipped.
        Some(NozzleFlow::Tpu285) | None => None,
    }
}

/// The flow of a `<nozzle>`'s `volume_type`: unknown text reads as standard, as BambuStudio's importer does, and `Hybrid` has none.
fn slice_flow(nozzle: &SlicedNozzle) -> Option<NozzleFlow> {
    let text = nozzle.volume_type.trim();
    if text == NozzleFlow::HYBRID_VOLUME_TYPE {
        return None;
    }
    Some(NozzleFlow::from_volume_type(text).unwrap_or(NozzleFlow::Standard))
}

/// `filament_seq`: the change-order index each 1-based filament id first appears at, `-1` for the gaps.
fn filament_seq(sequence: &[u32]) -> Vec<i32> {
    let mut first_at: [Option<i32>; NOZZLE_MAPPING_MAX_ENTRIES + 1] =
        [None; NOZZLE_MAPPING_MAX_ENTRIES + 1];
    let mut highest = 0usize;
    for (index, &id) in sequence.iter().enumerate() {
        // The file's ids are 1-based, which is already BambuStudio's `fila_id + 1`.
        let slot = usize::try_from(id).unwrap_or(usize::MAX);
        if !(1..=NOZZLE_MAPPING_MAX_ENTRIES).contains(&slot) {
            log::debug!("get_auto_nozzle_mapping: filament id {id} is out of filament_seq range");
            continue;
        }
        if first_at[slot].is_none() {
            first_at[slot] = i32::try_from(index).ok();
            highest = highest.max(slot);
        }
    }
    first_at[..=highest]
        .iter()
        .map(|at| at.unwrap_or(FILAMENT_SEQ_UNSET))
        .collect()
}

/// The 0-based index of 1-based filament `id` in the protocol's arrays, `None` when it is out of range.
fn physical_filament(id: u32) -> Option<usize> {
    let index = usize::try_from(id.checked_sub(1)?).ok()?;
    (index < NOZZLE_MAPPING_MAX_ENTRIES).then_some(index)
}

/// The tray a mapped feed location is, from the cached telemetry.
fn mapped_tray<'a>(
    entry: &AmsMapping2Entry,
    ams_report: Option<&'a AmsStatusReport>,
    external_spools: &'a [VirtualTray],
) -> Option<&'a AmsTray> {
    if entry.ams_id >= AMS_EXTERNAL_INPUT_ID_MIN {
        return external_spools
            .iter()
            .find(|tray| tray.id.trim().parse::<u8>() == Ok(entry.ams_id));
    }
    ams_report?.tray(normalize_ams_unit_id(entry.ams_id), entry.slot_id)
}

/// The `ams_mapping` array: `(ams_id << 8) | slot_id` per matched filament, `-1` per unmatched one.
fn ams_mapping_entries(ams: &AmsMappingResult) -> Vec<i32> {
    let mut entries = Vec::with_capacity(NOZZLE_MAPPING_MAX_ENTRIES + 1);
    entries.resize(NOZZLE_MAPPING_MAX_ENTRIES + 1, AMS_MAPPING_UNSET);
    for found in &ams.matches {
        let Some(index) = physical_filament(found.filament_id) else {
            log::debug!(
                "get_auto_nozzle_mapping: filament id {} is out of ams_mapping range",
                found.filament_id
            );
            continue;
        };
        entries[index + 1] = match found.source.map(|s| s.to_mapping2_entry()) {
            Some(entry) if entry != AmsMapping2Entry::UNMAPPED => {
                (i32::from(entry.ams_id) << AMS_MAPPING_UNIT_SHIFT) | i32::from(entry.slot_id)
            }
            _ => AMS_MAPPING_UNMATCHED,
        };
    }
    entries
}

/// A diameter with two decimals; the text itself when it isn't a number, as BambuStudio's `s_get_diameter_str` returns it.
fn diameter_text(raw: &str) -> String {
    match raw.trim().parse::<f32>() {
        Ok(diameter) => format!("{diameter:.2}"),
        Err(_) => String::from(raw),
    }
}

/// A flow's `nozzle_v` string, BambuStudio's `ToNozzleFlowString`: empty when there is none.
fn flow_text(flow: Option<NozzleFlow>) -> String {
    flow.map(NozzleFlow::volume_type)
        .map(String::from)
        .unwrap_or_default()
}

/// The `fila_info` array: one entry per mapped filament and nozzle group it prints with.
fn filament_nozzle_infos(input: &AutoNozzleMappingV0Input<'_>) -> Vec<FilamentNozzleInfo> {
    let mut infos = Vec::new();
    for found in &input.ams.matches {
        if physical_filament(found.filament_id).is_none() {
            continue;
        }
        let Some(filament) = input
            .plate
            .filaments
            .iter()
            .find(|f| f.id == found.filament_id)
        else {
            continue;
        };
        let tray = found
            .source
            .map(|source: MaterialSource| source.to_mapping2_entry())
            .filter(|entry| *entry != AmsMapping2Entry::UNMAPPED)
            .and_then(|entry| mapped_tray(&entry, input.ams_report, input.external_spools));
        let cate = tray
            .and_then(|t| t.tray_info_idx.clone())
            .unwrap_or_else(|| filament.tray_info_idx.clone());
        let color = tray.and_then(|t| t.tray_color.clone()).unwrap_or_default();
        for &group in &filament.nozzle_groups {
            for nozzle in input.plate.nozzles.iter().filter(|n| n.group_id == group) {
                infos.push(FilamentNozzleInfo {
                    id: found.filament_id,
                    direction: if nozzle.extruder_id == NOZZLE_EXTRUDER_LEFT {
                        DIRECTION_LEFT
                    } else {
                        DIRECTION_RIGHT
                    },
                    group: nozzle.group_id,
                    nozzle_d: diameter_text(&nozzle.diameter),
                    nozzle_v: flow_text(slice_flow(nozzle)),
                    cate: cate.clone(),
                    color: color.clone(),
                });
            }
        }
    }
    infos
}

/// Whether `info` is a hotend BambuStudio's `DevNozzle::IsNormal` accepts: it exists and reports no fault.
fn hotend_is_normal(collection: &NozzleCollection, info: &NozzleInfo) -> bool {
    // `IsExist`: the entry's raw `id` is a set bit of `exist`, and every entry exists when
    // `exist` is absent.
    let exists = collection
        .exist_bits()
        .is_none_or(|bits| info.id < NOZZLE_EXIST_BITS && (bits >> info.id) & 1 == 1);
    let fault = (info.stat.unwrap_or_default() >> NOZZLE_STAT_FAULT_SHIFT) & NOZZLE_STAT_FAULT_MASK;
    exists && fault == 0
}

/// The `nozzle_info` array: the carriage's hotends, then the rack's, each only if it reports normal.
fn hotend_infos(collection: &NozzleCollection) -> Vec<HotendInfo> {
    // Keyed by position, the last entry for a position winning, as BambuStudio's tables are.
    let mut carriage: BTreeMap<u8, &NozzleInfo> = BTreeMap::new();
    let mut rack: BTreeMap<u8, &NozzleInfo> = BTreeMap::new();
    for info in collection.info.as_deref().unwrap_or_default() {
        let table = if info.is_rack_stored() {
            &mut rack
        } else {
            &mut carriage
        };
        table.insert(info.id & NOZZLE_ID_POSITION_MASK, info);
    }
    let tar_id = collection.tar_id.and_then(|id| i32::try_from(id).ok());
    let positioned =
        carriage
            .into_iter()
            .map(|(position, info)| (i32::from(position), info))
            .chain(rack.into_iter().map(|(position, info)| {
                (i32::from(position) + i32::from(RACK_NOZZLE_ID_BASE), info)
            }));
    positioned
        .filter(|(_, info)| hotend_is_normal(collection, info))
        .map(|(position, info)| HotendInfo {
            // The firmware names the main extruder's hotend by `tar_id` while it swaps.
            pos: match tar_id {
                Some(tar) if position == NOZZLE_POS_MAIN_EXTRUDER => tar,
                _ => position,
            },
            nozzle_d: format!("{:.2}", info.effective_diameter()),
            nozzle_v: flow_text(info.flow()),
            wear: info.wear.unwrap_or_default(),
            cate: info.fila_id.clone().unwrap_or_default(),
            color: info.color_m.clone().unwrap_or_default(),
        })
        .collect()
}

/// A `get_auto_nozzle_mapping` reply, the whole `print` message.
#[derive(Debug, Clone, Deserialize)]
pub struct AutoNozzleMappingResponse {
    /// The reply's `print` object.
    pub print: AutoNozzleMappingReply,
}

/// The `print` object of a `get_auto_nozzle_mapping` reply.
///
/// BambuStudio's `ParseAutoNozzleMapping` also reads `detail`, which is left out here.
#[derive(Debug, Clone, Deserialize)]
pub struct AutoNozzleMappingReply {
    /// Wire command name, `"get_auto_nozzle_mapping"`.
    pub command: String,
    /// The request's `sequence_id`, which pairs the reply with it.
    #[serde(deserialize_with = "deserialize_permissive_string")]
    pub sequence_id: String,
    /// The verdict; `"fail"` and `"failed"` are refusals, which BambuStudio also treats as blocking.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub result: Option<String>,
    /// The printer's free-text reason for a refusal.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub reason: Option<String>,
    /// The printer's per-command error code.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub errno: Option<i32>,
    /// The reply's `type`.
    #[serde(
        default,
        rename = "type",
        deserialize_with = "deserialize_permissive_opt_string"
    )]
    pub kind: Option<String>,
    /// The version the reply answers.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub version: Option<i32>,
    /// The nozzle position of each filament index; absent on a refusal.
    #[serde(default)]
    pub mapping: Option<Vec<i32>>,
}

impl AutoNozzleMappingReply {
    /// Reads a `get_auto_nozzle_mapping` reply out of a report-topic payload.
    ///
    /// Works on the payload of a `TelemetryEvent::Command` message and of a
    /// `TelemetryEvent::Unknown` one alike.
    ///
    /// - `None`: the payload is not a reply to this command (another or no `command`, or not JSON).
    /// - `Some(Err(Error::Serialization(_)))`: it names this command but doesn't parse.
    /// - `Some(Ok(_))`: parsed.
    ///
    /// The `sequence_id` is not checked; matching a reply to a request is the command handle's job.
    /// Turn the reply into the mapping with [`into_mapping`](Self::into_mapping).
    #[must_use]
    pub fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>> {
        let value: serde_json::Value = serde_json::from_slice(payload).ok()?;
        if value.get("print")?.get("command")?.as_str()? != AutoNozzleMappingRequest::COMMAND {
            return None;
        }
        Some(
            serde_json::from_value::<AutoNozzleMappingResponse>(value)
                .map(|resp| resp.print)
                .map_err(|e| {
                    Error::Serialization(
                        format!("{} reply: {e}", AutoNozzleMappingRequest::COMMAND).into(),
                    )
                }),
        )
    }

    /// Decides what the printer's answer means for the job: the nozzle position of each filament index, or no mapping.
    ///
    /// `Ok(None)` for a reply with no `mapping` or an empty one, logged at `warn`: the job then
    /// goes without one.
    ///
    /// # Errors
    ///
    /// [`Error::ProtocolViolation`] when the printer answers `result` `"fail"` or `"failed"`,
    /// carrying its `reason` and `errno`.
    pub fn into_mapping(self) -> Result<Option<Vec<i32>>, Error> {
        let command = AutoNozzleMappingRequest::COMMAND;
        if self.is_failure() {
            return Err(Error::ProtocolViolation(
                format!(
                    "{command} refused: result {:?}, reason {:?}, errno {:?}",
                    self.result, self.reason, self.errno
                )
                .into(),
            ));
        }
        match self.mapping {
            Some(mapping) if !mapping.is_empty() => Ok(Some(mapping)),
            _ => {
                log::warn!(
                    "{command}: reply (result {:?}) carries no mapping, so the job goes without one",
                    self.result
                );
                Ok(None)
            }
        }
    }

    /// Whether `result` is one of the refusals BambuStudio blocks Send on, `"fail"` or `"failed"`.
    #[must_use]
    pub fn is_failure(&self) -> bool {
        self.result
            .as_deref()
            .is_some_and(|r| r.eq_ignore_ascii_case("fail") || r.eq_ignore_ascii_case("failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_flat_mapping_keeps_ams_3h_and_3p_channels() {
        for (label, kept, mixed, expected) in [
            // The AMS 3H's flat channels are its global tray ids 28..=36.
            (
                "AMS 3H",
                (28..=36).collect::<Vec<i32>>(),
                vec![27, 44, 28, 254],
                vec![-1, -1, 28, -1],
            ),
            // The AMS 3P's flat channels are its global tray ids 37..=43.
            (
                "AMS 3P",
                (37..=43).collect::<Vec<i32>>(),
                vec![36, 44, 37],
                vec![36, -1, 37],
            ),
        ] {
            assert_eq!(
                sanitize_flat_mapping(kept.clone(), "test", |_| true),
                kept,
                "{label}"
            );
            assert_eq!(
                sanitize_flat_mapping(mixed, "test", |_| true),
                expected,
                "{label}"
            );
        }
    }

    #[test]
    fn url_follows_the_file_location() {
        let config = PrintJobConfig::new("job.gcode.3mf", "Metadata/plate_1.gcode");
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

    #[test]
    fn a_card_path_is_a_file_url_under_the_models_card_mount() {
        let mut config = PrintJobConfig::new("x.3mf", "Metadata/plate_2.gcode");
        config.file_location = JobFileLocation::CardPath;
        config.job_filename = String::from("/cache/x.3mf");
        // #765: a P1S starts `file:///sdcard/cache/x.3mf`; `ftp://cache/x.3mf` reaches the root.
        let p1s = ProjectFileRequest::from_config(&config, 1u64, PrinterModel::P1S);
        assert_eq!(p1s.print.url, "file:///sdcard/cache/x.3mf");
        assert_eq!(p1s.print.file, "x.3mf");
        for model in [
            PrinterModel::P1P,
            PrinterModel::A1,
            PrinterModel::A1Mini,
            PrinterModel::A2L,
            // #782: ha-bambulab's url for the X1 series, unmeasured.
            PrinterModel::X1,
            PrinterModel::X1C,
            PrinterModel::X1E,
        ] {
            let request = ProjectFileRequest::from_config(&config, 1u64, model);
            assert_eq!(request.print.url, "file:///sdcard/cache/x.3mf", "{model:?}");
        }
        config.job_filename = String::from("/x.3mf");
        let root = ProjectFileRequest::from_config(&config, 1u64, PrinterModel::P1S);
        assert_eq!(root.print.url, "file:///sdcard/x.3mf");
        // #782, #891: the H2D, H2C and X2D mount their USB drive at `/media/usb0`.
        config.job_filename = String::from("/cache/x.3mf");
        for model in [PrinterModel::H2D, PrinterModel::H2C, PrinterModel::X2D] {
            let request = ProjectFileRequest::from_config(&config, 1u64, model);
            assert_eq!(
                request.print.url, "file:///media/usb0/cache/x.3mf",
                "{model:?}"
            );
        }
        config.job_filename = String::from("/x.3mf");
        // No known mount: `ftp://` names the root file, which is all it can reach.
        let unknown = ProjectFileRequest::from_config(&config, 1u64, PrinterModel::P2S);
        assert_eq!(unknown.print.url, "ftp://x.3mf");
    }

    #[test]
    fn new_derives_the_subtask_name_from_the_file_name() {
        let name = |file: &str| PrintJobConfig::new(file, "p").subtask_name;
        assert_eq!(name("a.gcode.3mf"), "a");
        assert_eq!(name("a.3mf"), "a");
        assert_eq!(name("a.gcode"), "a.gcode");
        assert_eq!(name("plain"), "plain");
        assert_eq!(name("a.3mf.gcode.3mf"), "a.3mf");
        let config = PrintJobConfig::new("a.3mf", "p").subtask_name("My print");
        assert_eq!(config.subtask_name, "My print");
    }

    #[test]
    fn new_without_a_subtask_id_uses_the_request_sequence_id() {
        let config = PrintJobConfig::new("a.3mf", "p");
        assert_eq!(config.raw_subtask_id, None);
        let request = ProjectFileRequest::from_config(&config, 4242u64, PrinterModel::P2S);
        assert_eq!(request.print.subtask_id, "4242");
        assert_eq!(request.print.project_id, "4242");
        assert_eq!(request.print.task_id, "4242");
        assert_eq!(request.print.subtask_name, "a");

        let set = config.subtask_id(77);
        let request = ProjectFileRequest::from_config(&set, 4242u64, PrinterModel::P2S);
        assert_eq!(request.print.subtask_id, "77");
        assert_eq!(request.print.project_id, "77");
        assert_eq!(request.print.task_id, "77");
    }

    #[test]
    fn an_explicit_subtask_id_is_clamped_when_the_request_is_built() {
        let config = PrintJobConfig::new("a.3mf", "p").subtask_id(u64::MAX);
        assert_eq!(config.raw_subtask_id, Some(u64::MAX));
        let request = ProjectFileRequest::from_config(&config, 1u64, PrinterModel::P2S);
        assert_eq!(
            request.print.subtask_id,
            ClampedTaskId::from(u64::MAX).to_string()
        );
    }

    #[test]
    fn bed_type_defaults_to_auto_and_the_setter_overrides_it() {
        let config = PrintJobConfig::new("a.3mf", "p");
        assert_eq!(config.bed_type, BedType::Auto);
        let request = ProjectFileRequest::from_config(&config, 1u64, PrinterModel::P2S);
        assert_eq!(request.print.bed_type, "auto");
        let config = config.bed_type(BedType::TexturedPeiPlate);
        let request = ProjectFileRequest::from_config(&config, 1u64, PrinterModel::P2S);
        assert_eq!(request.print.bed_type, "textured_plate");
    }

    #[test]
    fn bed_type_wire_strings() {
        assert_eq!(BedType::default(), BedType::Auto);
        for (bed, wire) in [
            (BedType::Auto, "auto"),
            (BedType::CoolPlate, "cool_plate"),
            (BedType::EngineeringPlate, "eng_plate"),
            (BedType::HighTempPlate, "hot_plate"),
            (BedType::TexturedPeiPlate, "textured_plate"),
            (BedType::SupertackPlate, "supertack_plate"),
            (BedType::Effect3dPlate, "3d_effect_plate"),
        ] {
            assert_eq!(bed.as_wire(), wire);
        }
    }

    #[test]
    fn bed_type_parses_the_slicer_spelling() {
        for (name, bed) in [
            ("Cool Plate", BedType::CoolPlate),
            ("Engineering Plate", BedType::EngineeringPlate),
            ("High Temp Plate", BedType::HighTempPlate),
            ("Textured PEI Plate", BedType::TexturedPeiPlate),
            ("Supertack Plate", BedType::SupertackPlate),
            ("3D Effect Plate", BedType::Effect3dPlate),
        ] {
            assert_eq!(BedType::from_slicer_name(name), Some(bed));
        }
        assert_eq!(BedType::from_slicer_name("Default Plate"), None);
        assert_eq!(BedType::from_slicer_name("cool_plate"), None);
        assert_eq!(BedType::from_slicer_name(""), None);
    }

    #[test]
    fn the_mapping_choices_replace_each_other() {
        let unmatched =
            AmsMappingResult::from_parts(vec![AmsMapping2Entry::UNMAPPED], vec![found(1, None)]);
        let config = PrintJobConfig::new("a.3mf", "p").with_ams_mapping_result(unmatched);
        assert_eq!(config.unmatched_filaments, [1]);
        assert!(!config.external_spool_chosen);
        let config = config.with_ams_mapping2(vec![AmsMapping2Entry {
            ams_id: 0,
            slot_id: 0,
        }]);
        assert!(config.unmatched_filaments.is_empty());
        let config = config.external_spool();
        assert!(config.ams.is_none() && config.external_spool_chosen);
        let config = config.with_ams(vec![0]);
        assert!(!config.external_spool_chosen);
    }

    #[test]
    fn an_unmapped_tail_past_32_entries_is_cut_and_a_mapped_one_is_not() {
        let wire_lengths = |ams: AmsSource| {
            let mut config = PrintJobConfig::new("a.3mf", "p");
            config.ams = Some(ams);
            let json = serde_json::to_value(ProjectFileRequest::from_config(
                &config,
                9u64,
                PrinterModel::H2D,
            ))
            .unwrap();
            let len = |key: &str| json["print"][key].as_array().map(Vec::len);
            (len("ams_mapping"), len("ams_mapping2"))
        };
        let structured = |len: usize, mapped_at: usize| {
            let mut entries = vec![AmsMapping2Entry::UNMAPPED; len];
            entries[mapped_at] = AmsMapping2Entry {
                ams_id: 0,
                slot_id: 1,
            };
            AmsSource::Structured(entries)
        };
        let flat = |len: usize, mapped_at: usize| {
            let mut channels = vec![-1; len];
            channels[mapped_at] = 1;
            AmsSource::Flat(channels)
        };

        for (len, mapped_at, sent) in [(32, 31, 32), (35, 31, 32), (33, 32, 33)] {
            assert_eq!(
                wire_lengths(structured(len, mapped_at)),
                (Some(sent), Some(sent)),
                "structured, {len} entries, index {mapped_at} mapped"
            );
            assert_eq!(
                wire_lengths(flat(len, mapped_at)),
                (Some(sent), None),
                "flat, {len} entries, index {mapped_at} mapped"
            );
        }

        // 255 goes out as `-1`, so a tail of it is unmapped too.
        let mut channels = vec![1; 32];
        channels.push(255);
        assert_eq!(wire_lengths(AmsSource::Flat(channels)), (Some(32), None));
    }

    #[test]
    fn a_complete_result_sends_what_with_ams_mapping2_sends() {
        let entries = vec![
            AmsMapping2Entry {
                ams_id: 0,
                slot_id: 1,
            },
            AmsMapping2Entry::UNMAPPED,
        ];
        let source = MaterialSource::StandardAms {
            ams_id: 0,
            slot_id: 1,
        };
        let result = AmsMappingResult::from_parts(entries.clone(), vec![found(1, Some(source))]);
        let via_result = PrintJobConfig::new("a.3mf", "p").with_ams_mapping_result(result);
        let via_mapping2 = PrintJobConfig::new("a.3mf", "p").with_ams_mapping2(entries);
        let wire = |config: &PrintJobConfig| {
            serde_json::to_value(ProjectFileRequest::from_config(
                config,
                9u64,
                PrinterModel::P2S,
            ))
            .unwrap()
        };
        assert_eq!(wire(&via_result), wire(&via_mapping2));
    }

    // ------------------------------------------------------------------
    // get_auto_nozzle_mapping
    // ------------------------------------------------------------------

    use crate::ams::FilamentMatch;
    use crate::ftps::project::parse_slice_info;

    fn wire(request: &AutoNozzleMappingRequest) -> serde_json::Value {
        serde_json::from_slice(&serde_json::to_vec(request).unwrap()).unwrap()
    }

    fn parsed(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }

    fn plate(xml: &str) -> PlateFilaments {
        parse_slice_info(xml, 1).expect("plate 1")
    }

    fn job() -> PrintJobConfig {
        PrintJobConfig::new("j.3mf", "Metadata/plate_1.gcode")
            .subtask_name("job")
            .subtask_id(1)
    }

    const V1_XML: &str = r##"<config><plate>
        <metadata key="index" value="1"/>
        <metadata key="enable_filament_dynamic_map" value="true"/>
        <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
        <nozzle id="1" extruder_id="2" nozzle_diameter="0.6" volume_type="TPU High Flow"/>
        <nozzle id="1" extruder_id="2" nozzle_diameter="0.6" volume_type="TPU High Flow"/>
        <nozzle id="2" extruder_id="2" nozzle_diameter="0.4" volume_type="TPU285"/>
        <nozzle id="3" extruder_id="2" nozzle_diameter="" volume_type="Standard"/>
        <nozzle id="4" extruder_id="1" nozzle_diameter="0.8" volume_type="Hybrid"/>
        <nozzle id="5" extruder_id="2" nozzle_diameter="0.4" volume_type="E3D High Flow"/>
        <nozzle id="6" extruder_id="1" nozzle_diameter="0.4" volume_type="High Flow"/>
    </plate></config>"##;

    #[test]
    fn v1_request_dedupes_groups_and_skips_what_studio_skips() {
        let request = AutoNozzleMappingRequest::v1(&plate(V1_XML), 7u64).expect("has nozzles");
        // No V0 fields, and `version` present. TPU285 (group 2), the empty diameter (group 3) and
        // Hybrid (group 4) are skipped; group 1's duplicate is dropped; "TPU Flow" is Studio's
        // own spelling.
        assert_eq!(
            wire(&request),
            parsed(
                r#"{"print":{"command":"get_auto_nozzle_mapping","sequence_id":"7","version":1,
                "group_info":[
                  {"id":0,"ext":1,"dia":0.4,"vol":"Standard"},
                  {"id":1,"ext":2,"dia":0.6,"vol":"TPU Flow"},
                  {"id":5,"ext":2,"dia":0.4,"vol":"E3D High Flow"},
                  {"id":6,"ext":1,"dia":0.4,"vol":"High Flow"}]}}"#
            )
        );
    }

    #[test]
    fn v1_request_sends_nothing_without_nozzles() {
        let none = plate(r#"<config><plate><metadata key="index" value="1"/></plate></config>"#);
        assert!(AutoNozzleMappingRequest::v1(&none, 1u64).is_none());
    }

    const V0_XML: &str = r##"<config><plate>
        <metadata key="index" value="1"/>
        <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
        <nozzle id="1" extruder_id="2" nozzle_diameter="0.6" volume_type="TPU High Flow"/>
        <nozzle id="6" extruder_id="1" nozzle_diameter="0.4" volume_type="High Flow"/>
        <filament id="1" tray_info_idx="GFA00" type="PLA" color="#FFFFFF" group_id="0,1"/>
        <filament id="3" tray_info_idx="GFB00" type="PETG" color="#FF0000" group_id="6"/>
        <filament id="5" tray_info_idx="GFC00" type="PLA" color="#00FF00"/>
    </plate></config>"##;

    fn found(filament_id: u32, source: Option<MaterialSource>) -> FilamentMatch {
        FilamentMatch {
            filament_id,
            source,
            distance: source.map(|_| 0.0),
        }
    }

    fn ams_result() -> AmsMappingResult {
        AmsMappingResult::from_parts(
            Vec::new(),
            vec![
                found(
                    1,
                    Some(MaterialSource::StandardAms {
                        ams_id: 0,
                        slot_id: 1,
                    }),
                ),
                found(3, None),
                // A filament with no slice nozzle contributes no `fila_info` entry.
                found(
                    5,
                    Some(MaterialSource::StandardAms {
                        ams_id: 1,
                        slot_id: 2,
                    }),
                ),
                // Outside BambuStudio's 32-filament range: left out of every array.
                found(
                    40,
                    Some(MaterialSource::StandardAms {
                        ams_id: 0,
                        slot_id: 0,
                    }),
                ),
            ],
        )
    }

    fn ams_report() -> AmsStatusReport {
        serde_json::from_str(
            r#"{"ams":[{"id":"0","tray":[
                {"id":"1","tray_info_idx":"GFA01","tray_color":"FF0000FF"}]}]}"#,
        )
        .expect("ams report")
    }

    fn collection(text: &str) -> NozzleCollection {
        serde_json::from_str(text).expect("nozzle collection")
    }

    /// A carriage hotend 0 (standard), a faulted carriage hotend 1, a rack hotend 16
    /// (high flow) and a rack position 17 the `exist` mask doesn't list.
    const NOZZLES: &str = r#"{"exist":65539,"info":[
        {"id":0,"type":"HS01-0.4","wear":0.0,"fila_id":"GFA00","color_m":"FFFFFFFF","stat":0},
        {"id":1,"type":"HS01-0.4","wear":0.0,"stat":2},
        {"id":16,"type":"HH01-0.6","wear":1.5,"fila_id":"GFB00","color_m":"FF0000FF","stat":0},
        {"id":17,"type":"HS01-0.4","wear":0.0,"stat":0}]}"#;

    fn v0_input<'a>(
        job: &'a PrintJobConfig,
        plate: &'a PlateFilaments,
        sequence: &'a [u32],
        ams: &'a AmsMappingResult,
        report: &'a AmsStatusReport,
        nozzles: &'a NozzleCollection,
    ) -> AutoNozzleMappingV0Input<'a> {
        AutoNozzleMappingV0Input {
            job,
            plate,
            filament_sequence: sequence,
            ams,
            ams_report: Some(report),
            external_spools: &[],
            nozzles: Some(nozzles),
        }
    }

    #[test]
    fn v0_request_matches_the_studio_shape() {
        let job = job().pa_profile_sharing(true);
        let plate = plate(V0_XML);
        let ams = ams_result();
        let report = ams_report();
        let nozzles = collection(NOZZLES);
        let input = v0_input(&job, &plate, &[3, 1, 3], &ams, &report, &nozzles);
        let request = AutoNozzleMappingRequest::v0(&input, 9u64).expect("sent");

        // 33 entries: 65535 unless a filament maps there. Filament 1 is tray (0, 1), filament 3
        // matched nothing (-1), filament 5 is (1, 2), and 40 is out of range.
        let mut ams_mapping = vec![65535; 33];
        ams_mapping[1] = 1;
        ams_mapping[3] = -1;
        ams_mapping[5] = (1 << 8) | 2;
        let ams_mapping = serde_json::to_string(&ams_mapping).unwrap();

        assert_eq!(
            wire(&request),
            parsed(&format!(
                r#"{{"print":{{"command":"get_auto_nozzle_mapping","sequence_id":"9",
                "calibration":1,"extrude_cali_manual_mode":0,
                "filament_seq":[-1,1,-1,0],
                "ams_mapping":{ams_mapping},
                "fila_info":[
                  {{"id":1,"direction":1,"group":0,"nozzle_d":"0.40","nozzle_v":"Standard","cate":"GFA01","color":"FF0000FF"}},
                  {{"id":1,"direction":2,"group":1,"nozzle_d":"0.60","nozzle_v":"TPU High Flow","cate":"GFA01","color":"FF0000FF"}},
                  {{"id":3,"direction":1,"group":6,"nozzle_d":"0.40","nozzle_v":"High Flow","cate":"GFB00","color":""}}],
                "nozzle_info":[
                  {{"pos":0,"nozzle_d":"0.40","nozzle_v":"Standard","wear":0.0,"cate":"GFA00","color":"FFFFFFFF"}},
                  {{"pos":16,"nozzle_d":"0.60","nozzle_v":"High Flow","wear":1.5,"cate":"GFB00","color":"FF0000FF"}}]}}}}"#
            ))
        );
    }

    #[test]
    fn v0_request_carries_the_jobs_calibration_and_defaults_an_unset_pa_switch() {
        let plate = plate(V0_XML);
        let ams = ams_result();
        let report = ams_report();
        let nozzles = collection(NOZZLES);
        let job = job().flow_calibration(CalibrationMode::Auto);
        let input = v0_input(&job, &plate, &[], &ams, &report, &nozzles);
        let json = wire(&AutoNozzleMappingRequest::v0(&input, 1u64).unwrap());
        assert_eq!(json["print"]["calibration"], 2);
        // BambuStudio always sends the switch, defaulting to on (`0`).
        assert_eq!(json["print"]["extrude_cali_manual_mode"], 0);
        assert!(json["print"].get("version").is_none());
        assert!(json["print"].get("group_info").is_none());
        // No sequence at all is `[-1]`.
        assert_eq!(json["print"]["filament_seq"], parsed("[-1]"));

        let job = self::job().pa_profile_sharing(false);
        let input = v0_input(&job, &plate, &[], &ams, &report, &nozzles);
        let json = wire(&AutoNozzleMappingRequest::v0(&input, 1u64).unwrap());
        assert_eq!(json["print"]["extrude_cali_manual_mode"], 1);
    }

    #[test]
    fn v0_nozzle_info_substitutes_tar_id_for_the_main_extruder() {
        let plate = plate(V0_XML);
        let ams = ams_result();
        let report = ams_report();
        let job = job();
        let swapping = collection(&NOZZLES.replacen("{\"exist\"", "{\"tar_id\":18,\"exist\"", 1));
        let input = v0_input(&job, &plate, &[], &ams, &report, &swapping);
        let json = wire(&AutoNozzleMappingRequest::v0(&input, 1u64).unwrap());
        let pos: Vec<i64> = json["print"]["nozzle_info"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["pos"].as_i64().unwrap())
            .collect();
        // The carriage's position 0 is named by `tar_id`; the rack's 16 is not 0 and stays.
        assert_eq!(pos, vec![18, 16]);
    }

    #[test]
    fn v0_request_sends_nothing_where_studio_sends_nothing() {
        let ams = ams_result();
        let report = ams_report();
        let nozzles = collection(NOZZLES);
        let job = job();

        // No `<nozzle>` on the right extruder (`extruder_id` 2).
        let left_only = plate(
            r#"<config><plate><metadata key="index" value="1"/>
            <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
            </plate></config>"#,
        );
        let input = v0_input(&job, &left_only, &[], &ams, &report, &nozzles);
        assert!(AutoNozzleMappingRequest::v0(&input, 1u64).is_none());

        // An empty AMS mapping.
        let plate = plate(V0_XML);
        let empty = AmsMappingResult::from_parts(Vec::new(), Vec::new());
        let input = v0_input(&job, &plate, &[], &empty, &report, &nozzles);
        assert!(AutoNozzleMappingRequest::v0(&input, 1u64).is_none());
    }

    #[test]
    fn filament_seq_marks_gaps_and_skips_out_of_range_ids() {
        assert_eq!(filament_seq(&[]), vec![-1]);
        assert_eq!(filament_seq(&[2, 2, 1]), vec![-1, 2, 0]);
        // 0 and 33 are not filaments; 32 is the last.
        let seq = filament_seq(&[0, 33, 32]);
        assert_eq!(seq.len(), 33);
        assert_eq!(seq[32], 2);
        assert!(seq[..32].iter().all(|&at| at == -1));
    }

    #[test]
    fn reply_parses_a_success_a_failure_and_loose_fields() {
        let ok: AutoNozzleMappingResponse = serde_json::from_str(
            r#"{"print":{"command":"get_auto_nozzle_mapping","sequence_id":"7","result":"success",
            "errno":0,"type":"auto","version":1,"detail":{"x":1},"mapping":[16,0,-1]}}"#,
        )
        .unwrap();
        assert!(!ok.print.is_failure());
        assert_eq!(ok.print.mapping.as_deref(), Some(&[16, 0, -1][..]));
        assert_eq!(ok.print.kind.as_deref(), Some("auto"));
        assert_eq!(ok.print.version, Some(1));

        let failed: AutoNozzleMappingResponse = serde_json::from_str(
            r#"{"print":{"command":"get_auto_nozzle_mapping","sequence_id":7,"result":"failed",
            "reason":"no nozzle","errno":"5"}}"#,
        )
        .unwrap();
        assert!(failed.print.is_failure());
        assert_eq!(failed.print.sequence_id, "7");
        assert_eq!(failed.print.errno, Some(5));
        assert!(failed.print.mapping.is_none());
    }
}
