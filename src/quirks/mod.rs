//! # Model-Specific Quirks
//!
//! Bambu Lab printers vary in hardware capabilities — door sensors, chamber heaters,
//! fan step resolution, FTPS TLS requirements, camera protocols, and more. Rather than
//! scattering `match model { ... }` blocks everywhere, [`ModelQuirks`] captures all
//! model-specific behavior in one place. Call [`PrinterModel::quirks()`] to get any model's row.
//!
//! The per-model rows live in the [`models`] submodule, as data: one `const` per model. This
//! module also provides shared helpers like [`fan_step_to_percentage()`] and
//! [`FanSpeedDebouncer`] for dealing with the low-resolution PWM fan telemetry common across most
//! models.

pub mod context;
mod gcode;
pub mod models;

pub use context::{QuirkContext, firmware_at_least};

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;

use crate::ams::ids::{AMS_EXTERNAL_SPOOL_DEPUTY_ID, AMS_EXTERNAL_SPOOL_MAIN_ID};
use crate::camera::CameraProtocol;
use crate::error::Error;
use crate::models::PrinterModel;
use crate::types::control::{CalibrationOption, LedNode, XcamModule};
use crate::types::telemetry::bits;

/// Reads the printer's own remote-dry answer out of a [`QuirkContext`]'s `fun2` string.
///
/// `None` means the printer never reported `fun2`, or reported one carrying no hex digits —
/// "it didn't say", which leaves the model's [`DryRule`] to decide. A `Some` is the printer's
/// answer and every rule must honor it; this helper exists so none of them can read the bit
/// differently.
///
/// **`None` is the normal case on P1 and A1**, which send no `fun2` at all
/// (`reference/03_mqtt_telemetry.md`), so the model rules are what actually govern on those
/// families — not a rarely-taken fallback.
pub(crate) fn reported_remote_dry(ctx: &QuirkContext) -> Option<bool> {
    ctx.fun2.and_then(|hex| {
        crate::types::telemetry::hex_bit(hex, crate::types::telemetry::FUN2_REMOTE_DRY_BIT)
    })
}

/// Where a `print_option` setting's support is reported, read in BambuStudio's override order.
///
/// BambuStudio's `ParseDetectionV1_0` reads the `home_flag` bit first and lets a non-empty `fun`
/// (or `fun2`) overwrite it, so `fun`/`fun2` win wherever both are present.
struct SupportBits {
    fun: Option<u32>,
    fun2: Option<u32>,
    home_flag: Option<u32>,
}

impl SupportBits {
    fn resolve(self, ctx: &QuirkContext, model: Support) -> Support {
        let hex = |field: Option<&str>, bit: Option<u32>| bits::hex_bit(field?, bit?);
        hex(ctx.fun, self.fun)
            .or_else(|| hex(ctx.fun2, self.fun2))
            .or_else(|| Some(bits::home_flag_bit(ctx.home_flag?, self.home_flag?)))
            .map_or(model, Support::Reported)
    }
}

/// How a capability answer was reached — the printer's own report, an inference, or a default.
///
/// A plain `bool` collapses "this X1C reported the bit clear" and "no telemetry has arrived, so
/// yes was assumed" into the same value, though they warrant opposite handling: the first is
/// settled, the second means "ask again once connected". [`is_supported`](Self::is_supported)
/// collapses back to that `bool` for callers that don't need the distinction.
///
/// Only capabilities that resolve a reported value against model rules against a default carry
/// this type. Static model facts (build volume, camera protocol, …) have no provenance question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// The printer said so itself, e.g. through a `fun2` capability bit.
    Reported(bool),
    /// Derived from what is known about this printer without it saying so: its firmware version
    /// against a documented threshold, or a documented rule for its model.
    Inferred(bool),
    /// Nothing about this printer settles it, so this is the capability's default.
    Assumed(bool),
}

impl Support {
    /// The answer with its provenance discarded.
    #[must_use]
    pub fn is_supported(self) -> bool {
        match self {
            Self::Reported(v) | Self::Inferred(v) | Self::Assumed(v) => v,
        }
    }
}

/// Compares the context's firmware against `min_firmware`, or returns `unknown` when no version
/// has been read.
pub(crate) fn firmware_gate(ctx: &QuirkContext, min_firmware: &str, unknown: Support) -> Support {
    ctx.firmware.map_or(unknown, |have| {
        Support::Inferred(firmware_at_least(have, min_firmware))
    })
}

/// A model's rule for AMS drying, when the printer doesn't report it itself.
///
/// One rule answers both [`ModelQuirks::ams_remote_drying_support`] and
/// [`ModelQuirks::ams_drying_while_printing_support`]: every model's vendor sources state the
/// two together (same release, same "not supported yet" list), so a per-capability rule would
/// only be a second place to get one model wrong.
///
/// Both resolvers honor a reported `fun2` bit 5 first — see
/// [`ModelQuirks::ams_remote_drying_support`] for which direction counts for which capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DryRule {
    /// No vendor source states either way (X1E, an unrecognized model): idle remote drying is
    /// assumed allowed — the printer answers `result: "fail"` if it can't, matching bambuddy's
    /// "all other models ... are allowed" — and drying while printing is assumed denied.
    Unstated,
    /// The vendor names the model unsupported: the drying guide's "not supported yet" lists,
    /// or a release history that puts drying on the printer's screen only.
    Never,
    /// The model's earliest published release already has both capabilities.
    Always,
    /// Both capabilities shipped in release `min`.
    ///
    /// **An unread firmware version does not deny idle remote drying.** `None` means "nobody has
    /// asked this printer yet", never "the printer refused to say": a non-answering printer makes
    /// [`get_version`](crate::client::PrinterClient::get_version) return `Err(Error::Timeout)`.
    /// Denying on `None` would make an H2S's drying support depend on whether the caller happened
    /// to call `get_version()` first — invisible, order-dependent, and wrong in the direction
    /// that hides a capability the printer has. bambuddy's equivalent gate reads
    /// `bool(firmware and firmware >= ...)` and so denies on `None`, but that guard is required
    /// by Python — `None >= "01.09.00.00"` raises `TypeError` — on a background scheduler where
    /// skipping a printer is free and retried. Neither reason transfers to a library whose caller
    /// asked once, so the thresholds are ported and the `None` handling is not.
    ///
    /// **Drying while printing resolves `None` the other way, to deny**, and deliberately: the
    /// vendor's list for it is a closed allowlist, and an unsupported printer refuses mid-print
    /// with `dry_sf_reason` `0` anyway, so assuming no hides nothing a caller could have used.
    /// bambuddy's `supports_drying_while_printing` agrees. Don't align the two.
    ///
    /// `in_first_release` marks a `min` that is the model's earliest published release: then
    /// every unit has it, and an unread version is inferred supported for both capabilities.
    Firmware {
        min: &'static str,
        in_first_release: bool,
    },
}

impl DryRule {
    fn remote(self, ctx: &QuirkContext) -> Support {
        let rule = match self {
            Self::Unstated => Support::Assumed(true),
            Self::Never => Support::Inferred(false),
            Self::Always => Support::Inferred(true),
            Self::Firmware {
                min,
                in_first_release,
            } => firmware_gate(ctx, min, first_release_or(in_first_release, true)),
        };
        reported_remote_dry(ctx).map_or(rule, Support::Reported)
    }

    fn while_printing(self, ctx: &QuirkContext) -> Support {
        // No `fun2` bit reports this capability. A reported *clear* remote-dry bit still refuses
        // it, because drying while printing is strictly narrower than idle remote drying; a *set*
        // bit says nothing about the concurrent case and is not evidence for it.
        if reported_remote_dry(ctx) == Some(false) {
            return Support::Reported(false);
        }
        match self {
            Self::Unstated => Support::Assumed(false),
            Self::Never => Support::Inferred(false),
            Self::Always => Support::Inferred(true),
            Self::Firmware {
                min,
                in_first_release,
            } => firmware_gate(ctx, min, first_release_or(in_first_release, false)),
        }
    }
}

/// `Inferred(true)` when the gating release is the model's first, else `Assumed(default)`.
fn first_release_or(in_first_release: bool, default: bool) -> Support {
    if in_first_release {
        Support::Inferred(true)
    } else {
        Support::Assumed(default)
    }
}

/// Where a model reports its front door state, if it has a door sensor at all [REF-NET-DOOR].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorSensor {
    /// No electronic door sensor, so no door state is ever reported.
    None,
    /// `home_flag` bit 23 (X1 series) — see
    /// [`PrinterTelemetry::is_door_open_from_home_flag`](crate::types::PrinterTelemetry::is_door_open_from_home_flag).
    HomeFlag,
    /// `stat` (H2, P2S and X2D series) — see
    /// [`PrinterTelemetry::is_door_open_from_stat`](crate::types::PrinterTelemetry::is_door_open_from_stat).
    Stat,
}

/// How a model's hotends are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NozzleLayout {
    /// One hotend.
    Single,
    /// Two hotends on independent carriages (IDEX).
    Dual,
    /// Hotends mounted from a swappable tool-changer rack, with or without a fixed hotend
    /// (H2C: 6 rack docks + 1 fixed hotend; H3C: 9 rack docks, P3C: 7 rack docks, no fixed hotend on either).
    ///
    /// A rack model addresses nozzles by *physical ID* rather than by extruder index, and the two
    /// namespaces overlap in a way that makes an untranslated value silently wrong rather than
    /// obviously wrong — see [`crate::mqtt::resolve_rack_nozzle_mapping`].
    Rack {
        /// Rack docks, each holding one swappable hotend. Their physical ids start at
        /// [`RACK_NOZZLE_ID_BASE`].
        docks: u8,
        /// Whether the machine also has a hotend that never goes in the rack (H2C: yes).
        fixed_hotend: bool,
    },
}

impl NozzleLayout {
    /// Returns the number of physical hotends, rack docks and the fixed hotend included.
    #[must_use]
    pub fn nozzle_count(self) -> u8 {
        match self {
            Self::Single => 1,
            Self::Dual => 2,
            Self::Rack {
                docks,
                fixed_hotend,
            } => docks + fixed_hotend as u8,
        }
    }

    /// Returns the number of extruders: `2` on an IDEX and on a rack with a fixed hotend (H2C), otherwise `1`.
    ///
    /// A rack with no fixed hotend (H3C, P3C) swaps all its hotends onto one extruder, so this is
    /// `1` there although [`nozzle_count`](Self::nozzle_count) is `9` or `7`.
    #[must_use]
    pub fn extruder_count(self) -> u8 {
        match self {
            Self::Single => 1,
            Self::Dual => 2,
            Self::Rack { fixed_hotend, .. } => 1 + fixed_hotend as u8,
        }
    }

    /// Returns the physical nozzle ids of a rack's docks, or `None` for a layout without a rack.
    ///
    /// `RACK_NOZZLE_ID_BASE ..= RACK_NOZZLE_ID_BASE + docks - 1`: `16..=21` for 6 docks, `16..=24` for 9.
    #[must_use]
    pub fn rack_nozzle_ids(self) -> Option<core::ops::RangeInclusive<u8>> {
        match self {
            Self::Rack { docks, .. } => {
                Some(RACK_NOZZLE_ID_BASE..=(RACK_NOZZLE_ID_BASE + docks - 1))
            }
            _ => None,
        }
    }

    /// Returns the ids the layout's external spool inputs report in `vt_tray` / `vir_slot`.
    ///
    /// A rack with no fixed hotend (H3C, P3C) has one input per dock, ids `256 - docks ..= 255`
    /// (`247..=255` on the H3C, `249..=255` on the P3C). Every other layout answers `254..=255`, the
    /// single-nozzle main and IDEX deputy holders; the H2C's per-hotend inputs are unrecorded, so
    /// it is not widened.
    #[must_use]
    pub fn external_spool_ids(self) -> core::ops::RangeInclusive<u8> {
        match self {
            Self::Rack {
                docks,
                fixed_hotend: false,
            } if docks > 0 => (u8::MAX - docks + 1)..=u8::MAX,
            _ => AMS_EXTERNAL_SPOOL_DEPUTY_ID..=AMS_EXTERNAL_SPOOL_MAIN_ID,
        }
    }
}

/// Physical nozzle id of a tool changer's first rack dock; dock `n` (from 0) is `RACK_NOZZLE_ID_BASE + n` [REF-THER-DECODE].
pub const RACK_NOZZLE_ID_BASE: u8 = 16;

/// A motion axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum Axis {
    /// X.
    X,
    /// Y.
    Y,
    /// Z.
    Z,
}

impl Axis {
    /// Every axis, in X, Y, Z order.
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    /// The G-code letter for this axis.
    #[must_use]
    pub const fn letter(self) -> char {
        match self {
            Axis::X => 'X',
            Axis::Y => 'Y',
            Axis::Z => 'Z',
        }
    }
}

impl core::fmt::Display for Axis {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use core::fmt::Write as _;
        f.write_char(self.letter())
    }
}

impl core::str::FromStr for Axis {
    type Err = Error;

    /// Parses `x`/`y`/`z`, case-insensitively.
    fn from_str(s: &str) -> Result<Self, Error> {
        match s {
            "x" | "X" => Ok(Axis::X),
            "y" | "Y" => Ok(Axis::Y),
            "z" | "Z" => Ok(Axis::Z),
            _ => Err(Error::InvalidArgument(
                format!("unknown axis '{s}' (expected X, Y, or Z)").into(),
            )),
        }
    }
}

/// A model's maximum safe travel per axis, in millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuildVolume {
    /// X-axis travel ceiling.
    pub x: f32,
    /// Y-axis travel ceiling.
    pub y: f32,
    /// Z-axis travel ceiling.
    pub z: f32,
}

impl BuildVolume {
    /// A cube with every axis at `side`.
    pub(crate) const fn cube(side: f32) -> Self {
        Self {
            x: side,
            y: side,
            z: side,
        }
    }
}

/// BambuStudio's device-panel jog speed for X and Y (mm/min): the `Ctrl_Axis("X"/"Y", ...)` calls
/// in `StatusPanel.cpp`, sent as `G1 <axis><v> F<speed>` by `DevAxis::Ctrl_Axis`
/// (`DeviceCore/DevAxisCtrl.cpp`). The same on every model.
pub(crate) const JOG_FEEDRATE_XY: u32 = 3000;
/// BambuStudio's device-panel jog speed for Z (mm/min): the `Ctrl_Axis("Z", ...)` calls in
/// `StatusPanel.cpp`. The same on every model.
pub(crate) const JOG_FEEDRATE_Z: u32 = 900;

/// 500 mm/s in mm/min: the normal-mode `machine_max_speed_x`/`_y` of A1, A1 mini, A2L, P1P, P1S, X1, X1 Carbon and X1E.
pub(crate) const FEEDRATE_500_MM_S: u32 = 500 * 60;
/// 1000 mm/s in mm/min: the normal-mode `machine_max_speed_x`/`_y` of H2D, H2D Pro, H2C, H2S, P2S and X2D.
pub(crate) const FEEDRATE_1000_MM_S: u32 = 1000 * 60;
/// 1400 mm/s in mm/min: the normal-mode `machine_max_speed_x`/`_y` of H3C and P3C.
///
/// From the 0.4 mm nozzle profiles. The H3C's 0.2 mm nozzle profile alone lists 1000.
pub(crate) const FEEDRATE_1400_MM_S: u32 = 1400 * 60;
/// 20 mm/s in mm/min: the normal-mode `machine_max_speed_z` of P1P, P1S, X1, X1 Carbon, X1E, P2S and X2D.
pub(crate) const FEEDRATE_20_MM_S: u32 = 20 * 60;
/// 30 mm/s in mm/min: the normal-mode `machine_max_speed_z` of A1, A1 mini, A2L, H2D, H2D Pro, H2C and H2S, and the normal-mode `machine_max_speed_e` of every model but H2D, H2D Pro and H2C.
pub(crate) const FEEDRATE_30_MM_S: u32 = 30 * 60;
/// 35 mm/s in mm/min: the normal-mode `machine_max_speed_z` of H3C and P3C.
///
/// From the 0.4 mm nozzle profiles. The H3C's 0.2 mm nozzle profile alone lists 30.
pub(crate) const FEEDRATE_35_MM_S: u32 = 35 * 60;
/// 50 mm/s in mm/min: the normal-mode `machine_max_speed_e` of H2D, H2D Pro and H2C.
pub(crate) const FEEDRATE_50_MM_S: u32 = 50 * 60;

/// Default length (mm) of a manual extrusion or retraction: BambuStudio's extrude buttons.
///
/// `StatusPanel::on_axis_ctrl_e_down_10` and `run_extrude`
/// (`DeviceWeb/ViewModels/DevicePage/ControlPanel/ViewModelActions.cpp`) send
/// `Ctrl_Axis("E", 1.0, 10.0, 900)`, and the "up" button (`on_axis_ctrl_e_up_10`) sends -10.
/// `PrinterClient::extrude` uses it as +10 and `PrinterClient::retract` as -10.
pub(crate) const DEFAULT_EXTRUDE_LENGTH_MM: f32 = 10.0;
/// Default feedrate (mm/min) of a manual extrusion: the `900` in BambuStudio's
/// `Ctrl_Axis("E", 1.0, +-10.0, 900)` (`StatusPanel::on_axis_ctrl_e_down_10`).
pub(crate) const DEFAULT_EXTRUDE_FEEDRATE: u32 = 900;
/// Coldest nozzle (°C) BambuStudio lets a manual extrusion run on: `TEMP_THRESHOLD_ALLOW_E_CTRL`
/// (`#define` in `StatusPanel.cpp`), refused with "Please heat the nozzle to above 170 degree
/// before loading or unloading filament." The comparison is `>=`.
pub(crate) const MIN_EXTRUDE_NOZZLE_TEMP: u16 = 170;

/// A model's heated-bed ceiling, flat or dependent on mains voltage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BedMax {
    Flat(u16),
    /// Different ceilings per mains region (X1, X1C). With the region unknown, the lower one.
    Voltage {
        v220: u16,
        v110: u16,
    },
}

/// The physical-safety facts every model row must state; `ModelQuirks::new` takes no defaults
/// for these.
pub(crate) struct SafetyLimits {
    pub volume: BuildVolume,
    pub nozzle_temp_max: u16,
    pub bed_temp_max: BedMax,
    /// `None` when the model has no active chamber heater.
    pub chamber_heater_temp_max: Option<u16>,
    /// Whether the build plate moves along Z (CoreXY) rather than Y (bed-slinger).
    pub bed_on_z: bool,
    /// Fastest X and Y move the model's motion system accepts, in mm/min.
    pub max_feedrate_xy: u32,
    /// Fastest Z move the model's motion system accepts, in mm/min.
    pub max_feedrate_z: u32,
    /// Fastest extruder (E) move the model accepts, in mm/min.
    pub max_feedrate_e: u32,
}

/// The printer type ids BambuStudio lists as mutually compatible across the X1 and P1 lines, which each of those five models accepts in `printer_model_id`.
///
/// `compatible_machine` under `00.00.00.00` in BambuStudio's `resources/printers/BL-P001.json`
/// (X1 Carbon), `BL-P002.json` (X1), `C11.json` (P1P), `C12.json` (P1S) and `C13.json` (X1E):
/// each lists the other four, so each model accepts all five ids.
pub(crate) const X1_P1_SLICED_FOR: &[&str] = &["BL-P001", "BL-P002", "C11", "C12", "C13"];

/// Where the P1, A1 and X1 lines mount the card in their own file system, for a start command's `file://` url.
///
/// Measured on a P1S (firmware `01.10.00.00`, #765): `file:///sdcard/cache/<name>` and
/// `file:///sdcard/<name>` start those files, while `ftp://cache/<name>` reaches only the card
/// root. BambuStudio sets `"ftp_folder": "sdcard/"` for exactly the P1P (`C11`), P1S (`C12`),
/// A1 mini (`N1`), A1 (`N2S`) and A2L (`N9`) in `resources/printers/<id>.json`, which is why
/// those rows carry it; only the P1S has been run. The X1, X1C and X1E rows carry it on weaker
/// evidence (owner decision, #782): BambuStudio sets no `ftp_folder` for them, but ha-bambulab
/// sends `file:///sdcard/<path>` to the X1, X1C and X1E along with the P1 and A1 lines
/// (`LEGACY_SDCARD_PRINTERS`, `pybambu/const.py`, used by `build_print_project_file_command`),
/// and the X1C and X1E take a MicroSD card like the P1 and A1 lines. Nobody has measured it
/// on an X1.
pub(crate) const SDCARD_MOUNT: Option<&str> = Some("/sdcard");

/// Where the H2D, H2C and X2D mount their USB drive in their own file system, for a start command's `file://` url and the file tunnel's paths.
///
/// The printer's path to a file is this + its FTPS path. H2D, measured by bambuddy
/// (`backend/app/services/print_storage.py`, the comment on `_LOCAL_FILE_SCHEME`, firmware
/// `01.03.00.00`, 2026-08-17): the printer reported `file:///media/usb0/foobar.gcode.3mf` while
/// that file was listable and downloadable over FTPS. X2D, from open-bamboo-networking's
/// captures: BambuStudio's plugin sends `file:///media/usb0/cache/<name>.gcode.3mf` for a print
/// from storage (`research/08.08-print-abi.md`, `bambu_network_start_sdcard_print`), a screen
/// start reports `url: file:///media/usb0/cache/<file>` (`research/12.01.01-fields-job.md`),
/// and `LIST_INFO` lists `/media/usb0/cache/…` and `/media/usb0/timelapse/…`
/// (`research/09.06-commands.md` §9.6.1). H2C, from users' printers: one file listed over FTPS as
/// `/latch.gcode.3mf` was listed and downloaded over the file tunnel as
/// `/media/usb0/latch.gcode.3mf` (ha-bambulab PR 2152), a file in `/cache` was downloaded as
/// `/media/usb0/cache/<name>` (ha-bambulab PR 2153), and `SUB_FILE` reads a member of
/// `/media/usb0/<name>` (open-bamboo-networking issue 135). bambuddy's own client saw an H2C
/// (`01.02.00.00`) look for a bare `FILE_DOWNLOAD` name in `/media/usb0/timelapse/` (bambuddy
/// issue 2910). No source shows a print started on an H2C with a `file:///media/usb0/` url; that
/// it works is inferred from the mount. BambuStudio's `resources/printers/<id>.json` sets no
/// `ftp_folder` for any of the three. The other USB-drive models (H2D Pro, H2S, H3C, P2S, P3C) probably
/// share it, but no source shows it, so their rows leave the mount unknown.
pub(crate) const MEDIA_USB0_MOUNT: Option<&str> = Some("/media/usb0");

/// A name the slicers give this model in a project's `printer_model`, with the printer type id it stands for.
///
/// BambuStudio's and OrcaSlicer's `resources/profiles/BBL/machine/<name>.json` pair a machine
/// model's `name` with its `model_id`, and `Preset::get_printer_type` (`src/libslic3r/Preset.cpp`)
/// turns a preset's `printer_model` into `slice_info.config`'s `printer_model_id` by that pairing.
/// `Metadata/project_settings.config`, which the slicers write before the G-code, carries the name
/// but not the id (`reference/02_ftps.md`, "What else the front holds").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SlicerModel {
    /// The `printer_model` value, such as `"Bambu Lab P1S"`.
    pub(crate) name: &'static str,
    /// The printer type id `slice_info.config` writes for it, such as `"C12"`.
    pub(crate) printer_model_id: &'static str,
}

/// The printer type id a slicer's `printer_model` name stands for, or `None` for a name no supported model carries.
///
/// Compared exactly: the slicers match the name exactly too (`Preset::get_printer_type`).
pub(crate) fn printer_model_id_for_slicer_name(name: &str) -> Option<&'static str> {
    crate::models::supported_models()
        .flat_map(|model| model.quirks().slicer_models.iter())
        .find(|known| known.name == name)
        .map(|known| known.printer_model_id)
}

/// One printer model's hardware variations and transport exceptions, as data.
///
/// Get one from [`PrinterModel::quirks()`]. Every model is one `const` row in
/// [`models`], built from `ModelQuirks::new` (which demands the safety limits,
/// camera protocol, AMS layout and drying rule) plus overrides of the defaulted fields. Fields
/// are private: a row is a claim about real hardware, so only this crate writes one.
///
/// Method names follow one convention: `has_*` for physical hardware present on the machine,
/// `supports_*` for a firmware feature, and `uses_*`/`requires_*` for protocol behavior the client
/// must adapt to.
#[derive(Debug, Clone, Copy)]
pub struct ModelQuirks {
    volume: BuildVolume,
    nozzle_temp_max: u16,
    bed_temp_max: BedMax,
    chamber_heater_temp_max: Option<u16>,
    bed_on_z: bool,
    max_feedrate_xy: u32,
    max_feedrate_z: u32,
    max_feedrate_e: u32,
    camera: CameraProtocol,
    ams_pool: crate::ams::AmsPoolComposition,
    dry: DryRule,
    plaintext_ftps_data_channel: bool,
    ftps_tls_1_2: bool,
    door: DoorSensor,
    chamber_temperature_sensor: bool,
    nozzles: NozzleLayout,
    heatbed_thermal_calibration: bool,
    wallclock_rtsp_timestamps: bool,
    auxiliary_fan: bool,
    auxiliary2_fan: bool,
    chamber_exhaust_fan: bool,
    airduct_mode: bool,
    prompt_sound: bool,
    omits_fun: bool,
    print_options_min_firmware: Option<&'static str>,
    store_sent_files: bool,
    print_without_card: Option<bool>,
    ai_monitoring: bool,
    first_layer_inspect: bool,
    buzzer: bool,
    pa_calibration_bits_trusted: bool,
    auto_flow_calibration: bool,
    filament_weight_edit: bool,
    filament_weight_edit_rfid: bool,
    sliced_for: &'static [&'static str],
    slicer_models: &'static [SlicerModel],
    card_mount_path: Option<&'static str>,
}

impl ModelQuirks {
    /// A row with the required facts set and every other field at its most common value.
    ///
    /// Defaults: encrypted FTPS data channel, no TLS 1.2 cap, no door sensor, no chamber
    /// temperature sensor, one nozzle, no heatbed thermal calibration, RTP timestamps, a primary
    /// auxiliary fan (port 2) and nothing else optional. It accepts no sliced file's `printer_model_id`
    /// ([`accepts_sliced_for`](Self::accepts_sliced_for)); a row sets `sliced_for` to its own.
    pub(crate) const fn new(
        limits: SafetyLimits,
        camera: CameraProtocol,
        ams_pool: crate::ams::AmsPoolComposition,
        dry: DryRule,
    ) -> Self {
        Self {
            volume: limits.volume,
            nozzle_temp_max: limits.nozzle_temp_max,
            bed_temp_max: limits.bed_temp_max,
            chamber_heater_temp_max: limits.chamber_heater_temp_max,
            bed_on_z: limits.bed_on_z,
            max_feedrate_xy: limits.max_feedrate_xy,
            max_feedrate_z: limits.max_feedrate_z,
            max_feedrate_e: limits.max_feedrate_e,
            camera,
            ams_pool,
            dry,
            plaintext_ftps_data_channel: false,
            ftps_tls_1_2: false,
            door: DoorSensor::None,
            chamber_temperature_sensor: false,
            nozzles: NozzleLayout::Single,
            heatbed_thermal_calibration: false,
            wallclock_rtsp_timestamps: false,
            auxiliary_fan: true,
            auxiliary2_fan: false,
            chamber_exhaust_fan: false,
            airduct_mode: false,
            prompt_sound: false,
            omits_fun: false,
            print_options_min_firmware: None,
            store_sent_files: false,
            print_without_card: None,
            ai_monitoring: false,
            first_layer_inspect: false,
            buzzer: false,
            pa_calibration_bits_trusted: true,
            auto_flow_calibration: false,
            filament_weight_edit: false,
            filament_weight_edit_rfid: false,
            sliced_for: &[],
            slicer_models: &[],
            card_mount_path: None,
        }
    }

    /// Whether a sliced file whose `printer_model_id` is `printer_model_id` may be printed on this model.
    ///
    /// `printer_model_id` is the printer type id a slicer writes into a `.gcode.3mf`'s
    /// `Metadata/slice_info.config` (BambuStudio's `PRINTER_MODEL_ID_ATTR`, `bbs_3mf.cpp`), such as
    /// `"C12"` for a P1S or `"N2S"` for an A1. A model accepts its own ids plus its
    /// `compatible_machine` list from BambuStudio's `resources/printers/<type>.json`, read at
    /// `00.00.00.00`: X1 Carbon `BL-P001`, X1 `BL-P002`, P1P `C11`, P1S `C12` and X1E `C13` accept
    /// each other; H2C `O1C` and `O1C2` accept each other; H2D `O1D` and H2D Pro `O1E` accept each
    /// other. Every other model's list is empty, so it accepts only its own id. The fallback row
    /// for an unrecognized model accepts nothing.
    ///
    /// Compared ignoring ASCII case, as [`resolve_model`](crate::resolve_model) compares a
    /// `dev_model`. This is BambuStudio's blocking rule: `SelectMachineDialog::is_blocking_printing`
    /// (`SelectMachine.cpp`) refuses to send (`PrintStatusUnsupportedPrinter`) when the file's
    /// model differs from the printer's and is not in the printer's compatible list
    /// (`MachineObject::get_compatible_machine`, `DevPrinterConfigUtil::get_compatible_machine`).
    /// An empty id fails that comparison too. An A1 file's start G-code commands X -48.2 with the
    /// soft endstops off, past a P1S's travel (#657).
    #[must_use]
    pub fn accepts_sliced_for(&self, printer_model_id: &str) -> bool {
        self.sliced_for
            .iter()
            .any(|id| id.eq_ignore_ascii_case(printer_model_id))
    }

    /// Whether this model's telemetry never carries `fun`, whose bit 29 says whether Developer Mode is on.
    ///
    /// The P1 and A1 families (`reference/03_mqtt_telemetry.md`; bambuddy's `bambu_mqtt.py`,
    /// `_probe_developer_mode`). The client asks these with a command instead. The A2L is left out:
    /// no source says whether it sends `fun`.
    pub(crate) fn omits_fun(&self) -> bool {
        self.omits_fun
    }

    /// Returns true if this model requires a plaintext FTPS passive data channel (PROT C) due to board limitations [REF-FTPS-CONN].
    #[must_use]
    pub fn uses_plaintext_ftps_data_channel(&self) -> bool {
        self.plaintext_ftps_data_channel
    }

    /// Returns true if this model's FTPS server must be reached over TLS 1.2 or lower [REF-FTPS-CONN].
    ///
    /// This is a firmware bug workaround, not a real protocol ceiling. Both caps (P2S and X2D) are
    /// **confirmed by symptom with no confirmed mechanism** — each reporter saw the failure
    /// clear when the cap was applied, but neither root cause has been traced, and the X2D's
    /// original explanation has since been measured wrong. A cap costs nothing on a printer that
    /// never offers TLS 1.3, so both are kept. See the `P2S` and `X2D` rows in
    /// `src/quirks/models/` for per-model evidence.
    #[must_use]
    pub fn requires_ftps_tls_1_2(&self) -> bool {
        self.ftps_tls_1_2
    }

    /// Returns the TLS versions an FTPS connector for this model may offer — see [`Self::requires_ftps_tls_1_2`].
    #[must_use]
    pub fn ftps_tls_versions(&self) -> crate::io::TlsVersions {
        if self.ftps_tls_1_2 {
            crate::io::TlsVersions::Tls12Only
        } else {
            crate::io::TlsVersions::Default
        }
    }

    /// Returns where this model reports its door state, or [`DoorSensor::None`] without a door sensor.
    ///
    /// Read the state itself with
    /// [`PrinterTelemetry::door_state`](crate::types::PrinterTelemetry::door_state).
    #[must_use]
    pub fn door_sensor(&self) -> DoorSensor {
        self.door
    }

    /// Returns BambuStudio's device-panel jog speed for `axis`, in mm/min [REF-MOTO-GCODE].
    ///
    /// X and Y are 3000, Z is 900, on every model. Source: BambuStudio `StatusPanel.cpp`, the
    /// `Ctrl_Axis` calls, which `DevAxis::Ctrl_Axis` (`DeviceCore/DevAxisCtrl.cpp`) sends as
    /// `G1 <axis><v> F<speed>`. On a printer that supports the `xyz_ctrl` command BambuStudio
    /// sends that instead, with no speed, so these are its speeds for the G-code path only
    /// ([REF-MOTO-MQTTCTRL]); bambino always jogs with G-code.
    #[must_use]
    pub fn jog_feedrate(&self, axis: Axis) -> u32 {
        match axis {
            Axis::X | Axis::Y => JOG_FEEDRATE_XY,
            Axis::Z => JOG_FEEDRATE_Z,
        }
    }

    /// Returns the fastest move on `axis` this model accepts, in mm/min [REF-MOTO-GCODE].
    ///
    /// The first element (normal mode; the second is silent mode) of `machine_max_speed_x`, `_y`
    /// or `_z` in BambuStudio's `resources/profiles/BBL/machine/*.json`, in mm/s, times 60.
    /// `PrinterClient::move_relative` refuses a faster explicit feedrate. The fallback row for an
    /// unrecognized model uses the lowest value of every listed model.
    #[must_use]
    pub fn max_feedrate(&self, axis: Axis) -> u32 {
        match axis {
            Axis::X | Axis::Y => self.max_feedrate_xy,
            Axis::Z => self.max_feedrate_z,
        }
    }

    /// Returns the fastest extruder move this model accepts, in mm/min [REF-GCODE-EXTRUDE].
    ///
    /// The first element (normal mode; the second is silent mode) of `machine_max_speed_e` in
    /// BambuStudio's `resources/profiles/BBL/machine/*.json`, in mm/s, times 60: 30 mm/s on every
    /// model but H2D, H2D Pro and H2C, which allow 50. `PrinterClient::extrude` refuses a faster
    /// explicit feedrate. The fallback row for an unrecognized model uses the lowest value.
    #[must_use]
    pub fn max_extrude_feedrate(&self) -> u32 {
        self.max_feedrate_e
    }

    /// Returns the camera streaming protocol used by this model's hardware [REF-NET-PORTS].
    #[must_use]
    pub fn camera_protocol(&self) -> CameraProtocol {
        self.camera
    }

    /// Returns true if the model has a physical chamber temperature sensor [REF-THER-DECODE].
    ///
    /// False on open-frame and entry-level machines (A1, A1 Mini, A2L, P1P, P1S), whose reported
    /// chamber value is not a measurement.
    #[must_use]
    pub fn has_chamber_temperature_sensor(&self) -> bool {
        self.chamber_temperature_sensor
    }

    /// Returns how this model's hotends are arranged.
    #[must_use]
    pub fn nozzle_layout(&self) -> NozzleLayout {
        self.nozzles
    }

    /// Returns the number of physical hotends: `1` single, `2` IDEX, `7` on the H2C's rack (1 fixed + 6 interchangeable), `9` on the H3C's, `7` on the P3C's.
    #[must_use]
    pub fn physical_nozzle_count(&self) -> u8 {
        self.nozzles.nozzle_count()
    }

    /// Returns the number of extruders: `2` on the H2D, H2D Pro, X2D and H2C, `1` elsewhere, the H3C and P3C included.
    #[must_use]
    pub fn extruder_count(&self) -> u8 {
        self.nozzles.extruder_count()
    }

    /// Returns true if the model mounts its hotends from a swappable tool-changer rack (H2C, H3C, P3C) — see [`NozzleLayout::Rack`].
    #[must_use]
    pub fn has_nozzle_rack(&self) -> bool {
        matches!(self.nozzles, NozzleLayout::Rack { .. })
    }

    /// Returns the physical nozzle ids of this model's rack docks, or `None` without a rack.
    ///
    /// `RACK_NOZZLE_ID_BASE ..= RACK_NOZZLE_ID_BASE + docks - 1`: `16..=21` on the H2C, `16..=24` on the H3C, `16..=22` on the P3C.
    #[must_use]
    pub fn rack_nozzle_ids(&self) -> Option<core::ops::RangeInclusive<u8>> {
        self.nozzles.rack_nozzle_ids()
    }

    /// Returns the ids this model's external spool inputs report: `247..=255` on the H3C and `249..=255` on the P3C (one per rack dock), `254..=255` elsewhere.
    ///
    /// The model-free `ams::ids::is_external_spool_id` predicate answers only `254`/`255`; use this
    /// wherever the model is known.
    #[must_use]
    pub fn external_spool_ids(&self) -> core::ops::RangeInclusive<u8> {
        self.nozzles.external_spool_ids()
    }

    /// Returns true if `id` names one of this model's external spool inputs, per [`external_spool_ids`](Self::external_spool_ids).
    #[must_use]
    pub fn is_external_spool_id(&self, id: u8) -> bool {
        self.external_spool_ids().contains(&id)
    }

    /// Returns the rack address the external input `id` feeds, `255 - id`, or `None` unless this model has a per-dock input there.
    ///
    /// Only a rack with no fixed hotend (H3C, P3C) has per-hotend inputs. BambuStudio's
    /// `DevAmsTray::get_nozzle_addr_id` (`DevFilaSystem.cpp`), `EXT_SPOOL` branch.
    #[must_use]
    pub fn external_spool_rack_address(&self, id: u8) -> Option<u8> {
        match self.nozzles {
            NozzleLayout::Rack {
                fixed_hotend: false,
                ..
            } if self.is_external_spool_id(id) => Some(u8::MAX - id),
            _ => None,
        }
    }

    /// Returns the physical nozzle id of the hotend the external input `id` feeds, `RACK_NOZZLE_ID_BASE + (255 - id)`, or `None` as for [`external_spool_rack_address`](Self::external_spool_rack_address).
    ///
    /// `247` feeds nozzle `24` and `255` feeds nozzle `16` on the H3C. BambuStudio's
    /// `DevAmsTray::get_nozzle_pos_id` (`DevFilaSystem.cpp`), `EXT_SPOOL` branch.
    #[must_use]
    pub fn external_spool_nozzle_id(&self, id: u8) -> Option<u8> {
        self.external_spool_rack_address(id)
            .map(|address| RACK_NOZZLE_ID_BASE + address)
    }

    /// Returns the `ams_mapping2` feed source for the external input `id`, or `None` if this model has no such input.
    ///
    /// `Some` for `254..=255` on any model, plus `247..=253` on the H3C and `249..=253` on the P3C.
    /// The source's entry is `{ams_id: id, slot_id: 0}`, as BambuStudio builds it for an external
    /// tray.
    #[must_use]
    pub fn external_input_source(&self, id: u8) -> Option<crate::ams::MaterialSource> {
        self.is_external_spool_id(id)
            .then_some(crate::ams::MaterialSource::ExternalInput { ams_id: id })
    }

    /// Returns this model's physical AMS unit pool structure.
    ///
    /// Whether standard AMS and AMS-HT units share one combined pool or draw from independent
    /// pools, each pool's unit-count ceiling, and whether an AMS Lite attaches alongside or
    /// instead of the shared pool. Confirmed against `MODEL_MATRIX.csv`'s "AMS Unit Limits" row.
    /// Size a per-unit UI from
    /// [`AmsPoolComposition::max_units`](crate::ams::AmsPoolComposition::max_units).
    #[must_use]
    pub fn ams_pool_composition(&self) -> crate::ams::AmsPoolComposition {
        self.ams_pool
    }

    /// Returns true if the model runs nozzle offset calibration — every model with more than one hotend.
    #[must_use]
    pub fn supports_nozzle_offset_calibration(&self) -> bool {
        self.physical_nozzle_count() > 1
    }

    /// Returns true if the model runs heatbed leveling and thermal profile calibration (`calibration` option bit 5).
    ///
    /// False on every model so far. Observed inert on a P1S: the firmware accepts the bit,
    /// acknowledges the command `"result": "success"`, and queues no stage for it
    /// [REF-MQTT-LIFECYCLE]. Since the wire reports success either way, a model is assumed not to
    /// support this until a capture shows a stage queued for it: guessing wrong toward
    /// "unsupported" costs a rejected command rather than a silently skipped calibration.
    #[must_use]
    pub fn supports_heatbed_thermal_calibration(&self) -> bool {
        self.heatbed_thermal_calibration
    }

    /// Returns the `calibration` routines this model actually executes [REF-MQTT-LIFECYCLE].
    ///
    /// Bed leveling, vibration compensation and motor noise (bits 1–3) are supported everywhere
    /// observed. Nozzle height (bit 4) follows [`Self::supports_nozzle_offset_calibration`] and
    /// heatbed thermal (bit 5) follows [`Self::supports_heatbed_thermal_calibration`]. Bits 0 and
    /// 6 are internal/undocumented and never included.
    #[must_use]
    pub fn supported_calibration(&self) -> CalibrationOption {
        let mut supported = CalibrationOption::BED_LEVELING
            | CalibrationOption::VIBRATION_COMPENSATION
            | CalibrationOption::MOTOR_NOISE_CANCELLATION;
        if self.supports_nozzle_offset_calibration() {
            supported |= CalibrationOption::NOZZLE_HEIGHT;
        }
        if self.supports_heatbed_thermal_calibration() {
            supported |= CalibrationOption::HEATBED_THERMAL;
        }
        supported
    }

    /// Returns true if the build plate moves along the Z-axis (CoreXY bed-on-Z platforms) [REF-MOTO-GCODE].
    #[must_use]
    pub fn is_bed_on_z(&self) -> bool {
        self.bed_on_z
    }

    /// Checks raw G-code against this model's limits: what `PrinterClient::send_gcode` enforces.
    ///
    /// Rejects, with [`Error::ModelMismatch`]:
    ///
    /// - axis-constrained `G28` (Z, X or Y) on a bed-on-Z model, which risks a nozzle-to-plate
    ///   collision; bed-slingers allow every homing variant [REF-MOTO-GCODE];
    /// - an `M104`/`M109` `S`/`R`/`B` above [`Self::nozzle_temp_max`];
    /// - an `M140`/`M190` `S`/`R` above [`Self::bed_temp_max`] for `mains_220v`;
    /// - any `M141`/`M191` on a model without an active chamber heater, and an `S`/`R` above
    ///   [`Self::chamber_heater_temp_max`] on one with a heater.
    ///
    /// A temperature argument that isn't a plain decimal (`S3e2`, `S0x1F`) is rejected with
    /// [`Error::InvalidArgument`] rather than interpreted. Unlike the typed setters, nothing is
    /// clamped: the G-code is either sent as written or refused.
    ///
    /// Every statement is checked independently, splitting on `\n` and a bare `\r` —
    /// multi-statement payloads are a documented, supported wire shape (see `GCodeRequest`).
    /// Comments and a leading `M117` message are skipped; `G28X`, `G 28 Z` and `G028 Z` are all
    /// recognized as `G28`, since the firmware's parser is undocumented and the scan resolves
    /// every ambiguity toward rejecting.
    ///
    /// Relative moves are **not** bounded — the printer reports no absolute position, so there is
    /// nothing to bound them against; `move_relative` caps a single move's distance instead.
    pub fn validate_gcode(&self, gcode: &str, mains_220v: Option<bool>) -> Result<(), Error> {
        let temps = gcode::TempLimits {
            nozzle_max: self.nozzle_temp_max(),
            bed_max: self.bed_temp_max(mains_220v),
            chamber_max: self.chamber_heater_temp_max(),
        };
        gcode::validate(gcode, self.is_bed_on_z(), Some(&temps))
    }

    /// Returns this model's maximum safe travel per axis.
    #[must_use]
    pub fn build_volume(&self) -> BuildVolume {
        self.volume
    }

    /// Whether `id` addresses a nozzle on this model, as `PrinterClient::set_nozzle_temperature` and the print-job nozzle mapping use it.
    ///
    /// On a tool changer ([`has_nozzle_rack`](Self::has_nozzle_rack), H2C, H3C and P3C) that is `0` or
    /// a dock id in [`rack_nozzle_ids`](Self::rack_nozzle_ids) (`16..=21` on the H2C, `16..=24` on
    /// the H3C, `16..=22` on the P3C) — *not* `0..physical_nozzle_count()`, even though that count is `7` or `9` there.
    /// Elsewhere it is `0..physical_nozzle_count()`.
    ///
    /// **`0` stays valid on every rack model, the H3C included, though the H3C has no fixed
    /// hotend** and its telemetry lists only ids `16..=24`. `0` addresses the extruder, meaning
    /// whichever hotend is currently mounted. It is not a `T` word to put in the G-code: an H3C
    /// ignores `M104 T0 S<t>` (bambuddy #3962), so on a model with one
    /// [extruder](Self::extruder_count) `set_nozzle_temperature` sends plain `M104 S<t>` for `0`.
    ///
    /// `reference/04_toolhead_thermal_motion.md` §4 confirms `16..=21` for the H2C rack slots'
    /// telemetry `stat` field only, not that a write to a passively stored tool does anything, so
    /// this is a permissive address check, not a statement about effect.
    #[must_use]
    pub fn is_valid_nozzle_id(&self, id: u8) -> bool {
        match self.rack_nozzle_ids() {
            Some(docks) => id == 0 || docks.contains(&id),
            None => id < self.physical_nozzle_count(),
        }
    }

    /// Generates a bounded relative move on one axis [REF-MOTO-GCODE].
    ///
    /// `None` when `distance` is zero, non-finite, or exceeds the axis's travel in
    /// [`build_volume()`](Self::build_volume). The cap bounds a single command, not the toolhead's
    /// position — see `format_move_gcode`.
    #[must_use]
    pub fn relative_move_gcode(&self, axis: Axis, distance: f32, feedrate: u32) -> Option<String> {
        let axis_max = match axis {
            Axis::X => self.volume.x,
            Axis::Y => self.volume.y,
            Axis::Z => self.volume.z,
        };
        format_move_gcode(axis, distance, feedrate, axis_max)
    }

    /// Returns true if the model's RTSP camera stream requires wallclock timestamps instead of embedded RTP clock ticks to avoid frame freezing [REF-CAM-RTSPS].
    #[must_use]
    pub fn requires_wallclock_rtsp_timestamps(&self) -> bool {
        self.wallclock_rtsp_timestamps
    }

    /// Returns true if the model has a second auxiliary fan (port 10) [REF-CLIM-FANS].
    ///
    /// Its side is per model: right on the X2D, left on the P2S; see `FanTarget::Auxiliary2`.
    #[must_use]
    pub fn has_auxiliary2_fan(&self) -> bool {
        self.auxiliary2_fan
    }

    /// Returns true if the model has a primary auxiliary fan (port 2) [REF-CLIM-FANS].
    ///
    /// Its side is per model: left on the X2D, right on the P2S; see `FanTarget::Auxiliary`.
    ///
    /// Every model except A1, A1 Mini, A2L (open-frame bed-slingers lacking this fan), P1P
    /// (`MODEL_MATRIX.csv` lists it `Optional`, not guaranteed present) and the plain X1
    /// (BambuStudio's X1 profile sets `auxiliary_fan` to `0`).
    #[must_use]
    pub fn has_auxiliary_fan(&self) -> bool {
        self.auxiliary_fan
    }

    /// Returns true if the model has a chamber exhaust/filtration fan (port 3): H2S, H2D, H2D Pro, H2C, H3C, P3C, X2D [REF-CLIM-FANS].
    #[must_use]
    pub fn has_chamber_exhaust_fan(&self) -> bool {
        self.chamber_exhaust_fan
    }

    /// Returns true if the model switches climate modes with airduct dampers: H2S, H2D, H2D Pro, H2C, H3C, P2S, P3C, X2D [REF-CLIM-FANS].
    #[must_use]
    pub fn supports_airduct_mode(&self) -> bool {
        self.airduct_mode
    }

    /// Returns whether the printer can play prompt sound notifications, with its provenance.
    ///
    /// Reported by `fun` bit 8, else `home_flag` bit 18 (BambuStudio `ParseDetectionV1_0`).
    /// Otherwise the model rule: A1, A1 Mini and A2L only, BambuStudio's per-model
    /// `support_prompt_sound` (`N1.json`, `N2S.json`, `N9.json`).
    #[must_use]
    pub fn prompt_sound_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: Some(bits::FUN_PROMPT_SOUND_BIT),
            fun2: None,
            home_flag: Some(bits::HOME_FLAG_PROMPT_SOUND_SUPPORTED_BIT),
        }
        .resolve(ctx, Support::Inferred(self.prompt_sound))
    }

    /// Returns whether the printer can set step-loss auto-recovery, with its provenance.
    ///
    /// No telemetry bit reports it. BambuStudio's per-model `support_auto_recovery_step_loss` is
    /// true on every model, but on the X1 and X1C only from firmware `01.01.01.00`; with that
    /// version unread, they are assumed supported.
    #[must_use]
    pub fn auto_recovery_support(&self, ctx: &QuirkContext) -> Support {
        self.print_options_rule(ctx)
    }

    /// Returns whether the printer can set AMS Filament Backup, with its provenance.
    ///
    /// The same model rule as [`auto_recovery_support`](Self::auto_recovery_support), from
    /// BambuStudio's per-model `support_filament_backup`. BambuStudio additionally hides the
    /// control without an AMS attached (`DevFilaSystem::CanShowFilamentBackup`); this does not
    /// check for one.
    #[must_use]
    pub fn filament_backup_support(&self, ctx: &QuirkContext) -> Support {
        self.print_options_rule(ctx)
    }

    /// Returns whether the printer can detect filament tangles, with its provenance.
    ///
    /// Reported by `fun` bit 9, else `home_flag` bit 19. No model rule exists, so nothing
    /// reported means `Assumed(false)`.
    #[must_use]
    pub fn filament_tangle_detect_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: Some(bits::FUN_TANGLE_DETECT_BIT),
            fun2: None,
            home_flag: Some(bits::HOME_FLAG_TANGLE_DETECT_SUPPORTED_BIT),
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer has on/off nozzle blob detection, with its provenance.
    ///
    /// Reported by `fun` bit 13, else `home_flag` bit 25. No model rule exists, so nothing
    /// reported means `Assumed(false)`.
    #[must_use]
    pub fn nozzle_blob_detect_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: Some(bits::FUN_NOZZLE_BLOB_DETECT_BIT),
            fun2: None,
            home_flag: Some(bits::HOME_FLAG_NOZZLE_BLOB_DETECT_SUPPORTED_BIT),
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer has the off/on/auto smart nozzle blob detection, with its provenance.
    ///
    /// Reported by `fun2` bit 15 only. No model rule exists, so nothing reported means
    /// `Assumed(false)` — always the case on P1 and A1, which send no `fun2`.
    #[must_use]
    pub fn smart_nozzle_blob_detect_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: None,
            fun2: Some(bits::FUN2_SMART_NOZZLE_BLOB_DETECT_BIT),
            home_flag: None,
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer has non-visual air-printing detection, with its provenance.
    ///
    /// Reported by `home_flag` bit 29 (`DeviceManager.cpp`). No model rule exists, so
    /// nothing reported means `Assumed(false)`. BambuStudio also forces it off while the AMS
    /// runs its AMS2/AMS-HT firmware (`DeviceManager.cpp`); this crate doesn't decode
    /// which AMS firmware runs, so that override isn't applied.
    #[must_use]
    pub fn air_print_detect_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: None,
            fun2: None,
            home_flag: Some(bits::HOME_FLAG_AIR_PRINT_DETECT_SUPPORTED_BIT),
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer can purify chamber air at print end, with its provenance.
    ///
    /// Reported by `fun2` bit 4 only. No model rule exists, so nothing reported means
    /// `Assumed(false)`.
    #[must_use]
    pub fn air_purification_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: None,
            fun2: Some(bits::FUN2_AIR_PURIFICATION_BIT),
            home_flag: None,
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer can warn or pause when its door opens mid-print, with its provenance.
    ///
    /// Reported by `fun` bit 12 (`DeviceManager.cpp`). Otherwise inferred from the model's
    /// door sensor: a printer without one can't check its door.
    #[must_use]
    pub fn door_open_check_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: Some(bits::FUN_DOOR_OPEN_CHECK_BIT),
            fun2: None,
            home_flag: None,
        }
        .resolve(ctx, Support::Inferred(self.door != DoorSensor::None))
    }

    /// Returns whether the printer has idle heating protection, with its provenance.
    ///
    /// Reported by `fun` bit 62 (`DevPrintOptions.cpp`). No model rule exists, so nothing
    /// reported means `Assumed(false)` — always the case on P1 and A1, which send no `fun`.
    #[must_use]
    pub fn idle_heating_protection_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: Some(bits::FUN_IDLE_HEATING_PROTECTION_BIT),
            fun2: None,
            home_flag: None,
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer serves the port-6000 file tunnel, with its provenance [REF-FILESVC].
    ///
    /// Reported by `fun` bit 31, BambuStudio's `is_support_brtc` ("support tcp and upload
    /// protocol"). Studio uses that bit to choose the tunnel over FTPS for uploads
    /// (`SendToPrinterDialog`) and to enable its skip-objects button
    /// (`PrintingTaskPanel::enable_partskip_button`).
    ///
    /// Without a reported bit: a chamber-image model ([`CameraProtocol::BinaryJpeg`]) is
    /// `Inferred(false)`. Those printers send no `fun`, and their port 6000 is the camera server,
    /// which ignores the tunnel's login (P1S, `01.10.00.00`). Any other model is `Assumed(true)`,
    /// unlike Studio, which defaults the flag to false until telemetry arrives: every captured
    /// RTSPS model that sends `fun` sets the bit, and a client that tries and fails the handshake
    /// falls back to FTPS.
    #[must_use]
    pub fn file_tunnel_support(&self, ctx: &QuirkContext) -> Support {
        let model = if self.camera == CameraProtocol::BinaryJpeg {
            Support::Inferred(false)
        } else {
            Support::Assumed(true)
        };
        SupportBits {
            fun: Some(bits::FUN_BRTC_BIT),
            fun2: None,
            home_flag: None,
        }
        .resolve(ctx, model)
    }

    /// Returns whether the printer has internal storage (`emmc`) to upload to and print from, with its provenance [REF-FILESVC].
    ///
    /// For a printer not yet connected, such as one in a list of upload targets. A connected
    /// client asks the printer itself with
    /// [`PrinterClient::upload_storages`](crate::client::PrinterClient::upload_storages), which
    /// reads the file tunnel's storage list.
    ///
    /// Reported by `fun2` bit 0, BambuStudio's `is_support_print_with_emmc` (`DeviceManager.cpp`,
    /// `parse_new_info`). In LAN mode Studio's print dialog lets a job start with no card when it
    /// is set (`SelectMachineDialog::update_show_status`), and passes it to the print job as
    /// `could_emmc_print`. The captured P2S, H2C and X2D set it.
    ///
    /// Without a reported bit, the model rule is `Inferred`. No upstream records a model's
    /// storages directly, so it follows BambuStudio's per-model `support_print_without_sd`
    /// (`resources/printers/*.json`, from each model's first firmware). That is true for X1, X1C,
    /// X1E, X2D, P2S, P3C, H2S, H2D, H2D Pro, H2C and H3C, and false for P1P, P1S, A1, A1 mini and
    /// A2L. bambuddy agrees for the H2 series, P2S and X2D, whose firmware keeps sent files on
    /// eMMC (`services/print_storage.py`). It says nothing of the X1 series, P3C or H3C, so those
    /// rows rest on Studio alone. The false models also don't serve the file tunnel
    /// ([`file_tunnel_support`](Self::file_tunnel_support)), the only way to reach internal
    /// storage. A model with no rule, such as an unrecognized one, is `Assumed(false)`.
    #[must_use]
    pub fn internal_storage_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: None,
            fun2: Some(bits::FUN2_PRINT_WITH_EMMC_BIT),
            home_flag: None,
        }
        .resolve(
            ctx,
            self.print_without_card
                .map_or(Support::Assumed(false), Support::Inferred),
        )
    }

    /// Returns whether the printer has external storage (a microSD card slot or a USB port), with its provenance.
    ///
    /// Always `Assumed(true)`. No upstream records it per model, and no telemetry reports the
    /// slot rather than the medium. Both upstreams treat every model as having one: bambuddy
    /// states that port 990 "on every Bambu model" serves external storage, the SD card or USB
    /// stick (`services/print_storage.py`), and BambuStudio's LAN send over FTPS (`SendJob`), the
    /// path for every model without the file tunnel, targets it. Over the tunnel, Studio's send
    /// dialog (`SendToPrinterDialog::update_storage_list`) shows each non-`emmc` storage label as
    /// "External", greyed out when the card state is `NO_SDCARD`. Whether a medium is in the slot is
    /// [`Telemetry::sdcard_status`](crate::client::Telemetry::sdcard_status). Nothing says
    /// whether the slot takes a card or a USB stick.
    #[must_use]
    pub fn external_storage_support(&self) -> Support {
        Support::Assumed(true)
    }

    /// Returns true if the model can keep sent print files on external storage: X1, X1C, X2D, P2S, P3C, H2S, H2D, H2D Pro, H2C, H3C.
    ///
    /// No telemetry bit reports it. BambuStudio's per-model
    /// `support_save_remote_print_file_to_storage` (`resources/printers/*.json`) is true from
    /// each listed model's first firmware and absent elsewhere.
    #[must_use]
    pub fn supports_store_sent_files(&self) -> bool {
        self.store_sent_files
    }

    /// Returns true if a tray's spool weight can be edited on this model: H3C, P3C.
    ///
    /// `rfid_spool` asks about a tray holding a Bambu RFID spool, which BambuStudio's per-model
    /// profile flags separately: `support_filament_remain_edit` and
    /// `support_filament_remain_edit_rfid` (`resources/printers/*.json`), both `true` in
    /// `N10.json` and `N11.json` and absent elsewhere. bambuddy keeps the same model list
    /// (`FILAMENT_REMAIN_EDIT_MODELS`, `FILAMENT_REMAIN_EDIT_RFID_MODELS`).
    /// [`Telemetry::filament_weight_edit_support`](crate::client::Telemetry::filament_weight_edit_support)
    /// also honors a flag the printer reports.
    #[must_use]
    pub fn supports_filament_weight_edit(&self, rfid_spool: bool) -> bool {
        self.filament_weight_edit && (!rfid_spool || self.filament_weight_edit_rfid)
    }

    /// Returns whether the printer runs one camera detector that `xcam_control_set` can switch, with its provenance.
    ///
    /// Per module, following BambuStudio (`DevPrintOptions.cpp` `ParseDetectionV1_0`, per-model
    /// `resources/printers/*.json`):
    ///
    /// * **AI monitoring** — reported by `xcam.cfg` being present, else the model rule below.
    /// * **Build plate marker detection** — the model rule below.
    /// * **Spaghetti, pile-up, nozzle clumping, air printing** — `fun` bits 42-45, else
    ///   `Assumed(false)`.
    /// * **Build plate alignment, foreign object, displacement** — `fun2` bits 2, 13, 14, else
    ///   `Assumed(false)`.
    /// * **First-layer inspection** — per-model `support_first_layer_inspect`: X1, X1C, X1E only.
    ///
    /// The model rule for AI monitoring and plate markers is `support_ai_monitoring` /
    /// `support_build_plate_marker_detect`, true on X1, X1C, X1E, X2D, P2S, P3C and the H2 family (H3C included), and
    /// on X1/X1C only from the release in [`auto_recovery_support`](Self::auto_recovery_support).
    /// P1 and A1 profiles mark every camera detector unsupported.
    #[must_use]
    pub fn xcam_module_support(&self, module: XcamModule, ctx: &QuirkContext) -> Support {
        let reported = |fun: Option<u32>, fun2: Option<u32>| {
            SupportBits {
                fun,
                fun2,
                home_flag: None,
            }
            .resolve(ctx, Support::Assumed(false))
        };
        match module {
            XcamModule::PrintingMonitor if ctx.xcam_cfg.is_some() => Support::Reported(true),
            XcamModule::PrintingMonitor | XcamModule::BuildplateMarkerDetector => {
                if self.ai_monitoring {
                    self.print_options_rule(ctx)
                } else {
                    Support::Inferred(false)
                }
            }
            XcamModule::FirstLayerInspector => Support::Inferred(self.first_layer_inspect),
            XcamModule::SpaghettiDetector => reported(Some(bits::FUN_SPAGHETTI_BIT), None),
            XcamModule::PileupDetector => reported(Some(bits::FUN_PILEUP_BIT), None),
            XcamModule::ClumpDetector => reported(Some(bits::FUN_NOZZLE_CLUMPING_BIT), None),
            XcamModule::AirprintDetector => reported(Some(bits::FUN_AIR_PRINTING_BIT), None),
            XcamModule::PlateOffsetSwitch => reported(None, Some(bits::FUN2_PLATE_ALIGN_BIT)),
            XcamModule::FodCheck => reported(None, Some(bits::FUN2_FOD_CHECK_BIT)),
            XcamModule::ModelMovementCheck => reported(None, Some(bits::FUN2_DISPLACEMENT_BIT)),
        }
    }

    /// Returns whether the printer can run flow dynamics (pressure advance) calibration as part of a print job, with its provenance.
    ///
    /// This gates [`PrintJobConfig::flow_calibration`](crate::mqtt::PrintJobConfig::flow_calibration),
    /// the printer-side automatic PA calibration; BambuStudio's Send dialog hides that control
    /// without it (`SelectMachine.cpp`, `update_option_opts`). Resolved as BambuStudio's
    /// `is_support_pa_calibration` (`DeviceManager.cpp`):
    ///
    /// * `print.support_flow_calibration`, a plain boolean, wins when the printer sends it. No
    ///   capture shows one doing so: in BambuStudio the value comes from its printer profile
    ///   (`resources/printers/<type>.json`), and the bits below overwrite it whenever they are
    ///   reported, so the profile value is not used as a model rule here.
    /// * Otherwise `fun` bit 7, else `home_flag` bit 16. **P1P and P1S ignore both bits**:
    ///   BambuStudio forces the result false on `series_p1p` because those printers push the
    ///   bit set without supporting the calibration (the P1S fixture's `home_flag` has bit 16
    ///   set), so the answer there is `Inferred(false)`.
    /// * Nothing reported means `Assumed(false)`, BambuStudio's initializer.
    #[must_use]
    pub fn pa_calibration_support(&self, ctx: &QuirkContext) -> Support {
        if let Some(reported) = ctx.support_flow_calibration {
            return Support::Reported(reported);
        }
        if !self.pa_calibration_bits_trusted {
            return Support::Inferred(false);
        }
        SupportBits {
            fun: Some(bits::FUN_PA_CALIBRATION_BIT),
            fun2: None,
            home_flag: Some(bits::HOME_FLAG_PA_CALIBRATION_SUPPORTED_BIT),
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether per-job flow dynamics calibration can be set to Auto, with its provenance.
    ///
    /// Auto calibrates only when the filament or nozzle changed since the last calibration
    /// (Bambu Lab wiki, *Flow Dynamics Calibration*). It needs
    /// [`pa_calibration_support`](Self::pa_calibration_support) first, whose answer is returned
    /// unchanged when it denies. Otherwise the model rule: BambuStudio's per-model
    /// `support_auto_flow_calibration` (`resources/printers/*.json`), true on H2S, H2D, H2D Pro,
    /// H2C, H3C, P2S, P3C, X2D and A2L. The wiki lists the same models, less the A2L, as offering
    /// Auto/On/Off (its listing for the H3C and P3C has not been checked); X1 and A1 offer On/Off
    /// only.
    ///
    /// BambuStudio also refuses Auto for filaments in a model's `auto_cali_not_support_filaments`,
    /// but every model with that list (`GFU03`, `GFU04`) lacks Auto anyway, so this doesn't check
    /// filaments.
    #[must_use]
    pub fn pa_calibration_auto_support(&self, ctx: &QuirkContext) -> Support {
        let calibration = self.pa_calibration_support(ctx);
        if calibration.is_supported() {
            Support::Inferred(self.auto_flow_calibration)
        } else {
            calibration
        }
    }

    /// Returns whether the printer accepts the per-job PA profile mode, with its provenance.
    ///
    /// This gates [`PrintJobConfig::pa_profile_shared_by_type`](crate::mqtt::PrintJobConfig::pa_profile_shared_by_type).
    /// Reported by `fun2` bit 3 only, BambuStudio's `is_support_pa_mode`; its only use upstream
    /// is to show that option in the Send dialog (`SelectMachine.cpp`). No model rule exists,
    /// so nothing reported means `Assumed(false)`, always the case on P1 and A1, which send no
    /// `fun2`.
    #[must_use]
    pub fn pa_mode_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: None,
            fun2: Some(bits::FUN2_PA_MODE_BIT),
            home_flag: None,
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer has the door-open check's slow-down mode, with its provenance.
    ///
    /// Reported by `fun2` bit 27 only, BambuStudio's `is_support_door_open_check_slow_down`
    /// (`DeviceManager.cpp`, `parse_new_info`); `MachineObject::command_set_door_open_check` says
    /// never to push the mode to a firmware not reporting it. No model rule exists, so nothing
    /// reported means `Assumed(false)`, always the case on P1 and A1, which send no `fun2`.
    #[must_use]
    pub fn door_open_check_slow_down_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: None,
            fun2: Some(bits::FUN2_DOOR_OPEN_CHECK_SLOW_DOWN_BIT),
            home_flag: None,
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer has the second, non-visual air-printing detection, with its provenance.
    ///
    /// This is the `print_option` `air_printing_detection` setting (`cfg` bit 41), separate from
    /// the `air_print_detect` one [`air_print_detect_support`](Self::air_print_detect_support)
    /// covers. Reported by `fun2` bit 32 only, BambuStudio's `is_support_detect`
    /// (`DevPrintOptions.cpp`). No model rule exists, so nothing reported means
    /// `Assumed(false)`.
    #[must_use]
    pub fn non_visual_air_print_detect_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: None,
            fun2: Some(bits::FUN2_NON_VISUAL_AIR_PRINT_DETECT_BIT),
            home_flag: None,
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer serves file-tunnel reads of its internal-storage models, with its provenance.
    ///
    /// Reported by `fun2` bit 17 only, BambuStudio's `is_support_model_internal_storage`
    /// (`DeviceManager.cpp`, `parse_new_info`), which shows the Internal tab for models only when
    /// it is set. Listing internal models works regardless; a printer with the bit clear answers
    /// `SUB_FILE` and `FILE_DOWNLOAD` of one with `2` (`reference/08_file_service.md` §8.4,
    /// single source). No model rule exists, so nothing reported means `Assumed(false)`, always
    /// the case on P1 and A1, which send no `fun2`.
    #[must_use]
    pub fn internal_model_read_support(&self, ctx: &QuirkContext) -> Support {
        SupportBits {
            fun: None,
            fun2: Some(bits::FUN2_INTERNAL_MODEL_READ_BIT),
            home_flag: None,
        }
        .resolve(ctx, Support::Assumed(false))
    }

    /// Returns whether the printer has the light `node`, with its provenance.
    ///
    /// Answered from telemetry, not a per-model table. BambuStudio has no per-model light data
    /// (`DevLamp::CtrlSetChamberLight`, `DeviceCore/DevLampCtrl.cpp`, always sends both
    /// `chamber_light` and `chamber_light2` and never `work_light`), and ha-bambulab's model
    /// table (`Features.CHAMBER_LIGHT_2`, `pybambu/models.py`) conflicts with its own X2D
    /// capture, whose `lights_report` lists only `chamber_light` and `work_light`
    /// (`pybambu/mock_data/MOCK-X2D.json`).
    ///
    /// [`Reported(true)`](Support::Reported) once any frame's `lights_report` has named the node;
    /// [`Reported(false)`](Support::Reported) once a full status report has carried a list
    /// without it, since an incremental frame may name only the node that changed and never
    /// settles absence. Otherwise [`Assumed(true)`](Support::Assumed): nothing settles it, so
    /// the command is not refused.
    ///
    /// `heatbed_light` is not modelled: [`LedNode`] has no variant for it.
    #[must_use]
    pub fn light_support(&self, node: LedNode, ctx: &QuirkContext) -> Support {
        if ctx.reported_lights & context::light_bit(node) != 0 {
            Support::Reported(true)
        } else if ctx.lights_list_complete {
            Support::Reported(false)
        } else {
            Support::Assumed(true)
        }
    }

    /// Returns whether a loaded filament's PA (K-value) can be set by choosing a stored PA profile, with its provenance.
    ///
    /// Reported by `print.cali_version`: BambuStudio's AMS slot editor shows its PA profile
    /// picker when the printer has reported a version above `-1` (`DevCalib::IsVersionInited`,
    /// `AMSMaterialsSetting::Popup`). Select a profile with
    /// [`select_k_profile`](crate::client::PrinterClient::select_k_profile). Without it
    /// BambuStudio offers a raw K input instead, so `false` means "no stored-profile picker", not
    /// "no per-filament PA". Nothing reported means `Assumed(false)`.
    ///
    /// **A slot's K-value applies only to a job sent with flow dynamics calibration Off.** With
    /// it On or Auto the printer uses the calibrated value instead; the Bambu Lab wiki
    /// (*Flow Dynamics Calibration*) says a selected profile's K "will still be displayed, but
    /// will only be effective in the 'Off' position". A slot with no profile uses the printer's
    /// default compensation.
    #[must_use]
    pub fn k_profile_selection_support(&self, ctx: &QuirkContext) -> Support {
        ctx.cali_version.map_or(Support::Assumed(false), |version| {
            Support::Reported(version > -1)
        })
    }

    /// The shared auto-recovery and Filament Backup model rule.
    fn print_options_rule(&self, ctx: &QuirkContext) -> Support {
        self.print_options_min_firmware
            .map_or(Support::Inferred(true), |min| {
                firmware_gate(ctx, min, Support::Assumed(true))
            })
    }

    /// Where the printer mounts its card or USB drive in its own file system, such as `/sdcard`; `None` where it isn't known.
    ///
    /// The printer's own path to a file on external storage is this + the file's FTPS path
    /// (`/cache/x.3mf` is `/sdcard/cache/x.3mf` on a P1S, `/media/usb0/cache/x.3mf` on an H2D).
    /// `/sdcard` is BambuStudio's `"ftp_folder": "sdcard/"` in `resources/printers/<id>.json`
    /// (P1P, P1S, A1, A1 mini, A2L), measured on a P1S (#765), and ha-bambulab's url for the X1,
    /// X1C and X1E, unmeasured. `/media/usb0` is observed on the H2D, H2C and X2D only; on the H2C
    /// it is seen in file listings and downloads, not yet in a print start. Every other model is
    /// `None` until a source shows its mount; `MODEL_MATRIX.csv`'s "Card Mount Path" row records
    /// what was searched.
    ///
    /// [`PrintJobConfig::for_file`](crate::mqtt::PrintJobConfig::for_file) starts a card file
    /// listed over FTPS as `file://` + this + the listed path, because `ftp://<path>` reaches only
    /// the card root on a P1S (#765). Where it is `None`, a root file is still sent as
    /// `ftp://<name>`, and [`start_print`](crate::client::PrinterClient::start_print) refuses a file
    /// in a folder.
    #[must_use]
    pub fn card_mount_path(&self) -> Option<&'static str> {
        self.card_mount_path
    }

    /// Returns true if the model has a fire alarm buzzer module: H2S, H2D, H2D Pro, H2C (per pybambu).
    #[must_use]
    pub fn has_buzzer(&self) -> bool {
        self.buzzer
    }

    /// Returns whether `ams_filament_drying` sent over MQTT is honored by this printer, with its provenance.
    ///
    /// "Honored" rather than "accepted": an unsupported printer acks `result: success` and
    /// silently discards the command.
    ///
    /// Resolved in two stages. First, `ctx.fun2` bit 5 — the printer's own answer
    /// (`DeviceManager.cpp`) — wins where it is present, in both directions, since a
    /// per-model rule is a claim about every unit of that model while `fun2` is the machine in
    /// front of you speaking. Second, when `fun2` is absent, the model's rule decides.
    ///
    /// **The second stage is the one that usually runs.** Only BambuStudio reads `fun2` at all,
    /// and the P1 and A1 families send no `fun2` (`reference/03_mqtt_telemetry.md`), so on a
    /// large share of real hardware the reported bit never appears.
    ///
    /// Model rules, sourced from Bambu Lab's per-model firmware release histories and its
    /// *Filament drying guide for AMS 2 Pro and AMS HT* wiki page (thresholds and rejected values
    /// tabulated in `reference/05_materials_ams.md` §5.4). BambuStudio has no model rule of its
    /// own — its `is_support_remote_dry` is a bare `false` initializer that only `fun2` ever sets:
    ///
    /// * **A1 / A1 Mini — never.** Not a hardware limit: these models take AMS 2 Pro and AMS-HT
    ///   units from the shared pool. No known firmware path exposes a remote-dry command; the
    ///   drying guide lists them as "not supported yet", and bambuddy lists them in
    ///   `_DRYING_UNSUPPORTED_MODELS`. The gate is about the command channel, not the attachable
    ///   hardware.
    /// * **P1P / P1S — never.** The AMS can dry, but only from the printer's own screen: P1
    ///   `01.08.00.00` (2025-04-29) says drying starts "from the printer's screen", no later P1
    ///   release adds remote drying, and the drying guide names both as unsupported. Bambu's P1
    ///   manual agrees ("P1S connected AMS drying functions may only be controlled from the P1S
    ///   screen"), bambuddy lists them in `_DRYING_SCREEN_ONLY_MODELS` citing its #2533, and this
    ///   crate's own drying command was tested against a P1S directly.
    /// * **X1, X1C — never.** The drying guide names the X1C alongside P1 and A1 as "not supported
    ///   yet"; X1 `01.09.00.00` (2025-04-29) carries the same screen-only sentence as P1
    ///   `01.08.00.00`, and no X1/X1C release through `01.12.01.00` mentions remote drying.
    /// * **H2D, H2D Pro, H2S, H2C, H3C, P2S, P3C, X2D — firmware-gated.** The vendor states a
    ///   minimum release; see each model's constant for the version and its source.
    /// * **A2L — always.** Its earliest published release, `01.01.00.00`, already has it.
    /// * **Everything else (X1E, unrecognized models) — assumed allowed.** No vendor source states
    ///   either way; the printer answers `result: "fail"` if it can't.
    ///
    /// Takes a [`QuirkContext`] so there is one answer to this question and not two that can
    /// disagree — the failure #240 fixed. Prefer
    /// [`Telemetry::capabilities`](crate::client::Telemetry::capabilities), which builds
    /// the context from cached telemetry for you.
    #[must_use]
    pub fn ams_remote_drying_support(&self, ctx: &QuirkContext) -> Support {
        self.dry.remote(ctx)
    }

    /// Returns whether an AMS drying cycle can run while a print is in progress, with its provenance.
    ///
    /// A separate, strictly narrower capability than
    /// [`ams_remote_drying_support`](Self::ams_remote_drying_support). During a print the firmware
    /// lowers the drying temperature below the printed filament's softening point; this crate does
    /// not reimplement that clamp. On an unsupported printer the firmware refuses mid-print with
    /// `dry_sf_reason` `0`.
    ///
    /// Sourced from the drying guide's "Introduction to Simultaneous Drying and Printing Function"
    /// list plus each model's release history ("Added support for printing while filament is
    /// drying" / "Print While Drying"). **Defaults to deny**, unlike idle remote drying. No `fun2`
    /// bit reports it, but a reported *clear* remote-dry bit refuses it.
    #[must_use]
    pub fn ams_drying_while_printing_support(&self, ctx: &QuirkContext) -> Support {
        self.dry.while_printing(ctx)
    }

    /// Returns the maximum safe nozzle/hotend temperature in °C for this model.
    #[must_use]
    pub fn nozzle_temp_max(&self) -> u16 {
        self.nozzle_temp_max
    }

    /// Returns the maximum safe heated bed temperature in °C for this model.
    ///
    /// `mains_220v` is `Some(true)`/`Some(false)` when the printer's mains voltage region is
    /// known (from `PrinterTelemetry::is_220v_power()`, derived from `home_flag` bit 3), or
    /// `None` before any `home_flag` telemetry has been received. Only the X1 and X1C have a
    /// voltage-dependent ceiling, per the official spec sheet ("Max Build Plate Temperature:
    /// 110°C @220V, 120°C @110V"); with the region unknown they return the lower one. Every
    /// other model ignores the parameter.
    #[must_use]
    pub fn bed_temp_max(&self, mains_220v: Option<bool>) -> u16 {
        match self.bed_temp_max {
            BedMax::Flat(max) => max,
            BedMax::Voltage { v220, v110 } => match mains_220v {
                Some(true) => v220,
                Some(false) => v110,
                None => v220.min(v110),
            },
        }
    }

    /// Returns this model's active chamber heater ceiling in °C (M141), or `None` if it has no active chamber heater [REF-MOTO-GCODE].
    ///
    /// Supported on: X1E, X2D, H2S, H2D, H2D Pro, H2C, H3C. One `Option` rather than a "has heater"
    /// flag plus a ceiling, so the two facts can't be stated inconsistently.
    #[must_use]
    pub fn chamber_heater_temp_max(&self) -> Option<u16> {
        self.chamber_heater_temp_max
    }
}

impl PrinterModel {
    /// Returns the [`ModelQuirks`] for this model variant.
    ///
    /// This is the single dispatch point — all model-specific behavior goes through the row
    /// returned here, rather than match-blocks scattered across the crate.
    pub fn quirks(&self) -> &'static ModelQuirks {
        self.spec_quirks().unwrap_or(&models::unknown::UNKNOWN)
    }
}

/// Logs a warning if `model` is [`PrinterModel::Unknown`], whose quirks are a conservative fallback.
///
/// Called where a client is constructed, not from [`PrinterModel::quirks`], which runs several
/// times per telemetry frame and would repeat the warning at that rate.
pub(crate) fn warn_if_unknown_model(model: PrinterModel) {
    if model == PrinterModel::Unknown {
        log::warn!(
            "Unrecognized printer model — falling back to conservative quirks; travel \
             and temperature limits (180mm axes, 80C bed, 300C nozzle) are the floor of \
             the supported family and will be below this machine's real ceilings"
        );
    }
}
// ============================================================================
// Specialized Telemetry Signal Processing Helpers
// ============================================================================

/// Generates a relative move G-code block, bounded by a client-side `axis_max` distance cap on the single move.
///
/// Not true position-aware crash prevention: the printer reports no absolute axis position over
/// MQTT, so neither firmware nor client can clamp from actual position; this only bounds how far
/// one relative command can travel.
///
/// A Z move is wrapped in reference-mode push/pop (`M1002`) to prevent frame shifting, inside
/// BambuStudio's own jog sequence (`DevAxisCtrl.cpp`): `M211 S` saves the soft-endstop state,
/// `M211 X1 Y1 Z1` enables it, and `M211 R` restores the saved state afterwards, so the
/// printer's `M211` setting is left as it was. Per real H2D hardware testing (bambuddy #2579,
/// confirmed 2026-07-16) firmware does not enforce software travel limits on G-code received
/// over MQTT regardless of `M211` state — it provides no actual crash protection here. X/Y moves
/// get no wrapping; the frame-shifting risk is Z's.
///
/// `None` if `distance` is zero, non-finite, or exceeds `axis_max`.
pub(crate) fn format_move_gcode(
    axis: Axis,
    distance: f32,
    feedrate: u32,
    axis_max: f32,
) -> Option<String> {
    if !distance.is_finite() || distance == 0.0 || distance.abs() > axis_max {
        return None;
    }
    Some(match axis {
        Axis::Z => format!(
            "M211 S\nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91\nG0 Z{distance:.2} F{feedrate}\nG90\nM1002 pop_ref_mode\nM211 R"
        ),
        Axis::X | Axis::Y => format!("G91\nG0 {axis}{distance:.2} F{feedrate}\nG90"),
    })
}

pub(crate) const FAN_STEP_MAX: u8 = 15;
pub(crate) const FAN_ROUNDING_OFFSET: u32 = 7;
/// Largest percentage change one fan step can produce (`ceil(100 / FAN_STEP_MAX)`); a bigger
/// jump bypasses [`FanSpeedDebouncer`].
pub(crate) const DEBOUNCE_BYPASS_DIFF_PCT: i16 =
    (100 + FAN_STEP_MAX as i16 - 1) / FAN_STEP_MAX as i16;
/// Consecutive frames a one-step change must persist before [`FanSpeedDebouncer`] commits it.
pub(crate) const DEBOUNCE_CONFIRM_FRAMES: u8 = 3;

/// Converts a discrete fan speed step (0 to 15) to an integer percentage (0 to 100) [REF-CLIM-FANS].
///
/// Implements standard mathematical rounding logic: `Round(Step * 100 / 15)`.
pub fn fan_step_to_percentage(step: u8) -> u8 {
    if step >= FAN_STEP_MAX {
        100
    } else {
        ((step as u32 * 100 + FAN_ROUNDING_OFFSET) / FAN_STEP_MAX as u32) as u8
    }
}

/// Decodes a raw fan-speed telemetry string (`cooling_fan_speed`/`big_fan1_speed`/ `big_fan2_speed`/`heatbreak_fan_speed`) into a 0-100 percentage via [`fan_step_to_percentage()`].
/// Returns `None` if `raw` is absent or not a valid `u8`.
pub fn decode_fan_percentage(raw: Option<&str>) -> Option<u8> {
    let step: u8 = raw?.parse().ok()?;
    Some(fan_step_to_percentage(step))
}

/// Filters out transient quantization oscillation artifacts emitted by physical fan controllers.
///
/// **Why this is required [REF-CLIM-FANS]:**
/// Due to the low-resolution 0–15 PWM mapping on physical boards, minor fan throttle drift
/// can cause telemetry reports to bounce rapidly between adjacent steps (e.g. step 7 and step 8),
/// triggering interface flickering. This state tracker dampens steps by requiring persistent,
/// consecutive readings before committing a one-step change.
#[derive(Debug, Clone)]
pub struct FanSpeedDebouncer {
    last_stable_percentage: u8,
    consecutive_counts: u8,
    target_value: u8,
}

impl Default for FanSpeedDebouncer {
    fn default() -> Self {
        Self::new()
    }
}

impl FanSpeedDebouncer {
    /// Instantiates a new debouncer initialized to 0% speed.
    pub fn new() -> Self {
        Self {
            last_stable_percentage: 0,
            consecutive_counts: 0,
            target_value: 0,
        }
    }

    /// Processes an raw incoming fan speed percentage, filtering minor step oscillations.
    ///
    /// Allows large transitions (greater than 1 step or ~7% diff) to commit immediately
    /// to maintain user responsiveness, while locking single-step toggles until they persist
    /// for at least 3 consecutive frames.
    pub fn debounce(&mut self, incoming_percentage: u8) -> u8 {
        let diff = (incoming_percentage as i16 - self.last_stable_percentage as i16).abs();

        if diff <= DEBOUNCE_BYPASS_DIFF_PCT {
            // Evaluates whether the change is a transient step bounce or a permanent shift.
            if incoming_percentage == self.last_stable_percentage {
                self.consecutive_counts = 0;
                self.target_value = incoming_percentage;
            } else if incoming_percentage == self.target_value {
                self.consecutive_counts += 1;
                if self.consecutive_counts >= DEBOUNCE_CONFIRM_FRAMES {
                    self.last_stable_percentage = incoming_percentage;
                    self.consecutive_counts = 0;
                }
            } else {
                self.target_value = incoming_percentage;
                self.consecutive_counts = 1;
            }
        } else {
            // Significant control shift (e.g., fan turning off/on completely). Bypass filter.
            self.last_stable_percentage = incoming_percentage;
            self.target_value = incoming_percentage;
            self.consecutive_counts = 0;
        }

        self.last_stable_percentage
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CameraProtocol;
    use crate::models::PrinterModel;

    #[test]
    fn test_each_model_accepts_its_own_sliced_for_id() {
        for (model, id) in [
            (PrinterModel::X1C, "BL-P001"),
            (PrinterModel::X1, "BL-P002"),
            (PrinterModel::P1P, "C11"),
            (PrinterModel::P1S, "C12"),
            (PrinterModel::X1E, "C13"),
            (PrinterModel::A1Mini, "N1"),
            (PrinterModel::A1, "N2S"),
            (PrinterModel::X2D, "N6"),
            (PrinterModel::P2S, "N7"),
            (PrinterModel::A2L, "N9"),
            (PrinterModel::H2C, "O1C"),
            (PrinterModel::H2C, "O1C2"),
            (PrinterModel::H2D, "O1D"),
            (PrinterModel::H2DPro, "O1E"),
            (PrinterModel::H2S, "O1S"),
        ] {
            assert!(
                model.quirks().accepts_sliced_for(id),
                "{model} rejects {id}"
            );
        }
    }

    #[test]
    fn test_sliced_for_compatible_lists_match_bambustudio() {
        // The X1/P1 line accepts each other, and a file sliced for the A1 is refused (#657).
        for model in [
            PrinterModel::X1C,
            PrinterModel::X1,
            PrinterModel::X1E,
            PrinterModel::P1P,
            PrinterModel::P1S,
        ] {
            for id in ["BL-P001", "BL-P002", "C11", "C12", "C13"] {
                assert!(
                    model.quirks().accepts_sliced_for(id),
                    "{model} rejects {id}"
                );
            }
            for id in ["N1", "N2S", "O1D", "N7"] {
                assert!(
                    !model.quirks().accepts_sliced_for(id),
                    "{model} accepts {id}"
                );
            }
        }
        assert!(!PrinterModel::P1S.quirks().accepts_sliced_for("N2S"));
        assert!(PrinterModel::H2D.quirks().accepts_sliced_for("O1E"));
        assert!(PrinterModel::H2DPro.quirks().accepts_sliced_for("O1D"));
        assert!(PrinterModel::H2C.quirks().accepts_sliced_for("O1C2"));
        assert!(!PrinterModel::H2C.quirks().accepts_sliced_for("O1D"));
        assert!(!PrinterModel::H2S.quirks().accepts_sliced_for("O1D"));
        assert!(!PrinterModel::A1.quirks().accepts_sliced_for("N1"));
        assert!(!PrinterModel::A1Mini.quirks().accepts_sliced_for("N2S"));
        assert!(!PrinterModel::P1S.quirks().accepts_sliced_for(""));
    }

    #[test]
    fn test_sliced_for_ignores_ascii_case() {
        assert!(PrinterModel::P1S.quirks().accepts_sliced_for("c12"));
        assert!(PrinterModel::A1.quirks().accepts_sliced_for("n2s"));
    }

    #[test]
    fn test_unknown_accepts_no_sliced_for_id() {
        for id in ["BL-P001", "C12", "N2S", "O1D", ""] {
            assert!(
                !PrinterModel::Unknown.quirks().accepts_sliced_for(id),
                "{id}"
            );
        }
    }

    #[test]
    fn test_every_accepted_sliced_for_id_is_a_known_model_token() {
        for model in crate::models::supported_models() {
            for id in model.quirks().sliced_for {
                assert_ne!(
                    crate::models::resolve_model("", Some(id)),
                    PrinterModel::Unknown,
                    "{model}: {id} is no model's dev token"
                );
            }
        }
    }

    /// Every model is known by a slicer name whose id its own row accepts, and no name stands for two models (#770).
    #[test]
    fn test_every_model_has_a_slicer_name_its_row_accepts() {
        #[cfg(not(feature = "std"))]
        use alloc::vec::Vec;
        let mut names = Vec::new();
        for model in crate::models::supported_models() {
            let known = model.quirks().slicer_models;
            assert!(!known.is_empty(), "{model} has no slicer name");
            for slicer in known {
                assert!(
                    model.quirks().accepts_sliced_for(slicer.printer_model_id),
                    "{model} rejects its own {}",
                    slicer.printer_model_id
                );
                assert!(!names.contains(&slicer.name), "{} twice", slicer.name);
                names.push(slicer.name);
            }
        }
        // `resources/profiles/BBL/machine/<name>.json`, BambuStudio and OrcaSlicer.
        for (name, id) in [
            ("Bambu Lab P1S", "C12"),
            ("Bambu Lab X1 Carbon", "BL-P001"),
            ("Bambu Lab A1 mini", "N1"),
            ("Bambu Lab H2C", "O1C2"),
        ] {
            assert_eq!(printer_model_id_for_slicer_name(name), Some(id), "{name}");
        }
        for name in ["Bambu Lab P1s", "P1S", "Bambu Lab P1S 0.4 nozzle", ""] {
            assert_eq!(printer_model_id_for_slicer_name(name), None, "{name}");
        }
    }

    /// The model rules, which are what actually run on hardware — `fun2` is BambuStudio-only and
    /// absent on P1/A1 entirely, so these paths carry the weight. Sourced from the vendor release
    /// histories and drying guide (`reference/05_materials_ams.md` §5.4).
    #[test]
    fn test_model_rules_without_a_reported_bit() {
        let none = QuirkContext::empty();
        let newest = QuirkContext::empty().with_firmware(Some("99.99.99.99"));

        // Never, regardless of firmware: A1 (no remote-dry command path), P1 (screen-only), X1/X1C
        // (named unsupported by the drying guide).
        for model in [
            PrinterModel::A1,
            PrinterModel::A1Mini,
            PrinterModel::P1P,
            PrinterModel::P1S,
            PrinterModel::X1C,
            PrinterModel::X1,
        ] {
            assert_eq!(
                model.quirks().ams_remote_drying_support(&none),
                Support::Inferred(false),
                "{model:?}"
            );
            assert!(
                !model
                    .quirks()
                    .ams_remote_drying_support(&newest)
                    .is_supported(),
                "{model:?} must stay false even on the newest firmware"
            );
        }

        // Firmware-gated: at the threshold allows, just below refuses, unread is assumed yes.
        for (model, min, below) in [
            (PrinterModel::H3C, "01.01.03.00", "01.01.02.99"),
            (PrinterModel::P3C, "01.01.00.00", "01.00.99.99"),
            (PrinterModel::P2S, "01.02.00.00", "01.01.99.99"),
            (PrinterModel::H2D, "01.03.00.00", "01.02.99.99"),
            (PrinterModel::H2DPro, "01.02.00.00", "01.01.99.99"),
            (PrinterModel::H2S, "01.02.00.00", "01.01.99.99"),
            (PrinterModel::H2C, "01.02.00.00", "01.01.99.99"),
        ] {
            let at = QuirkContext::empty().with_firmware(Some(min));
            assert_eq!(
                model.quirks().ams_remote_drying_support(&at),
                Support::Inferred(true),
                "{model:?} at its minimum {min}"
            );
            let ctx = QuirkContext::empty().with_firmware(Some(below));
            assert_eq!(
                model.quirks().ams_remote_drying_support(&ctx),
                Support::Inferred(false),
                "{model:?} at {below} is below its minimum"
            );

            // An unread version is "nobody asked", not "too old": only a version actually read
            // and judged refuses, so capability never depends on call ordering. Deliberately
            // unlike bambuddy, whose `bool(firmware and ...)` is a Python None-guard on a
            // background scheduler — see `DryRule::Firmware`.
            assert_eq!(
                model.quirks().ams_remote_drying_support(&none),
                Support::Assumed(true),
                "{model:?} with no firmware read"
            );
        }

        // Earliest published release already has it: an unread version is inferred, not assumed.
        for model in [PrinterModel::X2D, PrinterModel::A2L] {
            assert_eq!(
                model.quirks().ams_remote_drying_support(&none),
                Support::Inferred(true),
                "{model:?}"
            );
        }
        let x2d_first = QuirkContext::empty().with_firmware(Some("01.01.00.00"));
        assert!(
            PrinterModel::X2D
                .quirks()
                .ams_remote_drying_support(&x2d_first)
                .is_supported(),
            "X2D at its earliest release"
        );

        // No vendor source either way: assumed allowed.
        assert_eq!(
            PrinterModel::X1E.quirks().ams_remote_drying_support(&none),
            Support::Assumed(true)
        );
    }

    /// Drying while printing defaults to deny and has no reporting bit of its own; a clear
    /// remote-dry bit still refuses it, a set one proves nothing.
    #[test]
    fn test_drying_while_printing_rules() {
        let none = QuirkContext::empty();

        for model in [
            PrinterModel::A1,
            PrinterModel::A1Mini,
            PrinterModel::P1P,
            PrinterModel::P1S,
            PrinterModel::X1C,
            PrinterModel::X1,
        ] {
            assert_eq!(
                model.quirks().ams_drying_while_printing_support(&none),
                Support::Inferred(false),
                "{model:?}"
            );
        }

        for (model, min, below) in [
            (PrinterModel::H3C, "01.01.03.00", "01.01.02.99"),
            (PrinterModel::P3C, "01.01.00.00", "01.00.99.99"),
            (PrinterModel::P2S, "01.02.00.00", "01.01.99.99"),
            (PrinterModel::H2D, "01.03.00.00", "01.02.99.99"),
            (PrinterModel::H2DPro, "01.02.00.00", "01.01.99.99"),
            (PrinterModel::H2S, "01.02.00.00", "01.01.99.99"),
            (PrinterModel::H2C, "01.02.00.00", "01.01.99.99"),
        ] {
            let q = model.quirks();
            assert_eq!(
                q.ams_drying_while_printing_support(&none),
                Support::Assumed(false),
                "{model:?} with no firmware read defaults to deny"
            );
            let at = QuirkContext::empty().with_firmware(Some(min));
            assert!(
                q.ams_drying_while_printing_support(&at).is_supported(),
                "{model:?} at {min}"
            );
            let old = QuirkContext::empty().with_firmware(Some(below));
            assert!(
                !q.ams_drying_while_printing_support(&old).is_supported(),
                "{model:?} at {below}"
            );
        }

        for model in [PrinterModel::X2D, PrinterModel::A2L] {
            assert_eq!(
                model.quirks().ams_drying_while_printing_support(&none),
                Support::Inferred(true),
                "{model:?}"
            );
        }
        for model in [PrinterModel::X1E, PrinterModel::Unknown] {
            assert_eq!(
                model.quirks().ams_drying_while_printing_support(&none),
                Support::Assumed(false),
                "{model:?}"
            );
        }

        let h2s = PrinterModel::H2S.quirks();
        let clear = QuirkContext::empty()
            .with_fun2(Some("00"))
            .with_firmware(Some("99.99.99.99"));
        assert_eq!(
            h2s.ams_drying_while_printing_support(&clear),
            Support::Reported(false)
        );
        let set = QuirkContext::empty().with_fun2(Some("20"));
        assert_eq!(
            h2s.ams_drying_while_printing_support(&set),
            Support::Assumed(false),
            "a set idle bit is not evidence for the concurrent case"
        );
    }

    #[test]
    fn test_fan_step_rounding() {
        assert_eq!(fan_step_to_percentage(0), 0);
        assert_eq!(fan_step_to_percentage(15), 100);
        assert_eq!(fan_step_to_percentage(8), 53);
        assert_eq!(fan_step_to_percentage(4), 27);
    }

    #[test]
    fn test_fan_debounce_filter() {
        let mut debouncer = FanSpeedDebouncer::new();

        assert_eq!(debouncer.debounce(53), 53);

        assert_eq!(debouncer.debounce(47), 53);
        assert_eq!(debouncer.debounce(47), 53);

        assert_eq!(debouncer.debounce(47), 47);

        assert_eq!(debouncer.debounce(53), 47);
        assert_eq!(debouncer.debounce(47), 47);
    }

    // Per-model quirks assertion tests

    #[test]
    fn test_print_option_support_precedence() {
        let p1s = PrinterModel::P1S.quirks();
        // Nothing reported: the model rule.
        assert_eq!(
            p1s.prompt_sound_support(&QuirkContext::empty()),
            Support::Inferred(false)
        );
        // home_flag bit 18 reports it where the model rule says no.
        let ctx = QuirkContext::empty().with_home_flag(Some(1 << 18));
        assert_eq!(p1s.prompt_sound_support(&ctx), Support::Reported(true));
        // A present `fun` overrides home_flag, in both directions.
        let ctx = ctx.with_fun(Some("0"));
        assert_eq!(p1s.prompt_sound_support(&ctx), Support::Reported(false));
        let ctx = QuirkContext::empty().with_fun(Some("100"));
        assert_eq!(p1s.prompt_sound_support(&ctx), Support::Reported(true));
        // No model rule: assumed absent until reported.
        assert_eq!(
            p1s.filament_tangle_detect_support(&QuirkContext::empty()),
            Support::Assumed(false)
        );
        let ctx = QuirkContext::empty().with_fun2(Some("10"));
        assert_eq!(p1s.air_purification_support(&ctx), Support::Reported(true));
        assert_eq!(
            p1s.smart_nozzle_blob_detect_support(&ctx),
            Support::Reported(false)
        );
    }

    #[test]
    fn test_pressure_advance_support() {
        let empty = QuirkContext::empty();
        let x1c = PrinterModel::X1C.quirks();
        // The P1S fixture's home_flag (6374672) has bit 16 set.
        let p1s_home_flag = QuirkContext::empty().with_home_flag(Some(6_374_672));

        // Flow dynamics calibration: nothing reported is BambuStudio's `false` initializer.
        assert_eq!(x1c.pa_calibration_support(&empty), Support::Assumed(false));
        assert_eq!(
            x1c.pa_calibration_support(&p1s_home_flag),
            Support::Reported(true)
        );
        // `fun` bit 7 overrides home_flag bit 16.
        let ctx = p1s_home_flag.with_fun(Some("0"));
        assert_eq!(x1c.pa_calibration_support(&ctx), Support::Reported(false));
        let ctx = QuirkContext::empty().with_fun(Some("80"));
        assert_eq!(x1c.pa_calibration_support(&ctx), Support::Reported(true));
        // P1P and P1S ignore both bits, as BambuStudio does for `series_p1p`.
        for model in [PrinterModel::P1S, PrinterModel::P1P] {
            let quirks = model.quirks();
            assert_eq!(
                quirks.pa_calibration_support(&p1s_home_flag),
                Support::Inferred(false),
                "{model:?}"
            );
            assert_eq!(
                quirks.pa_calibration_support(&ctx),
                Support::Inferred(false),
                "{model:?}"
            );
        }
        // The explicit boolean wins over the bits, and over the P1 rule.
        let explicit = ctx.with_support_flow_calibration(Some(false));
        assert_eq!(
            x1c.pa_calibration_support(&explicit),
            Support::Reported(false)
        );
        let explicit = p1s_home_flag.with_support_flow_calibration(Some(true));
        assert_eq!(
            PrinterModel::P1S.quirks().pa_calibration_support(&explicit),
            Support::Reported(true)
        );

        // Auto: the model's `support_auto_flow_calibration`, once calibration itself is allowed.
        let reported = QuirkContext::empty().with_support_flow_calibration(Some(true));
        for model in [
            PrinterModel::H2S,
            PrinterModel::H2D,
            PrinterModel::H2DPro,
            PrinterModel::H2C,
            PrinterModel::P2S,
            PrinterModel::X2D,
            PrinterModel::A2L,
        ] {
            assert_eq!(
                model.quirks().pa_calibration_auto_support(&reported),
                Support::Inferred(true),
                "{model:?}"
            );
        }
        for model in [
            PrinterModel::X1,
            PrinterModel::X1C,
            PrinterModel::X1E,
            PrinterModel::A1,
            PrinterModel::A1Mini,
            PrinterModel::P1S,
        ] {
            assert_eq!(
                model.quirks().pa_calibration_auto_support(&reported),
                Support::Inferred(false),
                "{model:?}"
            );
        }
        // Calibration denied: its answer, with its provenance, not the model rule's.
        let h2d = PrinterModel::H2D.quirks();
        assert_eq!(
            h2d.pa_calibration_auto_support(&empty),
            Support::Assumed(false)
        );
        assert_eq!(
            PrinterModel::P1S
                .quirks()
                .pa_calibration_auto_support(&p1s_home_flag),
            Support::Inferred(false)
        );

        // PA mode: `fun2` bit 3 only.
        assert_eq!(x1c.pa_mode_support(&empty), Support::Assumed(false));
        let ctx = QuirkContext::empty().with_fun2(Some("8"));
        assert_eq!(x1c.pa_mode_support(&ctx), Support::Reported(true));
        let ctx = QuirkContext::empty().with_fun2(Some("20"));
        assert_eq!(x1c.pa_mode_support(&ctx), Support::Reported(false));

        // Door-open slow-down: `fun2` bit 27 only (0x0800_0000).
        assert_eq!(
            x1c.door_open_check_slow_down_support(&empty),
            Support::Assumed(false)
        );
        let ctx = QuirkContext::empty().with_fun2(Some("8000000"));
        assert_eq!(
            x1c.door_open_check_slow_down_support(&ctx),
            Support::Reported(true)
        );
        let ctx = QuirkContext::empty().with_fun2(Some("0"));
        assert_eq!(
            x1c.door_open_check_slow_down_support(&ctx),
            Support::Reported(false)
        );

        // Non-visual air-print detection: `fun2` bit 32 only (nibble 8), beyond a u32.
        assert_eq!(
            x1c.non_visual_air_print_detect_support(&empty),
            Support::Assumed(false)
        );
        let ctx = QuirkContext::empty().with_fun2(Some("100000000"));
        assert_eq!(
            x1c.non_visual_air_print_detect_support(&ctx),
            Support::Reported(true)
        );
        let ctx = QuirkContext::empty().with_fun2(Some("8000000"));
        assert_eq!(
            x1c.non_visual_air_print_detect_support(&ctx),
            Support::Reported(false)
        );

        // Internal-model reads: `fun2` bit 17 only. `20000` sets bit 17 only.
        assert_eq!(
            x1c.internal_model_read_support(&empty),
            Support::Assumed(false)
        );
        let ctx = QuirkContext::empty().with_fun2(Some("20000"));
        assert_eq!(
            x1c.internal_model_read_support(&ctx),
            Support::Reported(true)
        );
        let ctx = QuirkContext::empty().with_fun2(Some("0"));
        assert_eq!(
            x1c.internal_model_read_support(&ctx),
            Support::Reported(false)
        );

        // K-profile selection: any `cali_version` above -1.
        assert_eq!(
            x1c.k_profile_selection_support(&empty),
            Support::Assumed(false)
        );
        for (version, supported) in [(-1, false), (0, true), (7, true)] {
            let ctx = QuirkContext::empty().with_cali_version(Some(version));
            assert_eq!(
                x1c.k_profile_selection_support(&ctx),
                Support::Reported(supported),
                "cali_version {version}"
            );
        }
    }

    #[test]
    fn test_light_support() {
        let quirks = PrinterModel::X1C.quirks();
        let node = LedNode::Chamber2;
        // Nothing seen: not refused, but not settled.
        assert_eq!(
            quirks.light_support(node, &QuirkContext::empty()),
            Support::Assumed(true)
        );
        // Seen in any frame: settled present, complete or not.
        for complete in [false, true] {
            let ctx = QuirkContext::empty().with_lights(&[LedNode::Chamber, node], complete);
            assert_eq!(quirks.light_support(node, &ctx), Support::Reported(true));
        }
        // Absent from a complete list: settled absent; the listed node is still present.
        let ctx = QuirkContext::empty().with_lights(&[LedNode::Chamber, LedNode::Work], true);
        assert_eq!(quirks.light_support(node, &ctx), Support::Reported(false));
        assert_eq!(
            quirks.light_support(LedNode::Work, &ctx),
            Support::Reported(true)
        );
        // An incremental list naming other nodes never denies.
        let ctx = QuirkContext::empty().with_lights(&[LedNode::Chamber], false);
        assert_eq!(quirks.light_support(node, &ctx), Support::Assumed(true));
    }

    #[test]
    fn test_file_tunnel_support() {
        let empty = QuirkContext::empty();
        // Chamber-image models send no `fun` and never serve the tunnel.
        for model in [
            PrinterModel::P1S,
            PrinterModel::P1P,
            PrinterModel::A1,
            PrinterModel::A1Mini,
            PrinterModel::A2L,
        ] {
            assert_eq!(
                model.quirks().file_tunnel_support(&empty),
                Support::Inferred(false),
                "{model:?}"
            );
        }
        assert_eq!(
            PrinterModel::P2S.quirks().file_tunnel_support(&empty),
            Support::Assumed(true)
        );
        // ha-bambulab's X1-Carbon fixture (`01.09.00.01`): bit 31 set.
        let x1c = QuirkContext::empty().with_fun(Some("11A30F9CFB"));
        assert_eq!(
            PrinterModel::X1C.quirks().file_tunnel_support(&x1c),
            Support::Reported(true)
        );
        // ha-bambulab's A2L fixture: `fun` present, bit 31 clear.
        let a2l = QuirkContext::empty().with_fun(Some("100d122002fbd"));
        assert_eq!(
            PrinterModel::A2L.quirks().file_tunnel_support(&a2l),
            Support::Reported(false)
        );
    }

    #[test]
    fn test_safety_and_storage_setting_support() {
        let empty = QuirkContext::empty();
        // Door-open check: the door sensor is the model floor, fun bit 12 overrides it.
        assert_eq!(
            PrinterModel::H2D.quirks().door_open_check_support(&empty),
            Support::Inferred(true)
        );
        assert_eq!(
            PrinterModel::P1S.quirks().door_open_check_support(&empty),
            Support::Inferred(false)
        );
        let fun_clear = QuirkContext::empty().with_fun(Some("0"));
        assert_eq!(
            PrinterModel::H2D
                .quirks()
                .door_open_check_support(&fun_clear),
            Support::Reported(false)
        );
        // Idle heating protection: fun bit 62 only.
        let fun_62 = QuirkContext::empty().with_fun(Some("4000000000000000"));
        assert_eq!(
            PrinterModel::H2D
                .quirks()
                .idle_heating_protection_support(&fun_62),
            Support::Reported(true)
        );
        assert_eq!(
            PrinterModel::H2D
                .quirks()
                .idle_heating_protection_support(&empty),
            Support::Assumed(false)
        );
        // Store sent files: BambuStudio's per-model profiles.
        for model in [
            PrinterModel::X1,
            PrinterModel::X1C,
            PrinterModel::X2D,
            PrinterModel::P2S,
            PrinterModel::H2S,
            PrinterModel::H2D,
            PrinterModel::H2DPro,
            PrinterModel::H2C,
        ] {
            assert!(model.quirks().supports_store_sent_files(), "{model:?}");
        }
        for model in [
            PrinterModel::X1E,
            PrinterModel::P1S,
            PrinterModel::P1P,
            PrinterModel::A1,
            PrinterModel::A1Mini,
            PrinterModel::A2L,
        ] {
            assert!(!model.quirks().supports_store_sent_files(), "{model:?}");
        }
        // Internal storage: BambuStudio's per-model `support_print_without_sd`, unless `fun2`
        // bit 0 is reported.
        for model in [
            PrinterModel::X1,
            PrinterModel::X1C,
            PrinterModel::X1E,
            PrinterModel::X2D,
            PrinterModel::P2S,
            PrinterModel::P3C,
            PrinterModel::H2S,
            PrinterModel::H2D,
            PrinterModel::H2DPro,
            PrinterModel::H2C,
            PrinterModel::H3C,
        ] {
            assert_eq!(
                model.quirks().internal_storage_support(&empty),
                Support::Inferred(true),
                "{model:?}"
            );
        }
        for model in [
            PrinterModel::P1P,
            PrinterModel::P1S,
            PrinterModel::A1,
            PrinterModel::A1Mini,
            PrinterModel::A2L,
        ] {
            assert_eq!(
                model.quirks().internal_storage_support(&empty),
                Support::Inferred(false),
                "{model:?}"
            );
        }
        assert_eq!(
            PrinterModel::Unknown
                .quirks()
                .internal_storage_support(&empty),
            Support::Assumed(false)
        );
        // The P2S capture's `fun2` `3973` sets bit 0; `2` clears it.
        let p2s = QuirkContext::empty().with_fun2(Some("3973"));
        assert_eq!(
            PrinterModel::P1S.quirks().internal_storage_support(&p2s),
            Support::Reported(true)
        );
        let bit0_clear = QuirkContext::empty().with_fun2(Some("2"));
        assert_eq!(
            PrinterModel::H2D
                .quirks()
                .internal_storage_support(&bit0_clear),
            Support::Reported(false)
        );
        // External storage: no per-model source, so every model is assumed to have it.
        for model in crate::models::supported_models().chain([PrinterModel::Unknown]) {
            assert_eq!(
                model.quirks().external_storage_support(),
                Support::Assumed(true),
                "{model:?}"
            );
        }
    }

    #[test]
    fn test_xcam_module_support() {
        let empty = QuirkContext::empty();
        let h2d = PrinterModel::H2D.quirks();
        let p1s = PrinterModel::P1S.quirks();
        // AI monitoring: xcam.cfg presence is the printer's own answer, else the model rule.
        assert_eq!(
            h2d.xcam_module_support(XcamModule::PrintingMonitor, &empty),
            Support::Inferred(true)
        );
        assert_eq!(
            p1s.xcam_module_support(XcamModule::PrintingMonitor, &empty),
            Support::Inferred(false)
        );
        let with_cfg = QuirkContext::empty().with_xcam_cfg(Some(0));
        assert_eq!(
            p1s.xcam_module_support(XcamModule::PrintingMonitor, &with_cfg),
            Support::Reported(true)
        );
        // Per-detector bits: fun 42-45, fun2 2/13/14.
        let fun = QuirkContext::empty()
            .with_fun(Some("40000000000"))
            .with_fun2(Some("4004"));
        assert_eq!(
            h2d.xcam_module_support(XcamModule::SpaghettiDetector, &fun),
            Support::Reported(true)
        );
        assert_eq!(
            h2d.xcam_module_support(XcamModule::PileupDetector, &fun),
            Support::Reported(false)
        );
        assert_eq!(
            h2d.xcam_module_support(XcamModule::PlateOffsetSwitch, &fun),
            Support::Reported(true)
        );
        assert_eq!(
            h2d.xcam_module_support(XcamModule::ModelMovementCheck, &fun),
            Support::Reported(true)
        );
        assert_eq!(
            h2d.xcam_module_support(XcamModule::FodCheck, &empty),
            Support::Assumed(false)
        );
        // First-layer inspection: X1 family only.
        assert_eq!(
            PrinterModel::X1E
                .quirks()
                .xcam_module_support(XcamModule::FirstLayerInspector, &empty),
            Support::Inferred(true)
        );
        assert_eq!(
            h2d.xcam_module_support(XcamModule::FirstLayerInspector, &empty),
            Support::Inferred(false)
        );
        // X1C's plate marker detection shares the 01.01.01.00 gate.
        let old = QuirkContext::empty().with_firmware(Some("01.00.00.00"));
        assert_eq!(
            PrinterModel::X1C
                .quirks()
                .xcam_module_support(XcamModule::BuildplateMarkerDetector, &old),
            Support::Inferred(false)
        );
    }

    #[test]
    fn test_print_options_firmware_gate_is_x1_only() {
        let x1c = PrinterModel::X1C.quirks();
        assert_eq!(
            x1c.auto_recovery_support(&QuirkContext::empty()),
            Support::Assumed(true)
        );
        let old = QuirkContext::empty().with_firmware(Some("01.00.00.00"));
        assert_eq!(x1c.filament_backup_support(&old), Support::Inferred(false));
        assert_eq!(
            PrinterModel::X1.quirks().auto_recovery_support(&old),
            Support::Inferred(false)
        );
        assert_eq!(
            PrinterModel::X1E.quirks().auto_recovery_support(&old),
            Support::Inferred(true)
        );
    }

    #[test]
    fn test_max_extrude_feedrate_per_model() {
        // `machine_max_speed_e`, first element, in mm/s times 60: 50 for the H2D, H2D Pro
        // and H2C profiles, 30 for every other model and the fallback row.
        for model in [PrinterModel::H2D, PrinterModel::H2DPro, PrinterModel::H2C] {
            assert_eq!(model.quirks().max_extrude_feedrate(), 3000, "{model:?}");
        }
        for model in [
            PrinterModel::A1,
            PrinterModel::A1Mini,
            PrinterModel::A2L,
            PrinterModel::P1P,
            PrinterModel::P1S,
            PrinterModel::P2S,
            PrinterModel::X1,
            PrinterModel::X1C,
            PrinterModel::X1E,
            PrinterModel::X2D,
            PrinterModel::H2S,
            PrinterModel::H3C,
            PrinterModel::P3C,
            PrinterModel::Unknown,
        ] {
            assert_eq!(model.quirks().max_extrude_feedrate(), 1800, "{model:?}");
        }
    }

    #[test]
    fn test_only_the_p1_and_a1_families_omit_fun() {
        for model in crate::models::supported_models().chain([PrinterModel::Unknown]) {
            let omits = matches!(
                model,
                PrinterModel::P1P | PrinterModel::P1S | PrinterModel::A1 | PrinterModel::A1Mini
            );
            assert_eq!(model.quirks().omits_fun(), omits, "{model:?}");
        }
    }

    #[test]
    fn test_a1_quirks() {
        let q = PrinterModel::A1.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 30000);
        assert_eq!(q.max_feedrate(Axis::Y), 30000);
        assert_eq!(q.max_feedrate(Axis::Z), 1800);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert!(q.uses_plaintext_ftps_data_channel());
        assert!(!q.requires_ftps_tls_1_2());
        assert_eq!(q.door_sensor(), DoorSensor::None);
        assert_eq!(q.camera_protocol(), CameraProtocol::BinaryJpeg);
        assert!(!q.has_chamber_temperature_sensor());
        assert_eq!(q.chamber_heater_temp_max(), None);
        assert_eq!(q.physical_nozzle_count(), 1);
        assert!(!q.supports_nozzle_offset_calibration());
        assert!(!q.is_bed_on_z());
        assert!(!q.requires_wallclock_rtsp_timestamps());
        assert!(!q.has_auxiliary2_fan());
        assert!(!q.has_auxiliary_fan());
        assert!(!q.has_chamber_exhaust_fan());
        assert_eq!(q.build_volume().z, 256.0);
        assert_eq!(q.nozzle_temp_max(), 300);
        assert_eq!(q.bed_temp_max(None), 100);
        assert!(!q.supports_airduct_mode());
        assert!(
            q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(!q.has_buzzer());
    }

    #[test]
    fn test_a2l_quirks() {
        let q = PrinterModel::A2L.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 30000);
        assert_eq!(q.max_feedrate(Axis::Y), 30000);
        assert_eq!(q.max_feedrate(Axis::Z), 1800);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert!(!q.uses_plaintext_ftps_data_channel());
        assert!(!q.requires_ftps_tls_1_2());
        assert_eq!(q.door_sensor(), DoorSensor::None);
        assert_eq!(q.camera_protocol(), CameraProtocol::BinaryJpeg);
        assert!(!q.has_chamber_temperature_sensor());
        assert_eq!(q.chamber_heater_temp_max(), None);
        assert_eq!(q.physical_nozzle_count(), 1);
        assert!(!q.supports_nozzle_offset_calibration());
        assert!(!q.is_bed_on_z());
        assert_eq!(q.build_volume().z, 325.0);
        assert!(q.relative_move_gcode(Axis::Z, 330.0, 3000).is_none());
        assert!(q.relative_move_gcode(Axis::Z, 300.0, 3000).is_some());
        assert_eq!(q.nozzle_temp_max(), 300);
        assert_eq!(q.bed_temp_max(None), 80);
        assert!(!q.has_auxiliary_fan());
        assert!(!q.has_chamber_exhaust_fan());
        assert!(!q.supports_airduct_mode());
        assert!(
            q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(!q.has_buzzer());
    }

    #[test]
    fn test_a1_mini_quirks() {
        let q = PrinterModel::A1Mini.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 30000);
        assert_eq!(q.max_feedrate(Axis::Y), 30000);
        assert_eq!(q.max_feedrate(Axis::Z), 1800);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert!(q.uses_plaintext_ftps_data_channel());
        assert!(!q.requires_ftps_tls_1_2());
        assert_eq!(q.door_sensor(), DoorSensor::None);
        assert_eq!(q.camera_protocol(), CameraProtocol::BinaryJpeg);
        assert!(!q.has_chamber_temperature_sensor());
        assert_eq!(q.chamber_heater_temp_max(), None);
        assert_eq!(q.physical_nozzle_count(), 1);
        assert!(!q.supports_nozzle_offset_calibration());
        assert!(!q.is_bed_on_z());
        assert_eq!(q.build_volume().z, 180.0);
        assert!(q.relative_move_gcode(Axis::Z, 200.0, 3000).is_none());
        assert!(q.relative_move_gcode(Axis::Z, 150.0, 3000).is_some());
        assert_eq!(q.nozzle_temp_max(), 300);
        assert_eq!(q.bed_temp_max(None), 80);
        assert!(!q.has_auxiliary_fan());
        assert!(!q.has_chamber_exhaust_fan());
        assert!(!q.supports_airduct_mode());
        assert!(
            q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(!q.has_buzzer());
    }

    #[test]
    fn test_p1_quirks() {
        for model in [PrinterModel::P1P, PrinterModel::P1S] {
            let q = model.quirks();
            assert_eq!(q.max_feedrate(Axis::X), 30000);
            assert_eq!(q.max_feedrate(Axis::Y), 30000);
            assert_eq!(q.max_feedrate(Axis::Z), 1200);
            assert_eq!(q.jog_feedrate(Axis::X), 3000);
            assert_eq!(q.jog_feedrate(Axis::Y), 3000);
            assert_eq!(q.jog_feedrate(Axis::Z), 900);
            assert!(!q.uses_plaintext_ftps_data_channel());
            assert!(!q.requires_ftps_tls_1_2());
            assert_eq!(q.door_sensor(), DoorSensor::None);
            assert_eq!(q.camera_protocol(), CameraProtocol::BinaryJpeg);
            assert!(!q.has_chamber_temperature_sensor());
            assert_eq!(q.chamber_heater_temp_max(), None);
            assert_eq!(q.physical_nozzle_count(), 1);
            assert!(!q.supports_nozzle_offset_calibration());
            assert!(q.is_bed_on_z());
            assert!(!q.requires_wallclock_rtsp_timestamps());
            assert!(!q.has_auxiliary2_fan());
            assert_eq!(q.has_auxiliary_fan(), model == PrinterModel::P1S);
            assert!(!q.has_chamber_exhaust_fan());
            assert_eq!(q.build_volume().z, 256.0);
            assert_eq!(q.nozzle_temp_max(), 300);
            assert_eq!(q.bed_temp_max(None), 100);
            assert!(!q.supports_airduct_mode());
            assert!(
                !q.prompt_sound_support(&QuirkContext::empty())
                    .is_supported()
            );
            assert!(!q.has_buzzer());
        }
    }

    #[test]
    fn test_p2s_quirks() {
        let q = PrinterModel::P2S.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 60000);
        assert_eq!(q.max_feedrate(Axis::Y), 60000);
        assert_eq!(q.max_feedrate(Axis::Z), 1200);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert!(!q.uses_plaintext_ftps_data_channel());
        assert!(q.requires_ftps_tls_1_2());
        assert_eq!(q.door_sensor(), DoorSensor::Stat);
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert!(q.has_chamber_temperature_sensor());
        assert_eq!(q.chamber_heater_temp_max(), None);
        assert_eq!(q.physical_nozzle_count(), 1);
        assert!(!q.supports_nozzle_offset_calibration());
        assert!(q.is_bed_on_z());
        assert!(q.requires_wallclock_rtsp_timestamps());
        assert!(q.has_auxiliary2_fan());
        assert!(q.has_auxiliary_fan());
        assert!(!q.has_chamber_exhaust_fan());
        assert_eq!(q.build_volume().z, 256.0);
        assert_eq!(q.nozzle_temp_max(), 300);
        assert_eq!(q.bed_temp_max(None), 110);
        assert!(q.supports_airduct_mode());
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(!q.has_buzzer());
    }

    #[test]
    fn test_x1c_quirks() {
        let q = PrinterModel::X1C.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 30000);
        assert_eq!(q.max_feedrate(Axis::Y), 30000);
        assert_eq!(q.max_feedrate(Axis::Z), 1200);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert!(!q.uses_plaintext_ftps_data_channel());
        assert!(!q.requires_ftps_tls_1_2());
        assert_eq!(q.door_sensor(), DoorSensor::HomeFlag);
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert!(q.has_chamber_temperature_sensor());
        assert_eq!(q.chamber_heater_temp_max(), None);
        assert_eq!(q.physical_nozzle_count(), 1);
        assert!(!q.supports_nozzle_offset_calibration());
        assert!(q.is_bed_on_z());
        assert!(!q.requires_wallclock_rtsp_timestamps());
        assert!(!q.has_auxiliary2_fan());
        assert!(q.has_auxiliary_fan());
        assert!(!q.has_chamber_exhaust_fan());
        assert_eq!(q.build_volume().z, 256.0);
        assert_eq!(q.nozzle_temp_max(), 300);
        assert_eq!(q.bed_temp_max(Some(true)), 110);
        assert_eq!(q.bed_temp_max(Some(false)), 120);
        assert_eq!(q.bed_temp_max(None), 110);
        assert!(!q.supports_airduct_mode());
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(!q.has_buzzer());
    }

    #[test]
    fn test_x1_quirks_match_x1c_except_aux_fan() {
        let x1 = PrinterModel::X1.quirks();
        let x1c = PrinterModel::X1C.quirks();
        assert!(!x1.has_auxiliary_fan());
        assert_eq!(x1.nozzle_temp_max(), x1c.nozzle_temp_max());
        for mains in [Some(true), Some(false), None] {
            assert_eq!(x1.bed_temp_max(mains), x1c.bed_temp_max(mains));
        }
        assert_eq!(x1.build_volume().z, x1c.build_volume().z);
        assert_eq!(x1.camera_protocol(), x1c.camera_protocol());
        assert_eq!(x1.chamber_heater_temp_max(), None);
        assert_eq!(x1.physical_nozzle_count(), 1);
        assert!(x1.is_bed_on_z());
        assert_eq!(x1.door_sensor(), DoorSensor::HomeFlag);
    }

    #[test]
    fn test_x1e_quirks() {
        let q = PrinterModel::X1E.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 30000);
        assert_eq!(q.max_feedrate(Axis::Y), 30000);
        assert_eq!(q.max_feedrate(Axis::Z), 1200);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert!(!q.uses_plaintext_ftps_data_channel());
        assert!(!q.requires_ftps_tls_1_2());
        assert_eq!(q.door_sensor(), DoorSensor::HomeFlag);
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert!(q.has_chamber_temperature_sensor());
        assert_eq!(q.chamber_heater_temp_max(), Some(60));
        assert_eq!(q.physical_nozzle_count(), 1);
        assert!(!q.supports_nozzle_offset_calibration());
        assert!(q.is_bed_on_z());
        assert_eq!(q.build_volume().z, 256.0);
        assert_eq!(q.nozzle_temp_max(), 320);
        assert_eq!(q.bed_temp_max(None), 110);
        assert!(q.has_auxiliary_fan());
        assert!(!q.has_chamber_exhaust_fan());
        assert!(!q.supports_airduct_mode());
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(!q.has_buzzer());
    }

    #[test]
    fn test_x2d_quirks() {
        let q = PrinterModel::X2D.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 60000);
        assert_eq!(q.max_feedrate(Axis::Y), 60000);
        assert_eq!(q.max_feedrate(Axis::Z), 1200);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert!(!q.uses_plaintext_ftps_data_channel());
        assert!(q.requires_ftps_tls_1_2());
        assert_eq!(q.door_sensor(), DoorSensor::Stat);
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert!(q.has_chamber_temperature_sensor());
        assert_eq!(q.chamber_heater_temp_max(), Some(65));
        assert_eq!(q.physical_nozzle_count(), 2);
        assert!(q.supports_nozzle_offset_calibration());
        assert!(q.is_bed_on_z());
        assert!(q.has_auxiliary2_fan());
        assert!(q.has_auxiliary_fan());
        assert!(q.has_chamber_exhaust_fan());
        assert_eq!(q.build_volume().z, 256.0);
        assert_eq!(q.nozzle_temp_max(), 300);
        assert_eq!(q.bed_temp_max(None), 120);
        assert!(q.supports_airduct_mode());
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(!q.has_buzzer());
    }

    #[test]
    fn test_h2s_quirks() {
        let q = PrinterModel::H2S.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 60000);
        assert_eq!(q.max_feedrate(Axis::Y), 60000);
        assert_eq!(q.max_feedrate(Axis::Z), 1800);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert!(!q.uses_plaintext_ftps_data_channel());
        assert!(!q.requires_ftps_tls_1_2());
        assert_eq!(q.door_sensor(), DoorSensor::Stat);
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert!(q.has_chamber_temperature_sensor());
        assert_eq!(q.chamber_heater_temp_max(), Some(65));
        assert_eq!(q.physical_nozzle_count(), 1);
        assert!(!q.supports_nozzle_offset_calibration());
        assert!(q.is_bed_on_z());
        assert_eq!(q.build_volume().z, 340.0);
        assert_eq!(q.nozzle_temp_max(), 350);
        assert_eq!(q.bed_temp_max(None), 120);
        assert!(q.has_auxiliary_fan());
        assert!(q.has_chamber_exhaust_fan());
        assert!(q.supports_airduct_mode());
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(q.has_buzzer());
    }

    #[test]
    fn test_h2d_quirks() {
        let q = PrinterModel::H2D.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 60000);
        assert_eq!(q.max_feedrate(Axis::Y), 60000);
        assert_eq!(q.max_feedrate(Axis::Z), 1800);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert_eq!(q.chamber_heater_temp_max(), Some(65));
        assert_eq!(q.physical_nozzle_count(), 2);
        assert!(q.supports_nozzle_offset_calibration());
        assert!(q.is_bed_on_z());
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert_eq!(q.build_volume().z, 325.0);
        assert_eq!(q.nozzle_temp_max(), 350);
        assert_eq!(q.bed_temp_max(None), 120);
        assert!(q.has_auxiliary_fan());
        assert!(q.has_chamber_exhaust_fan());
        assert!(q.supports_airduct_mode());
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(q.has_buzzer());
    }

    #[test]
    fn test_h2d_pro_quirks() {
        let q = PrinterModel::H2DPro.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 60000);
        assert_eq!(q.max_feedrate(Axis::Y), 60000);
        assert_eq!(q.max_feedrate(Axis::Z), 1800);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert_eq!(q.chamber_heater_temp_max(), Some(65));
        assert_eq!(q.physical_nozzle_count(), 2);
        assert!(q.supports_nozzle_offset_calibration());
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert_eq!(q.build_volume().z, 325.0);
        assert_eq!(q.nozzle_temp_max(), 350);
        assert_eq!(q.bed_temp_max(None), 120);
        assert!(q.has_auxiliary_fan());
        assert!(q.has_chamber_exhaust_fan());
        assert!(q.supports_airduct_mode());
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(q.has_buzzer());
    }

    #[test]
    fn test_h2c_quirks() {
        let q = PrinterModel::H2C.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 60000);
        assert_eq!(q.max_feedrate(Axis::Y), 60000);
        assert_eq!(q.max_feedrate(Axis::Z), 1800);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert_eq!(q.chamber_heater_temp_max(), Some(65));
        assert_eq!(q.physical_nozzle_count(), 7);
        assert!(q.supports_nozzle_offset_calibration());
        assert!(q.is_bed_on_z());
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert_eq!(q.build_volume().z, 325.0);
        assert_eq!(q.nozzle_temp_max(), 350);
        assert_eq!(q.bed_temp_max(None), 120);
        assert!(q.has_auxiliary_fan());
        assert!(q.has_chamber_exhaust_fan());
        assert!(q.supports_airduct_mode());
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(q.has_buzzer());
    }

    #[test]
    fn test_h3c_quirks() {
        let q = PrinterModel::H3C.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 84000);
        assert_eq!(q.max_feedrate(Axis::Y), 84000);
        assert_eq!(q.max_feedrate(Axis::Z), 2100);
        assert_eq!(q.chamber_heater_temp_max(), Some(65));
        assert_eq!(q.physical_nozzle_count(), 9);
        assert_eq!(
            q.nozzle_layout(),
            NozzleLayout::Rack {
                docks: 9,
                fixed_hotend: false
            }
        );
        assert_eq!(q.rack_nozzle_ids(), Some(16..=24));
        assert!(q.supports_nozzle_offset_calibration());
        assert!(q.is_bed_on_z());
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        let v = q.build_volume();
        assert_eq!((v.x, v.y, v.z), (330.0, 320.0, 325.0));
        assert_eq!(q.nozzle_temp_max(), 350);
        assert_eq!(q.bed_temp_max(None), 120);
        assert!(q.has_auxiliary_fan());
        assert!(q.has_auxiliary2_fan());
        assert!(q.has_chamber_exhaust_fan());
        assert!(q.supports_airduct_mode());
        assert!(q.has_chamber_temperature_sensor());
        assert_eq!(q.door_sensor(), DoorSensor::Stat);
        assert!(
            !q.prompt_sound_support(&QuirkContext::empty())
                .is_supported()
        );
        assert!(!q.has_buzzer());
        assert!(q.accepts_sliced_for("N10"));
        assert!(!q.accepts_sliced_for("O1C"));
    }

    #[test]
    fn test_p3c_quirks() {
        let q = PrinterModel::P3C.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 84000);
        assert_eq!(q.max_feedrate(Axis::Z), 2100);
        assert_eq!(q.chamber_heater_temp_max(), None);
        assert!(q.has_chamber_temperature_sensor());
        assert_eq!(q.physical_nozzle_count(), 7);
        assert_eq!(
            q.nozzle_layout(),
            NozzleLayout::Rack {
                docks: 7,
                fixed_hotend: false
            }
        );
        // Derived from the layout, not stated by BambuStudio.
        assert_eq!(q.rack_nozzle_ids(), Some(16..=22));
        assert_eq!(q.external_spool_ids(), 249..=255);
        assert_eq!(q.external_spool_nozzle_id(249), Some(22));
        assert_eq!(q.external_spool_nozzle_id(255), Some(16));
        assert!(!q.is_external_spool_id(248));
        assert!(q.is_valid_nozzle_id(0) && q.is_valid_nozzle_id(22));
        assert!(!q.is_valid_nozzle_id(23));
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        let v = q.build_volume();
        assert_eq!((v.x, v.y, v.z), (256.0, 256.0, 260.0));
        assert_eq!(q.nozzle_temp_max(), 300);
        assert_eq!(q.bed_temp_max(None), 110);
        assert!(q.has_auxiliary_fan());
        assert!(q.has_auxiliary2_fan());
        assert!(q.has_chamber_exhaust_fan());
        assert!(q.supports_airduct_mode());
        assert_eq!(q.door_sensor(), DoorSensor::Stat);
        assert!(!q.has_buzzer());
        assert!(q.accepts_sliced_for("N11"));
        assert!(!q.accepts_sliced_for("N10"));
    }

    #[test]
    fn test_extruder_count_per_model() {
        for (model, expected) in [
            (PrinterModel::P1S, 1),
            (PrinterModel::H2S, 1),
            (PrinterModel::H3C, 1),
            (PrinterModel::P3C, 1),
            (PrinterModel::H2D, 2),
            (PrinterModel::H2DPro, 2),
            (PrinterModel::X2D, 2),
            (PrinterModel::H2C, 2),
        ] {
            assert_eq!(model.quirks().extruder_count(), expected, "{model:?}");
        }
    }

    #[test]
    fn test_is_valid_nozzle_id_per_rack_model() {
        let h2c = PrinterModel::H2C.quirks();
        assert_eq!(h2c.rack_nozzle_ids(), Some(16..=21));
        for id in [0, 16, 21] {
            assert!(h2c.is_valid_nozzle_id(id), "H2C accepts {id}");
        }
        assert!(!h2c.is_valid_nozzle_id(22));

        let h3c = PrinterModel::H3C.quirks();
        for id in [0, 16, 24] {
            assert!(h3c.is_valid_nozzle_id(id), "H3C accepts {id}");
        }
        for id in [1, 15, 25] {
            assert!(!h3c.is_valid_nozzle_id(id), "H3C rejects {id}");
        }

        assert_eq!(PrinterModel::P1S.quirks().rack_nozzle_ids(), None);
    }

    #[test]
    fn test_external_spool_ids_per_model() {
        let h3c = PrinterModel::H3C.quirks();
        assert_eq!(h3c.external_spool_ids(), 247..=255);
        assert!(h3c.is_external_spool_id(247) && h3c.is_external_spool_id(255));
        assert!(!h3c.is_external_spool_id(246));
        let x1c = PrinterModel::X1C.quirks();
        assert_eq!(x1c.external_spool_ids(), 254..=255);
        assert!(!x1c.is_external_spool_id(253) && x1c.is_external_spool_id(254));
        // The H2C's per-hotend inputs are unrecorded: it keeps 254/255.
        assert_eq!(PrinterModel::H2C.quirks().external_spool_ids(), 254..=255);
        assert_eq!(PrinterModel::H2D.quirks().external_spool_ids(), 254..=255);
    }

    #[test]
    fn test_external_spool_input_feeds_rack_nozzle() {
        let h3c = PrinterModel::H3C.quirks();
        assert_eq!(h3c.external_spool_nozzle_id(247), Some(24));
        assert_eq!(h3c.external_spool_nozzle_id(255), Some(16));
        assert_eq!(h3c.external_spool_rack_address(247), Some(8));
        assert_eq!(h3c.external_spool_rack_address(255), Some(0));
        assert_eq!(h3c.external_spool_nozzle_id(246), None);
        assert_eq!(
            PrinterModel::X1C.quirks().external_spool_nozzle_id(255),
            None
        );
        assert_eq!(
            PrinterModel::H2C.quirks().external_spool_nozzle_id(255),
            None
        );
    }

    #[test]
    fn test_external_input_source_builds_mapping2_entry() {
        let h3c = PrinterModel::H3C.quirks();
        let entry = h3c.external_input_source(247).unwrap().to_mapping2_entry();
        assert_eq!((entry.ams_id, entry.slot_id), (247, 0));
        // External inputs stay out of the flat `ams_mapping`.
        assert_eq!(
            h3c.external_input_source(247).unwrap().flat_channel_id(),
            -1
        );
        assert!(h3c.external_input_source(246).is_none());
        assert!(
            PrinterModel::X1C
                .quirks()
                .external_input_source(250)
                .is_none()
        );
    }

    #[test]
    fn test_unknown_fallback_quirks() {
        let q = PrinterModel::Unknown.quirks();
        assert_eq!(q.max_feedrate(Axis::X), 30000);
        assert_eq!(q.max_feedrate(Axis::Y), 30000);
        assert_eq!(q.max_feedrate(Axis::Z), 1200);
        assert_eq!(q.jog_feedrate(Axis::X), 3000);
        assert_eq!(q.jog_feedrate(Axis::Y), 3000);
        assert_eq!(q.jog_feedrate(Axis::Z), 900);
        assert_eq!(q.chamber_heater_temp_max(), None);
        assert_eq!(q.physical_nozzle_count(), 1);
        assert_eq!(q.camera_protocol(), CameraProtocol::Rtsps);
        assert!(q.has_auxiliary_fan());
        assert!(!q.has_chamber_exhaust_fan());

        // The fallback's ceilings must be the floor of the whole family, and must not vary
        // with mains region: a 110V unit used to inherit X1C's 120C bed ceiling, 40C above
        // the entry-level models an unrecognized printer might actually be.
        for mains in [Some(true), Some(false), None] {
            assert_eq!(q.bed_temp_max(mains), 80);
        }
        assert_eq!(q.nozzle_temp_max(), 300);
        assert_eq!(q.build_volume().z, 180.0);
        assert_eq!(q.build_volume().x, 180.0);
        assert_eq!(q.build_volume().y, 180.0);
        assert!(q.validate_gcode("G28 Z", None).is_err());
    }

    // Move-gcode parameterization tests

    /// An in-bounds, non-zero, finite move formats to G-code at the given feedrate.
    ///
    /// Z moves get the M211/reference-mode wrapping; X/Y moves don't.
    #[test]
    fn test_move_gcode_accepted() {
        // (label, axis, distance, feedrate, expected substrings, Z wrapping: Some(true) =
        // wrapped, Some(false) = no M211, None = not checked)
        for (label, axis, distance, feedrate, expected, wrapped) in [
            (
                "z positive",
                Axis::Z,
                10.0,
                3000,
                &["Z10.00", "F3000"][..],
                Some(true),
            ),
            (
                "z negative",
                Axis::Z,
                -5.5,
                1500,
                &["Z-5.50", "F1500"][..],
                None,
            ),
            (
                "z at boundary",
                Axis::Z,
                256.0,
                3000,
                &["Z256.00"][..],
                None,
            ),
            (
                "x positive",
                Axis::X,
                10.0,
                3000,
                &["G0 X10.00", "F3000"][..],
                Some(false),
            ),
        ] {
            let gcode = format_move_gcode(axis, distance, feedrate, 256.0)
                .unwrap_or_else(|| panic!("{label}: refused"));
            for want in expected {
                assert!(gcode.contains(want), "{label}: missing {want}");
            }
            match wrapped {
                Some(true) => {
                    assert!(gcode.starts_with("M211 S\nM211 X1 Y1 Z1\n"), "{label}");
                    assert!(gcode.ends_with("M1002 pop_ref_mode\nM211 R"), "{label}");
                    assert!(gcode.contains("push_ref_mode"), "{label}");
                }
                Some(false) => assert!(
                    !gcode.contains("M211"),
                    "{label}: X/Y moves don't need Z's M211/reference-mode wrapping"
                ),
                None => {}
            }
        }
    }

    /// An out-of-bounds, zero or non-finite move is refused.
    #[test]
    fn test_move_gcode_refused() {
        for (label, axis, distance) in [
            ("z over bound", Axis::Z, 300.0),
            ("z under bound", Axis::Z, -300.0),
            // Regression: NaN failed both the `== 0.0` and `.abs() > z_max` guards,
            // so a malformed G0 ZNaN command would have reached the printer.
            ("z nan", Axis::Z, f32::NAN),
            ("z inf", Axis::Z, f32::INFINITY),
            ("z -inf", Axis::Z, f32::NEG_INFINITY),
            ("z zero", Axis::Z, 0.0),
            ("x over bound", Axis::X, 300.0),
            ("y under bound", Axis::Y, -300.0),
            ("x nan", Axis::X, f32::NAN),
            ("y inf", Axis::Y, f32::INFINITY),
            ("x zero", Axis::X, 0.0),
        ] {
            assert!(
                format_move_gcode(axis, distance, 3000, 256.0).is_none(),
                "{label}"
            );
        }
    }

    #[test]
    fn test_xy_move_via_trait_uses_model_specific_bounds() {
        // A1 Mini's x_max/y_max is 180mm, unlike the 256mm default — confirms the trait method
        // routes through the model's own x_max()/y_max(), not a shared constant.
        let q = PrinterModel::A1Mini.quirks();
        assert!(q.relative_move_gcode(Axis::X, 200.0, 2000).is_none());
        let gcode = q.relative_move_gcode(Axis::X, 100.0, 2000).unwrap();
        assert!(gcode.contains("X100.00"));
    }

    // Homing safety tests

    #[test]
    fn test_unsafe_homing_bed_on_z() {
        let q = PrinterModel::P1P.quirks();
        assert!(q.validate_gcode("G28 Z", None).is_err());
        assert!(q.validate_gcode("g28 x", None).is_err());
        assert!(q.validate_gcode("G28 X Y Z", None).is_err());
        assert!(q.validate_gcode("G28", None).is_ok());
        assert!(q.validate_gcode("G1 Z10", None).is_ok());
        assert!(q.validate_gcode("G280 Z", None).is_ok());
        assert!(q.validate_gcode("", None).is_ok());
        assert!(q.validate_gcode("G28", None).is_ok());
        assert!(q.validate_gcode("G28 z", None).is_err());
    }

    #[test]
    fn test_unsafe_homing_hidden_on_later_line() {
        // Regression: the homing check used to inspect only the first
        // whitespace-split token of the whole string, so an unsafe G28 buried on a
        // later line of a multi-statement payload passed through unchecked.
        let q = PrinterModel::P1P.quirks();
        assert!(q.validate_gcode("M104 S200\nG28 Z", None).is_err());
    }

    #[test]
    fn test_unsafe_homing_glued_axis() {
        // Regression: "G28X" (no whitespace between the command and the axis
        // letter) used to fail the exact "G28" token match and pass through unchecked.
        let q = PrinterModel::P1P.quirks();
        assert!(q.validate_gcode("G28X", None).is_err());
    }

    #[test]
    fn test_unsafe_homing_ignores_trailing_comment() {
        // Regression (issue #55): a bare (all-axis) G28 with a trailing comment mentioning
        // X/Y/Z must not be mistaken for an explicit axis-constrained G28.
        let q = PrinterModel::P1P.quirks();
        assert!(
            q.validate_gcode("G28 ; home XYZ before print", None)
                .is_ok()
        );
        assert!(
            q.validate_gcode("G28 (home XYZ before print)", None)
                .is_ok()
        );
        // A genuine axis-constrained G28 before the comment must still be flagged.
        assert!(q.validate_gcode("G28 Z ; home Z only", None).is_err());
    }

    #[test]
    fn test_unsafe_homing_ignores_non_executable_g28() {
        // Regression (issue #100): the mirror image of #55 — the G28 *match itself* sitting in
        // text that is not executable G-code, either a comment that opened earlier on the line
        // or an M117 display message. The executable G-code on each of these lines is safe (or
        // absent), so none may be rejected.
        let q = PrinterModel::P1P.quirks();
        assert!(q.validate_gcode("; G28 Z", None).is_ok());
        assert!(q.validate_gcode("(G28 Z)", None).is_ok());
        assert!(q.validate_gcode("M400 ; then G28 Z manually", None).is_ok());
        assert!(q.validate_gcode("M117 G28 Z", None).is_ok());
        assert!(q.validate_gcode("  m117 now homing G28 Z", None).is_ok());
        // M1170 is a different command, not M117 with a trailing digit — do not swallow it.
        assert!(q.validate_gcode("M1170 G28 Z", None).is_err());
        // Only the commented line is inert; a real G28 Z on another line still counts.
        assert!(q.validate_gcode("; G28 Z\nG28 Z", None).is_err());
    }

    #[test]
    fn test_a1_homing_always_safe() {
        let q = PrinterModel::A1.quirks();
        assert!(q.validate_gcode("G28 Z", None).is_ok());
        assert!(q.validate_gcode("G28", None).is_ok());
    }

    #[test]
    fn test_filament_weight_edit_models() {
        for model in crate::models::supported_models() {
            let expected = matches!(model, PrinterModel::H3C | PrinterModel::P3C);
            for rfid_spool in [false, true] {
                assert_eq!(
                    model.quirks().supports_filament_weight_edit(rfid_spool),
                    expected,
                    "{model:?}, rfid_spool {rfid_spool}"
                );
            }
        }
    }

    #[test]
    fn test_calibration_mask_matches_p1s_capture() {
        // P1S capture: option 62 (bits 1-5) queued stages for bits 1-3 only. Bits 4 and 5
        // produced nothing while the firmware still acked "success" [REF-MQTT-LIFECYCLE].
        let q = PrinterModel::P1S.quirks();
        assert_eq!(q.supported_calibration().bits(), 0b0000_1110);
        assert_eq!(62 & q.supported_calibration().bits(), 14);
    }

    #[test]
    fn test_calibration_mask_never_includes_internal_bits() {
        // Bits 0 (xcam) and 6 (nozzle clumping) are internal; no model may advertise them.
        for model in [
            PrinterModel::P1S,
            PrinterModel::A1,
            PrinterModel::X1C,
            PrinterModel::Unknown,
        ] {
            let mask = model.quirks().supported_calibration().bits();
            assert_eq!(
                mask & 0b0100_0001,
                0,
                "{model:?} advertises an internal bit"
            );
        }
    }

    #[test]
    fn test_calibration_mask_tracks_nozzle_offset_quirk() {
        // Bit 4 must follow the existing predicate rather than being hardcoded.
        for model in [PrinterModel::P1S, PrinterModel::A1, PrinterModel::X1C] {
            let q = model.quirks();
            assert_eq!(
                q.supported_calibration().bits() & 0b0001_0000 != 0,
                q.supports_nozzle_offset_calibration(),
                "{model:?} bit 4 disagrees with supports_nozzle_offset_calibration()"
            );
        }
    }

    #[test]
    fn test_heatbed_thermal_calibration_defaults_unsupported() {
        // Fail-safe direction: the wire acks success either way, so absent a capture showing a
        // queued stage a model is assumed not to run it.
        assert!(
            !PrinterModel::Unknown
                .quirks()
                .supports_heatbed_thermal_calibration()
        );
        assert!(
            !PrinterModel::P1S
                .quirks()
                .supports_heatbed_thermal_calibration()
        );
    }
}
