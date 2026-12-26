//! Top-level telemetry report envelope (`print` and `device` wire locations).

#[cfg(not(feature = "std"))]
use alloc::boxed::Box;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use super::ams::{AmsStatusReport, VirtualTray};
use super::device::DeviceTelemetry;
use super::diagnostics::{HmsEntry, IpcamTelemetry};
use super::refill::{
    RefillInfo, deserialize_lenient_nullable_vec, deserialize_lenient_opt,
    deserialize_lenient_or_default, deserialize_string_only,
};
use super::stage::PrintStage;
use super::xcam::XcamTelemetry;
use super::{HeaterTemps, bits, unpack_temperature};
use crate::types::control::{LedNode, LightMode, PrintStatus};

/// Chamber/work/heatbed light state entry from the `lights_report` array.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightReport {
    /// Light identifier (e.g. "chamber_light", "work_light").
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub node: Option<String>,
    /// Current state (e.g. "on", "off", "flashing"); see [`is_on`](Self::is_on).
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub mode: Option<String>,
}

impl LightReport {
    /// The fixture this entry reports, or `None` for an absent or unrecognized node.
    #[must_use]
    pub fn led_node(&self) -> Option<LedNode> {
        self.node.as_deref()?.parse().ok()
    }

    /// The fixture's mode, or `None` for an absent or unrecognized mode.
    #[must_use]
    pub fn light_mode(&self) -> Option<LightMode> {
        self.mode.as_deref()?.parse().ok()
    }

    /// Whether the light is lit: `true` for `"on"` and `"flashing"`, `false` for `"off"`,
    /// `None` when the mode is absent or unrecognized.
    #[must_use]
    pub fn is_on(&self) -> Option<bool> {
        match self.mode.as_deref()? {
            "on" | "flashing" => Some(true),
            "off" => Some(false),
            _ => None,
        }
    }
}

/// One scheduled pause in a running job's pause list.
///
/// Wire keys are single letters (`p`/`t`/`i`/`l`), renamed here to something readable. Every
/// field is `Option` per this module's convention even though BambuStudio's parser requires all
/// four and discards the whole schedule if any is missing — bambino keeps what it can parse and
/// lets the caller decide, rather than dropping a pause list because one point is malformed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrintPausePoint {
    /// Percent complete at which this pause occurs.
    #[serde(
        rename = "p",
        default,
        deserialize_with = "super::deserialize_permissive_opt_int"
    )]
    pub progress_percent: Option<i32>,

    /// Remaining print time at this pause, in seconds.
    #[serde(
        rename = "t",
        default,
        deserialize_with = "super::deserialize_permissive_opt_int"
    )]
    pub remaining_time_secs: Option<i32>,

    /// Index of this pause within the job's schedule.
    #[serde(
        rename = "i",
        default,
        deserialize_with = "super::deserialize_permissive_opt_int"
    )]
    pub pause_index: Option<i32>,

    /// Layer number at which this pause occurs.
    #[serde(
        rename = "l",
        default,
        deserialize_with = "super::deserialize_permissive_opt_int"
    )]
    pub layer: Option<i32>,
}

/// The pause schedule for a running job, reported as `print.p_list`.
///
/// Lets a consumer see upcoming pauses (typically scheduled filament swaps) before they happen.
/// Nothing in bambino acts on this — it is surfaced so callers can.
///
/// **Field names and semantics come from BambuStudio's parser
/// (`DevPrintTaskInfo.cpp::parsePauseList`), not from a capture taken here.** The abbreviated
/// wire keys in particular have not been confirmed against a real `push_status` from a printer
/// running a job with scheduled pauses — see issue #139.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrintPauseList {
    /// Total number of pauses scheduled for the job.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub total: Option<i32>,

    /// The scheduled pauses themselves. Absent and empty are distinct on the wire; both mean
    /// "nothing to show" to a caller.
    pub list: Option<Vec<PrintPausePoint>>,
}

impl PrintPauseList {
    /// Returns the next pending pause — the point with the lowest `pause_index`.
    ///
    /// Points with no `pause_index` are skipped rather than treated as index 0, which would make
    /// a malformed entry masquerade as the next pause. Returns `None` when the list is absent,
    /// empty, or entirely unindexed.
    pub fn next_pause(&self) -> Option<&PrintPausePoint> {
        self.list
            .as_ref()?
            .iter()
            .filter(|p| p.pause_index.is_some())
            .min_by_key(|p| p.pause_index)
    }
}

/// Core printer state machine telemetry, containing kinematics, thermal targets, auxiliary fan configurations, and connected AMS arrays.
///
/// Most fields mirror the wire as-is. Where a decoded accessor exists, prefer it over reading the
/// raw field and re-implementing the decode:
///
/// | Instead of the raw field | Use |
/// | :--- | :--- |
/// | `stg_cur`, `stg` | [`current_stage`](Self::current_stage) (gated on `gcode_state` [REF-MQTT-IDLEBUG]), [`stage_queue`](Self::stage_queue) |
/// | `aux` bits 12–13, `home_flag` bits 8–9, `sdcard` | [`sdcard_status`](Self::sdcard_status) |
/// | `gcode_state` | [`print_status`](Self::print_status) |
/// | `home_flag` bit 23, `stat` | [`is_door_open_from_home_flag`](Self::is_door_open_from_home_flag), [`is_door_open_from_stat`](Self::is_door_open_from_stat) |
/// | `home_flag` bit 3 | [`is_220v_power`](Self::is_220v_power) |
/// | `net.conf`, `wifi_signal` | [`is_ethernet_active`](Self::is_ethernet_active), with [`is_ethernet_active_via_wifi_signal`](Self::is_ethernet_active_via_wifi_signal) as the fallback |
/// | `gcode_start_time` | [`gcode_start_time_secs`](Self::gcode_start_time_secs) |
/// | `chamber_temper` (packed) | [`chamber_temperatures`](Self::chamber_temperatures) |
/// | `bed_temper` / `device.bed` | [`TelemetryReport::bed_temperatures`](super::TelemetryReport::bed_temperatures) |
/// | `nozzle_temper` / `device.extruder` | [`TelemetryReport::nozzle_temperatures`](super::TelemetryReport::nozzle_temperatures) |
/// | `*_fan_speed` | [`TelemetryReport::fan_percent`](super::TelemetryReport::fan_percent) |
/// | `device`, `fun`, `fun2` | [`TelemetryReport::device`](super::TelemetryReport::device), [`fun`](super::TelemetryReport::fun), [`fun2_bit`](super::TelemetryReport::fun2_bit) (both wire locations) |
/// | `ipcam.*` toggles | [`IpcamTelemetry::recording`](super::IpcamTelemetry::recording), [`timelapse_enabled`](super::IpcamTelemetry::timelapse_enabled) |
/// | `lights_report[]` | [`LightReport::is_on`], [`LightReport::led_node`], [`LightReport::light_mode`] |
/// | `xcam.cfg`, `xcam.halt_print_sensitivity` | the `XcamTelemetry` detector accessors, [`halt_print_sensitivity_level`](super::XcamTelemetry::halt_print_sensitivity_level) |
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterTelemetry {
    /// High-level execution status of the G-code processor (e.g., "IDLE", "RUNNING", "PAUSE").
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub gcode_state: Option<String>,

    /// Wire command name this frame arrived under (`"push_status"`/`"pushall"` for genuine
    /// telemetry pushes; a command-echo response — e.g. `"extrusion_cali_get"` — shares this
    /// same `print` envelope and can otherwise deserialize as an emptyish telemetry report
    /// [see poll_telemetry's command-echo filter].
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub command: Option<String>,

    /// Path or parent project file currently loaded for execution.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub gcode_file: Option<String>,

    /// User-assigned name of the active print queue task.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub subtask_name: Option<String>,

    /// Hardware-enforced unique 32-bit transaction identifier tracking active jobs.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub subtask_id: Option<String>,

    /// Active layer progress tracker.
    ///
    /// Permissive: bambuddy's `_probe_number` coerces this because "firmware is inconsistent
    /// about whether these arrive as ints or as numeric strings". BambuStudio reads it as a
    /// bare `get<int>()` and does not corroborate the string form, so the permissive binding is
    /// defensive rather than confirmed — it costs nothing and cannot fail a frame.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub layer_num: Option<i32>,

    /// Total layers within the sliced print pipeline.
    /// Wire sends as `total_layer_num`; `total_layers` accepted for compatibility.
    ///
    /// Permissive on the same single-source basis as `layer_num`.
    #[serde(
        alias = "total_layer_num",
        default,
        deserialize_with = "super::deserialize_permissive_opt_int"
    )]
    pub total_layers: Option<i32>,

    /// Estimated remaining print duration, in **minutes**.
    ///
    /// The wire unit is minutes, not seconds — BambuStudio multiplies by 60 on both parse arms
    /// to reach its own seconds-based `mc_left_time` (`DeviceManager.cpp`), and
    /// bambuddy does the same (`notification_service.py`, "in minutes, convert to
    /// seconds"). Callers wanting seconds must multiply.
    ///
    /// Permissive: BambuStudio branches on `is_string()` here, so the quoted form is real.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub mc_remaining_time: Option<i32>,

    /// Active speed profile level (1=Silent, 2=Standard, 3=Sport, 4=Ludicrous).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub spd_lvl: Option<u8>,

    /// Speed magnitude as a percentage of the nominal feedrate.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub spd_mag: Option<u16>,

    /// Motion controller progress percentage (0–100).
    ///
    /// Permissive: BambuStudio branches on `is_string()` (`DeviceManager.cpp`) and
    /// bambuddy coerces via `float()`/`_probe_number`, so the quoted form is confirmed.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub mc_percent: Option<i32>,

    /// Print sub-stage identifier tracking granular execution phases within the active print stage.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub mc_print_sub_stage: Option<i32>,

    /// Motion controller print stage.
    ///
    /// Captures show the quoted form (`"2"`), but BambuStudio parses both an `is_string()` and
    /// an `is_number()` arm, so a bare number must not fail the frame. A numeric wire value is
    /// normalized to its decimal text.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub mc_print_stage: Option<String>,

    /// Kinematics flag field tracking homing states, networking interfaces, and door nodes.
    ///
    /// Transmitted as a signed 32-bit int on the wire [REF-HOMEFLAG]; bit 31 set produces a
    /// negative JSON number that a bare `u32` target rejects, failing the whole telemetry
    /// message's deserialize. Masked into `u32` via `deserialize_permissive_opt_flags`.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_flags")]
    pub home_flag: Option<u32>,

    /// State field used in newer enclosed printer lines to track sensors (e.g., door status hex strings).
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub stat: Option<String>,

    /// Stage currently executing, drawn from the same ID space as [`Self::stg`].
    ///
    /// Reads `0` ("printing") while genuinely idle on A1/P1 firmware [REF-MQTT-IDLEBUG], so the
    /// stage accessor gates it on `gcode_state` for every model rather than per-model quirk.
    ///
    /// Emitted in incremental pushes, so it is usable for real-time stage tracking subject to
    /// the [REF-MQTT-IDLEBUG] `gcode_state` gate — A1/P1 firmware reports `0` ("printing") while
    /// genuinely idle, so the value means nothing unless `gcode_state` is `RUNNING` or `PAUSE`.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub stg_cur: Option<i32>,

    /// Active error code register, packed as a 32-bit integer [REF-DIAG-HMS].
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub print_error: Option<u32>,

    /// Active hardware fault and diagnostic alert entries [REF-DIAG-HMS].
    #[serde(default)]
    pub hms: Option<Vec<HmsEntry>>,

    /// Top-level MicroSD presence flag, sent as a bool, an integer or a string such as `"HAS_SDCARD_NORMAL"`.
    ///
    /// `None` when this frame doesn't carry it — distinct from `Some(false)`, "no card". It
    /// cannot report a degraded card; prefer [`sdcard_status`](Self::sdcard_status), which reads
    /// the richer bit fields first.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_bool")]
    pub sdcard: Option<bool>,

    /// Raw wireless network reception scale returned as a formatted string (e.g. "-52dBm").
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub wifi_signal: Option<String>,

    /// Network interface state, nested as `print.net` on the wire.
    #[serde(default)]
    pub net: Option<NetInfo>,

    /// On-board part cooling fan speed (represented as discrete steps 0 to 15) [REF-CLIM-FANS].
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub cooling_fan_speed: Option<String>,

    /// On-board auxiliary fan speed (represented as discrete steps 0 to 15).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub big_fan1_speed: Option<String>,

    /// On-board filtration or chamber exhaust fan speed (represented as discrete steps 0 to 15).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub big_fan2_speed: Option<String>,

    /// On-board toolhead heatbreak fan speed (represented as discrete steps 0 to 15).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub heatbreak_fan_speed: Option<String>,

    /// Hotend target temperature register.
    ///
    /// Wire sends both integers and floats depending on model. Never composite-packed —
    /// unlike `chamber_temper`, no unpacking is needed here.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_f64")]
    pub nozzle_target_temper: Option<f64>,

    /// Hotend actual temperature register.
    ///
    /// Wire sends both integers and floats depending on model [REF-THER-DECODE]. A value that
    /// can't be read is [`WireTemp::Unreadable`](super::WireTemp::Unreadable), not `None`: the
    /// cold-extrusion check refuses on it.
    #[serde(default, deserialize_with = "super::loose::deserialize_opt_wire_temp")]
    pub nozzle_temper: Option<super::WireTemp>,

    /// Heated build-plate temperature register (actual value; never composite-packed).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_f64")]
    pub bed_temper: Option<f64>,

    /// Bed target temperature, sent alongside `bed_temper` (old-gen models; never composite-packed).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_f64")]
    pub bed_target_temper: Option<f64>,

    /// Active chamber heater or sensor telemetry (actual, target, or composite packed).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_f64")]
    pub chamber_temper: Option<f64>,

    /// Camera and recording telemetry. Nested as `print.ipcam` on the wire.
    pub ipcam: Option<Box<IpcamTelemetry>>,

    /// AI detection settings (spaghetti detection, first-layer inspection, etc.).
    ///
    /// Appears to be pushall-only — no incremental `msg: 1` frame in this repo's captures
    /// carries it. Prefer [`crate::client::Telemetry::xcam`], which caches and merges it.
    pub xcam: Option<Box<XcamTelemetry>>,

    /// AMS expansion bus status container [REF-AMS-DECODE].
    pub ams: Option<Box<AmsStatusReport>>,

    /// Schedule of pauses the firmware plans for the running job. Nested as `print.p_list`.
    ///
    /// Present only while a job with scheduled pauses (e.g. filament swaps) is loaded; absent
    /// otherwise, which is not an error.
    pub p_list: Option<PrintPauseList>,

    /// Combined AMS state bitmask (lower 8 bits = sub status, bits 8–15 = main status).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub ams_status: Option<i32>,

    /// Slicer-mapped material assignment channels configured during print dispatch [REF-AMS-MAP].
    ///
    /// Raw wire values. A print started on the printer's screen names an AMS-HT tray here as
    /// `ams_id * 4` (`512` for unit `128`), not the `128..=135` a dispatched flat mapping uses
    /// (bambuddy `ams_ht_from_flat_mapping`, `tray_ids.py`; single-source).
    #[serde(default, deserialize_with = "deserialize_lenient_or_default")]
    pub ams_mapping: Vec<i32>,

    /// Virtual/external spool holder state on single-nozzle platforms (P1S, P1P, A1, X1C, H2S).
    /// Dual-nozzle IDEX platforms (H2D, H2D Pro, X2D) report `vir_slot` instead [REF-AMS-DECODE].
    pub vt_tray: Option<Box<VirtualTray>>,

    /// IDEX external spool holder array. Each entry uses the same schema as `VirtualTray`.
    #[serde(default)]
    pub vir_slot: Option<Vec<VirtualTray>>,

    /// The AMS refill groups (`print.RefillInfo`), on firmware whose `fun2` bit 25 is set.
    ///
    /// A push carrying the key replaces the whole list. Single-source (BambuStudio); the only
    /// capture is an empty array from an H3C and a P3C. Prefer [`crate::client::Telemetry::refill_info`], which caches it.
    #[serde(rename = "RefillInfo", default)]
    pub refill_info: Option<Box<RefillInfo>>,

    /// Device sub-object nested inside pushall `print` envelope on H2/P2/X2 models.
    /// Contains CTC, nozzle, and airduct telemetry for enclosed printers.
    pub device: Option<Box<DeviceTelemetry>>,

    /// Developer LAN Mode bitmask field (hex string) nested inside `print` [REF-MQTT-ENV §3.2.1].
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub fun: Option<String>,

    /// Second capability bitfield (hex string), distinct from [`fun`](Self::fun).
    ///
    /// Carries the printer's own firmware capability flags — most importantly bit 5,
    /// remote-dry support. Read via [`fun2_bit`](super::TelemetryReport::fun2_bit) rather than directly:
    /// BambuStudio notes this string "may have infinite length" (`DeviceManager.cpp`) and
    /// reads it with a no-border bit extractor, so it must not be parsed into a fixed-width
    /// integer the way `fun` is.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub fun2: Option<String>,

    /// Print source identifier (e.g. `"cloud"`, `"local"`, `"idle"`).
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub print_type: Option<String>,

    /// Chamber/work/heatbed light states array.
    #[serde(default)]
    pub lights_report: Option<Vec<LightReport>>,

    /// File download progress percentage (sent as string).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub gcode_file_prepare_percent: Option<String>,

    /// Legacy main-extruder filament sensor state -- **not** a boolean, and not
    /// per-extruder.
    ///
    /// BambuStudio assigns this value unmodified to `MAIN_EXTRUDER_ID` only
    /// (`DeviceManager.cpp`, `parse_json`) and never bitmask-decodes it, so no
    /// interpretation beyond "non-zero means the main extruder reports filament" is
    /// confirmed. Dual-nozzle hardware (H2S/P2S/X2D-class) is observed sending values
    /// above 1 (`2` and `3` in captured telemetry), so a `== 1` comparison misreads
    /// those models.
    ///
    /// For per-extruder filament state on dual-nozzle models, read
    /// [`ExtruderCollection`](super::device::ExtruderCollection) /
    /// [`ExtruderInfo`](super::device::ExtruderInfo) instead, which model the V2
    /// per-extruder `info` bit field BambuStudio actually uses for the deputy extruder
    /// (`DevExtruderSystem.cpp`, `ExtderSystemParser::ParseV2_0`).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub hw_switch_state: Option<i32>,

    /// Skipped object IDs during selective printing.
    ///
    /// A P1S sends this only in full status reports, so `None` means "not in this frame", not
    /// "nothing skipped". Keep the last list seen until the job changes.
    #[serde(default, deserialize_with = "deserialize_lenient_nullable_vec")]
    pub s_obj: Option<Vec<i32>>,

    /// Legacy single-nozzle type string (pre-IDEX models).
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub nozzle_type: Option<String>,

    /// Legacy single-nozzle diameter string (pre-IDEX models).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub nozzle_diameter: Option<String>,

    /// Fan gear composite bitmask.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub fan_gear: Option<u32>,

    /// G-code action state (H2/X2 models).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub print_gcode_action: Option<i32>,

    /// Real action state (H2/X2 models).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub print_real_action: Option<i32>,

    /// Cloud task identifier.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub task_id: Option<String>,

    /// Cloud job identifier.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub job_id: Option<String>,

    /// Job attribute bitmask; bits 4-7 are the job state that decides whether a remote resume is allowed.
    ///
    /// BambuStudio reads only those bits (`jobState_`, `DeviceManager.cpp`) and refuses to resume
    /// a job whose state is above `1`, such as a laser job (`check_resume_condition`). The
    /// resuming methods of `PrinterClient` refuse it too, for instance
    /// [`resume_print`](crate::client::PrinterClient::resume_print). The other bits are
    /// unrecorded.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_flags")]
    pub job_attr: Option<u32>,

    /// Alternative remaining time field (minutes).
    ///
    /// Prefer [`mc_remaining_time`](Self::mc_remaining_time): it is the field BambuStudio reads
    /// for the ETA (`DeviceManager.cpp`) and the one `PrinterClient::print_progress`
    /// tracks. This one is kept for completeness; nothing in either upstream client prefers it.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub remain_time: Option<i32>,

    /// Hex config bitmask string of user-facing printer settings [REF-MQTT-TELEMETRY].
    ///
    /// Bit 18 is AMS Filament Backup (auto-refill), confirmed against both upstreams:
    /// BambuStudio decodes it as `SetAutoRefillEnabled(get_flag_bits(cfg, 18))`
    /// (`DeviceManager.cpp`, the `/*cfg*/` block), and `DevFilaSystem::CanShowFilamentBackup()`
    /// gates the "Filament Backup" UI on that same `IsAutoRefillEnabled()` — the auto-refill
    /// flag and the feature's user-facing name are the same thing. bambuddy reads the identical
    /// position in `parse_ams_filament_backup_from_cfg` (`services/bambu_mqtt.py`).
    ///
    /// P1P, P1S, A1 and A1 Mini omit `cfg` entirely, so absent is not "off" — hence `Option`.
    /// Those families carry Filament Backup in [`home_flag`](Self::home_flag) bit 10 instead
    /// (BambuStudio's `parse_home_flag`; bambuddy #3259).
    ///
    /// For decoded settings, use the getters on `PrinterClient` (`prompt_sound_enabled`,
    /// `filament_backup_enabled`, `door_open_check`, ...): they prefer `cfg`, fall back to
    /// `home_flag`, and cache across frames, since one frame can't tell `cfg` absent from
    /// unsent.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub cfg: Option<String>,

    /// Auxiliary state hex string, sent only by firmware using BambuStudio's "np" payload format.
    ///
    /// Its *presence* is one quarter of BambuStudio's `check_enable_np` probe
    /// (`DeviceManager.cpp`) — see [`Self::reports_np_format`]. BambuStudio reads it
    /// as a string (`DeviceManager.cpp`).
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub aux: Option<String>,

    /// Third capability bitfield.
    ///
    /// Bit 9 is BambuStudio's `is_enable_ams_np`, the AMS-side "np" flag
    /// (`DeviceManager.cpp`), read alongside the `cfg`/`fun`/`aux`/`stat` probe — see
    /// [`Self::reports_np_format`]. Bit 3 is editing filament settings during a print, see
    /// `Capabilities::filament_setting_while_printing_support`. Bit 20 is timelapse memory, see
    /// `Capabilities::timelapse_memory_support`. Masked into `u32` like
    /// [`home_flag`](Self::home_flag).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_flags")]
    pub flag3: Option<u32>,

    /// Stage queue for the run in progress — the stages still to execute, emptied to `[]` at
    /// `FINISH`.
    ///
    /// Emitted in incremental (`msg: 1`) pushes, not only in `pushall` — see [REF-MQTT-IDLEBUG],
    /// which corrects an earlier claim to the contrary. For a standalone `calibration` command
    /// the queue tracks the option bitmask: bed-leveling alone gives `[14, 1]`, bed-leveling
    /// plus vibration compensation gives `[14, 1, 3]` (P1S, firmware `01.10.00.00`). Stage IDs
    /// follow BambuStudio's `get_stage_string` table; decode them with [`Self::stage_queue`].
    ///
    /// Reflects what the firmware actually accepted: unsupported option bits are dropped from
    /// the queue without an error or a failed ack. [`start_calibration()`](crate::client::PrinterClient::start_calibration)
    /// masks those bits up front so a caller does not have to diff this against the request.
    #[serde(default, deserialize_with = "deserialize_lenient_nullable_vec")]
    pub stg: Option<Vec<i32>>,

    /// Per-filament AMS tray mapping of the running print.
    ///
    /// Each entry is `ams_id * 256 + slot_id`, and `65535` means unmapped (BambuStudio
    /// `DeviceManager.cpp`). It is task-level state: an idle H2 keeps reporting the
    /// previous print's mapping, so it is meaningful only while a print runs.
    #[serde(default, deserialize_with = "deserialize_lenient_opt")]
    pub mapping: Option<Vec<i32>>,

    /// Print start time as Unix epoch seconds in a decimal string (e.g. `"1681479206"`); see
    /// [`gcode_start_time_secs`](Self::gcode_start_time_secs).
    ///
    /// Read from the printer's own clock, which LAN-mode printers don't keep synced. Not seen in
    /// local-print captures; see `reference/03_mqtt_telemetry.md`.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub gcode_start_time: Option<String>,

    /// Version of the printer's stored PA (K-value) profiles; `-1` means not initialized.
    ///
    /// BambuStudio offers its stored-profile picker for a loaded filament only once this reads
    /// above `-1` (`DevCalib::IsVersionInited`) — see
    /// [`ModelQuirks::k_profile_selection_support`](crate::quirks::ModelQuirks::k_profile_selection_support).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub cali_version: Option<i32>,

    /// Whether the printer runs flow dynamics calibration as part of a print job.
    ///
    /// BambuStudio reads it into the same `is_support_pa_calibration` the `fun` and `home_flag`
    /// bits set (`DeviceManager.cpp`) — see
    /// [`ModelQuirks::pa_calibration_support`](crate::quirks::ModelQuirks::pa_calibration_support).
    /// Its value there comes from the printer profile (`resources/printers/<type>.json`), which
    /// BambuStudio merges under each full message. No capture shows a printer sending it.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_bool")]
    pub support_flow_calibration: Option<bool>,

    /// Whether the printer lets a tray's spool weight be edited (`set_filament_weight`).
    ///
    /// Normally `None`: BambuStudio takes the value from its printer profile
    /// (`resources/printers/<type>.json`, `true` for the H3C and P3C only), which it merges under
    /// each full message, and no capture shows a printer sending it. A message that did carry it
    /// would override the profile. BambuStudio shows its weight fields only when it is set
    /// (`DevConfig::ParsePrintOptionsConfig`); a Bambu RFID spool also needs
    /// [`support_filament_remain_edit_rfid`](Self::support_filament_remain_edit_rfid). Read
    /// [`Telemetry::filament_weight_edit_support`](crate::client::Telemetry::filament_weight_edit_support),
    /// which applies the model rule, instead of this field.
    /// BambuStudio's getter takes a JSON boolean only; this crate also reads an integer or a
    /// string, like every other boolean here.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_bool")]
    pub support_filament_remain_edit: Option<bool>,

    /// Whether the printer also lets the weight of a Bambu RFID spool be edited.
    ///
    /// BambuStudio's `m_support_filament_remain_edit_rfid`, from the same printer profiles as
    /// [`support_filament_remain_edit`](Self::support_filament_remain_edit); it is the extra
    /// capability an RFID spool needs on top of that one (`can_edit_filament_weight`).
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_bool")]
    pub support_filament_remain_edit_rfid: Option<bool>,

    /// Error string field.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub err: Option<String>,

    /// Failure reason description.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub fail_reason: Option<String>,

    /// Cloud canvas project ID.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub canvas_id: Option<String>,

    /// Cloud design ID.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub design_id: Option<String>,

    /// Cloud model ID.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub model_id: Option<String>,

    /// Which plate of a multi-plate 3MF the current job was sliced for.
    ///
    /// Needed to pull the right plate's metadata — thumbnail, filament list, bed temperature —
    /// out of the project file, since a 3MF's per-plate data is indexed on exactly this. It is
    /// also authoritative over the 3MF's own `slice_info`, which can name a different plate on
    /// a retained or reused archive.
    ///
    /// Firmware sends this as **either a number or a decimal string** — BambuStudio branches on
    /// `is_number()` / `is_string()` for exactly this field (`DeviceManager.cpp`), so
    /// the permissive deserializer is load-bearing rather than defensive: a bare `Option<i32>`
    /// would fail the entire telemetry frame on the string form.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub plate_idx: Option<i32>,

    /// Cloud profile ID.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub profile_id: Option<String>,

    /// Cloud project ID.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub project_id: Option<String>,

    /// Cloud batch ID.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_string")]
    pub batch_id: Option<String>,
}

/// Network interface state from `print.net` [REF-NET-PORTS].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetInfo {
    /// Bitmask; bit 0 (`0x1`) set means wired Ethernet is the active connection.
    #[serde(default, deserialize_with = "super::deserialize_permissive_opt_int")]
    pub conf: Option<u32>,
}

/// SD-card presence/health state, decoded from a two-bit field (`aux` bits 12–13 or `home_flag` bits 8–9).
///
/// Confirmed against BambuStudio's `MachineObject::parse_home_flag`
/// (`DeviceManager.cpp`: `m_storage->set_sdcard_state(get_flag_bits(flag, 8, 2))`) and
/// corroborated by pybambu's `const.py`/`models.py` (same bits). The `sdcard`
/// boolean field can never report a degraded state — only the bit fields distinguish "no card,"
/// "normal," "abnormal," and "read-only."
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SdcardState {
    /// No SD card physically present.
    NoSdcard,
    /// SD card present and functioning normally.
    Normal,
    /// SD card present but reporting an abnormal/error condition.
    Abnormal,
    /// SD card present but mounted read-only.
    ReadOnly,
}

impl SdcardState {
    pub(crate) fn from_bits(bits: u32) -> Self {
        match bits {
            0 => Self::NoSdcard,
            1 => Self::Normal,
            2 => Self::Abnormal,
            3 => Self::ReadOnly,
            _ => unreachable!("bits masked to 2 bits, only 0-3 possible"),
        }
    }
}

impl PrinterTelemetry {
    /// [`gcode_start_time`](Self::gcode_start_time) parsed to epoch seconds.
    #[must_use]
    pub fn gcode_start_time_secs(&self) -> Option<u64> {
        self.gcode_start_time.as_deref()?.trim().parse().ok()
    }

    /// Returns true if this frame shows the firmware uses BambuStudio's "np" payload format.
    ///
    /// This is not the MQTT version — the transport is MQTT 3.1.1 on every printer. It is a
    /// firmware-side difference in which JSON fields and commands the printer understands.
    /// BambuStudio tracks it as `is_enable_np` / `is_enable_ams_np` and never expands "np"; the
    /// name here follows it rather than guessing.
    ///
    /// Mirrors BambuStudio's selector (`StatusPanel.cpp`,
    /// `obj->is_enable_np || obj->is_enable_ams_np`): either `cfg`, `fun`, `aux` and `stat` are
    /// all present (`check_enable_np`, `DeviceManager.cpp`), or `flag3` bit 9 is set
    /// (`DeviceManager.cpp`). `false` means this frame didn't show it, which on a partial
    /// frame is not proof the firmware lacks it.
    #[must_use]
    pub fn reports_np_format(&self) -> bool {
        self.reports_np_payload()
            || self
                .flag3
                .is_some_and(|f| f & bits::FLAG3_AMS_NEW_PROTOCOL != 0)
    }

    /// Returns true if this frame carries BambuStudio's `is_enable_np` probe alone.
    ///
    /// That is `cfg`, `fun`, `aux` and `stat` all present (`check_enable_np`,
    /// `DeviceManager.cpp`). Unlike [`Self::reports_np_format`] it leaves out `flag3` bit 9
    /// (`is_enable_ams_np`, the RFID selector). Studio's extrusion commands branch on
    /// `is_enable_np` only (`StatusPanel::on_axis_ctrl_e_up_10`, `run_extrude`), so
    /// `PrinterClient::extrude` selects on this one. `false` on a partial frame is not proof
    /// the firmware lacks it.
    #[must_use]
    pub fn reports_np_payload(&self) -> bool {
        self.cfg.is_some() && self.fun.is_some() && self.aux.is_some() && self.stat.is_some()
    }

    /// Returns the stage currently executing, decoded, or `None` when it cannot be trusted.
    ///
    /// Applies the [REF-MQTT-IDLEBUG] gate: A1/P1 firmware reports `stg_cur = 0` ("printing")
    /// while genuinely idle, so this returns `None` unless `gcode_state` is `RUNNING` or `PAUSE`.
    /// That gate matters more once the value is typed than it did when it was a bare `i32` — a
    /// [`PrintStage::Printing`] rendered in a UI reads as authoritative. Use
    /// [`Self::current_stage_ungated`] only when you are applying your own gate.
    ///
    /// A `Some(PrintStage::Idle)` during a run is not a bug and not completion: after the last
    /// queued stage finishes, `stg_cur` reads idle for the tail of the run.
    pub fn current_stage(&self) -> Option<PrintStage> {
        if !matches!(
            self.print_status()?,
            PrintStatus::Running | PrintStatus::Paused
        ) {
            return None;
        }
        self.current_stage_ungated()
    }

    /// Classifies `gcode_state`; `None` when this frame doesn't carry it.
    #[must_use]
    pub fn print_status(&self) -> Option<PrintStatus> {
        self.gcode_state
            .as_deref()
            .map(PrintStatus::from_gcode_state)
    }

    /// Decodes `stg_cur` with no [REF-MQTT-IDLEBUG] gate applied.
    ///
    /// Prefer [`Self::current_stage`]. This exists for callers applying their own state gate;
    /// on an A1 or P1 the raw value is `0` ("printing") when the machine is idle.
    pub fn current_stage_ungated(&self) -> Option<PrintStage> {
        self.stg_cur.map(PrintStage::from_wire)
    }

    /// Decodes the queued stage list, in wire order.
    ///
    /// Needs no state gate — the idle-bug anomaly is specific to `stg_cur`, and an empty or
    /// absent queue is unambiguous. Returns an empty `Vec` when `stg` is absent; the queue also
    /// legitimately empties to `[]` at `FINISH`.
    pub fn stage_queue(&self) -> Vec<PrintStage> {
        self.stg
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|&id| PrintStage::from_wire(id))
            .collect()
    }

    /// The chamber's temperatures, unpacked from `chamber_temper`; `None` when this frame doesn't carry it.
    ///
    /// Values above 500 are composite-packed `(target << 16) | actual` on models with an active
    /// chamber heater; at or below 500 the value is the reading itself with target `0`, which is
    /// what every model without a heater sends, so the unpack is correct on both.
    #[must_use]
    pub fn chamber_temperatures(&self) -> Option<HeaterTemps> {
        self.chamber_temper.map(unpack_temperature)
    }

    /// Evaluates whether the physical printer is connected via wired Ethernet [REF-NET-PORTS].
    ///
    /// Previously inspected bit 18 (`0x00040000`) of `home_flag`, following a
    /// pybambu-sourced heuristic. Both first-party clients (BambuStudio's
    /// `DevPrintOptions.cpp`, OrcaSlicer identically) actually decode that bit as
    /// `is_support_prompt_sound_detection`, unrelated to networking — confirmed wrong, not
    /// merely disputed. Real wired-ethernet state comes from `print.net.conf` bit 0
    /// (`DeviceManager.cpp`: `network_wired = (net.conf & 0x1) != 0`). Returns `false`
    /// (not `None`) when `net`/`net.conf` haven't been observed yet, matching
    /// `is_ethernet_active_via_wifi_signal()`'s existing no-signal-observed convention.
    pub fn is_ethernet_active(&self) -> bool {
        self.net
            .as_ref()
            .and_then(|net| net.conf)
            .map(bits::is_wired)
            .unwrap_or(false)
    }

    /// Evaluates whether the physical printer is connected via wired Ethernet using the `wifi_signal` sentinel value [REF-NET-PORTS], as a fallback for firmware that doesn't populate `print.net.conf`.
    ///
    /// A printer with no wifi signal to report (i.e. running wired-only) sends a fixed
    /// `wifi_signal` of `"-90dBm"`. Prefer `is_ethernet_active()` — this heuristic is kept
    /// only as a fallback for firmware that doesn't send `net.conf`.
    pub fn is_ethernet_active_via_wifi_signal(&self) -> bool {
        self.wifi_signal
            .as_deref()
            .is_some_and(bits::is_wired_wifi_signal)
    }

    /// Evaluates whether the printer's mains power supply is wired for the 220V region, based on bit 3 (`0x00000008`) of the `home_flag` register.
    ///
    /// Used by [`crate::quirks::ModelQuirks::bed_temp_max`] on X1C, where the safe bed
    /// temperature ceiling is genuinely voltage-dependent (110°C @220V, 120°C @110V per the
    /// official spec sheet.
    pub fn is_220v_power(&self) -> bool {
        self.home_flag.map(bits::is_220v).unwrap_or(false)
    }

    /// Evaluates the SD-card presence/health state from `home_flag` bits 8–9 alone. See
    /// [`SdcardState`]'s doc comment for verification sources, and prefer
    /// [`sdcard_status`](Self::sdcard_status), which also reads `aux` and the `sdcard` flag.
    /// Returns `None` when this frame doesn't carry `home_flag` — distinct from `Some(NoSdcard)`.
    pub fn sdcard_state(&self) -> Option<SdcardState> {
        self.home_flag
            .map(|flag| SdcardState::from_bits(bits::sdcard_state_bits(flag)))
    }

    /// The SD-card state from whichever signal this frame carries, in BambuStudio's precedence.
    ///
    /// BambuStudio reads all three and lets the later one win (`DeviceManager.cpp`): the
    /// top-level `sdcard` flag (`DevStorage::ParseV1_0`), then `home_flag` bits 8–9
    /// (`parse_home_flag`, `:1075`), then — on "np" firmware — `aux` bits 12–13 (`:4514`). This
    /// returns the first present of `aux`, `home_flag`, `sdcard`, which is the same answer.
    ///
    /// bambuddy reads only `sdcard`, saying heartbeat pushes clear `home_flag` bits 8–9 with a
    /// card inserted (`bambu_mqtt.py`). BambuStudio, the authoritative source, reads the
    /// bits on every frame that carries `home_flag`, so they are followed here; see
    /// `reference/03_mqtt_telemetry.md` for the disagreement.
    #[must_use]
    pub fn sdcard_status(&self) -> Option<SdcardState> {
        if let Some(aux) = self.aux.as_deref()
            && let (Some(lo), Some(hi)) = (bits::hex_bit(aux, 12), bits::hex_bit(aux, 13))
        {
            return Some(SdcardState::from_bits(u32::from(lo) | (u32::from(hi) << 1)));
        }
        if let Some(state) = self.sdcard_state() {
            return Some(state);
        }
        self.sdcard.map(|present| {
            if present {
                SdcardState::Normal
            } else {
                SdcardState::NoSdcard
            }
        })
    }

    /// Whether this frame's `aux` bit 37 reports an air purifier (APS) fitted (BambuStudio `DevAirPurifier`).
    ///
    /// `None` when the frame carries no `aux` (or an empty one), as BambuStudio leaves its
    /// presence flag untouched then. Distinct from `Some(false)`, a reported absence.
    #[must_use]
    pub fn air_purifier_present(&self) -> Option<bool> {
        bits::hex_bit(self.aux.as_deref()?, bits::AUX_AIR_PURIFIER_BIT)
    }

    /// Whether this frame's `aux` bit 29 reports a Filament Track Switch installed (BambuStudio `DevFilaSwitch`).
    ///
    /// `None` when the frame carries no `aux` (or an empty one), as BambuStudio leaves its
    /// installed flag untouched then. Distinct from `Some(false)`, a reported absence.
    #[must_use]
    pub fn filament_switch_installed(&self) -> Option<bool> {
        bits::hex_bit(self.aux.as_deref()?, bits::AUX_FILAMENT_SWITCH_BIT)
    }

    /// Reads door sensor state from bit 23 of the `home_flag` register [REF-NET-DOOR].
    ///
    /// Used by X1 series models where the door sensor is wired to the home_flag bitmask.
    pub fn is_door_open_from_home_flag(&self) -> bool {
        self.home_flag
            .map(|flag| bits::is_door_open(u64::from(flag)))
            .unwrap_or(false)
    }

    /// Reads door sensor state from bit 23 of the parsed hexadecimal `stat` field [REF-NET-DOOR].
    ///
    /// Used by H2, P2, and X2 series models where the door sensor state is encoded in the `stat` string.
    pub fn is_door_open_from_stat(&self) -> bool {
        self.stat
            .as_ref()
            .and_then(|s| bits::hex_u64(s))
            .is_some_and(bits::is_door_open)
    }

    /// Reads the top cover state from bit 24 of the parsed hexadecimal `stat` field [REF-NET-DOOR].
    ///
    /// `Some(true)` open, `Some(false)` closed, `None` when `stat` is absent or unreadable. Reads
    /// `stat` only: `home_flag` bit 24 is the unrelated nozzle blob detection setting. Whether
    /// the model has a top cover sensor is the caller's question
    /// ([`DoorSensor::Stat`](crate::quirks::DoorSensor::Stat)).
    pub fn top_cover_open(&self) -> Option<bool> {
        self.stat
            .as_deref()
            .and_then(bits::hex_u64)
            .map(bits::is_top_cover_open)
    }

    /// Reads the door state from wherever `sensor` says this model reports it [REF-NET-DOOR].
    ///
    /// `Some(true)` open, `Some(false)` closed, `None` when the model has no sensor or this frame
    /// doesn't carry a readable field — never a guess of "closed". Get `sensor` from
    /// [`ModelQuirks::door_sensor`](crate::quirks::ModelQuirks::door_sensor).
    pub fn door_state(&self, sensor: crate::quirks::DoorSensor) -> Option<bool> {
        match sensor {
            crate::quirks::DoorSensor::None => None,
            crate::quirks::DoorSensor::HomeFlag => self
                .home_flag
                .map(|flag| bits::is_door_open(u64::from(flag))),
            crate::quirks::DoorSensor::Stat => self
                .stat
                .as_deref()
                .and_then(bits::hex_u64)
                .map(bits::is_door_open),
        }
    }
}
