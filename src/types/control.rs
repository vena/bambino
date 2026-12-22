//! Closed sets of control values shared by the command builders, the telemetry decoders and `PrinterClient`.
//!
//! These live below both `mqtt::commands` and `client` so a request constructor can take the
//! typed value instead of the raw wire string or integer, without the command layer depending on
//! the client. `crate::client` re-exports every one of them.

use crate::error::Error;
use crate::types::telemetry::device::AIRDUCT_PART_PORT_SHIFT;

/// Generates `ALL`, `as_wire`, `Display` and a case-sensitive wire-name `FromStr` for a fieldless enum.
macro_rules! wire_enum {
    ($ty:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        impl $ty {
            /// Every variant, in declaration order.
            pub const ALL: &'static [$ty] = &[$($ty::$variant),+];

            /// The value's wire spelling.
            #[must_use]
            pub const fn as_wire(self) -> &'static str {
                match self {
                    $($ty::$variant => $wire),+
                }
            }
        }

        impl core::fmt::Display for $ty {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str(self.as_wire())
            }
        }

        impl core::str::FromStr for $ty {
            type Err = Error;

            fn from_str(s: &str) -> Result<Self, Error> {
                match s {
                    $($wire => Ok($ty::$variant),)+
                    _ => Err(Error::InvalidArgument(
                        alloc_format!(concat!("unknown ", stringify!($ty), " '{}'"), s).into(),
                    )),
                }
            }
        }
    };
}

#[cfg(not(feature = "std"))]
use alloc::format as alloc_format;
#[cfg(feature = "std")]
use std::format as alloc_format;

/// Target onboard cooling fans [REF-CLIM-FANS].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum FanTarget {
    /// Primary part cooling fan (Port 1).
    #[cfg_attr(feature = "cli", value(name = "part"))]
    PartCooling,
    /// Primary auxiliary fan (Port 2).
    ///
    /// Which side of the printer it sits on depends on the model: left on the X2D, right on the
    /// P2S and H3C/N10 (BambuStudio `resources/printers/<model_id>.json`, `fan` block).
    #[cfg_attr(feature = "cli", value(name = "aux"))]
    Auxiliary,
    /// Chamber exhaust/filtration fan (Port 3).
    #[cfg_attr(feature = "cli", value(name = "exhaust"))]
    ChamberExhaust,
    /// Secondary auxiliary fan (Port 10, supported on X2D and P2S) [REF-CLIM-FANS].
    ///
    /// BambuStudio's `DevFan.h` names decoded id 10 `FAN_REMOTE_COOLING_1_IDX`, distinct from
    /// [`Auxiliary`](Self::Auxiliary)'s port-2 fan (`FAN_REMOTE_COOLING_0_IDX`, mirrored into
    /// `big_fan1_speed`). Reads at `device.airduct.parts[id=160].state`.
    ///
    /// The side is per model (BambuStudio `resources/printers/<model_id>.json`, `fan` block):
    /// right on the X2D, left on the P2S and H3C/N10. Port 2 is the opposite side on each.
    #[cfg_attr(feature = "cli", value(name = "aux2"))]
    Auxiliary2,
}

impl FanTarget {
    /// Every fan, in declaration order.
    pub const ALL: &'static [FanTarget] = &[
        FanTarget::PartCooling,
        FanTarget::Auxiliary,
        FanTarget::ChamberExhaust,
        FanTarget::Auxiliary2,
    ];

    /// The M106 `P` port that drives this fan.
    #[must_use]
    pub const fn write_port(self) -> u16 {
        match self {
            FanTarget::PartCooling => 1,
            FanTarget::Auxiliary => 2,
            FanTarget::ChamberExhaust => 3,
            FanTarget::Auxiliary2 => 10,
        }
    }

    /// The `device.airduct.parts[].id` this fan reports under: 16, 32, 48 or 160.
    ///
    /// The fan's [`write_port`](Self::write_port) shifted left 4, the shift BambuStudio's
    /// `DevFan::ParseV3_0` undoes. A printer that sends no airduct parts reports the first three
    /// fans only through the `print.*_fan_speed` strings.
    #[must_use]
    pub const fn airduct_part_id(self) -> u32 {
        (self.write_port() as u32) << AIRDUCT_PART_PORT_SHIFT
    }

    /// Whether `quirks` says this model has the fan.
    #[must_use]
    pub fn is_supported_by(self, quirks: &crate::quirks::ModelQuirks) -> bool {
        match self {
            FanTarget::PartCooling => true,
            FanTarget::Auxiliary => quirks.has_auxiliary_fan(),
            FanTarget::ChamberExhaust => quirks.has_chamber_exhaust_fan(),
            FanTarget::Auxiliary2 => quirks.has_auxiliary2_fan(),
        }
    }
}

/// Buzzer alarm/attention chime mode [REF-MQTT-LIFECYCLE]; supported on models with a physical fire alarm buzzer (H2 series).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum BuzzerMode {
    /// Silent/disarmed.
    Silent,
    /// Alarm triggered.
    Alarm,
    /// Beeping attention chime.
    Chirp,
}

impl BuzzerMode {
    /// The `buzzer_ctrl` `mode` code: `0` silent, `1` alarm, `2` chirp.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            BuzzerMode::Silent => 0,
            BuzzerMode::Alarm => 1,
            BuzzerMode::Chirp => 2,
        }
    }
}

/// Smart nozzle blob detection mode, `print_option`'s `nozzle_blob_detect_v2` and `print.cfg` bits 43-44 [REF-MQTT-TELEMETRY].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum NozzleBlobDetectMode {
    /// Detection off.
    Off,
    /// Detection on.
    On,
    /// The printer decides per print.
    Auto,
}

impl NozzleBlobDetectMode {
    /// The wire code: `0` off, `1` on, `2` auto.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            NozzleBlobDetectMode::Off => 0,
            NozzleBlobDetectMode::On => 1,
            NozzleBlobDetectMode::Auto => 2,
        }
    }

    /// Decodes a wire code; `None` for any value outside `0..=2`.
    #[must_use]
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(NozzleBlobDetectMode::Off),
            1 => Some(NozzleBlobDetectMode::On),
            2 => Some(NozzleBlobDetectMode::Auto),
            _ => None,
        }
    }
}

/// Where the chamber air is purified at the end of a print, `print_option`'s `air_purification` and `print.cfg` bits 36-37 [REF-MQTT-TELEMETRY].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum AirPurificationMode {
    /// No purification at print end.
    Disabled,
    /// Recirculate through the internal filter.
    Inside,
    /// Exhaust to the outside.
    Outside,
}

impl AirPurificationMode {
    /// The wire code: `0` disabled, `1` inside, `2` outside.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            AirPurificationMode::Disabled => 0,
            AirPurificationMode::Inside => 1,
            AirPurificationMode::Outside => 2,
        }
    }

    /// Decodes a wire code; `None` for any value outside `0..=2`.
    #[must_use]
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(AirPurificationMode::Disabled),
            1 => Some(AirPurificationMode::Inside),
            2 => Some(AirPurificationMode::Outside),
            _ => None,
        }
    }
}

/// What the printer does when its door opens mid-print, `set_door_stat`'s `config` and `print.cfg` bits 20-21 [REF-MQTT-TELEMETRY].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum DoorOpenCheck {
    /// Nothing.
    Disabled,
    /// Show a notification.
    Warn,
    /// Pause the print.
    PausePrint,
    /// Keep printing but slow the toolhead down.
    ///
    /// Only on firmware reporting `fun2` bit 27; BambuStudio never sends it elsewhere
    /// (`MachineObject::command_set_door_open_check`).
    SlowDown,
}

impl DoorOpenCheck {
    /// The wire code: `0` disabled, `1` warn, `2` pause print, `3` slow down.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            DoorOpenCheck::Disabled => 0,
            DoorOpenCheck::Warn => 1,
            DoorOpenCheck::PausePrint => 2,
            DoorOpenCheck::SlowDown => 3,
        }
    }

    /// Decodes a wire code; `None` for any value outside `0..=3`.
    #[must_use]
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(DoorOpenCheck::Disabled),
            1 => Some(DoorOpenCheck::Warn),
            2 => Some(DoorOpenCheck::PausePrint),
            3 => Some(DoorOpenCheck::SlowDown),
            _ => None,
        }
    }
}

/// Idle heating protection as reported in `print.cfg` bits 32-33 [REF-MQTT-TELEMETRY].
///
/// Three states, though the setter takes a bool. BambuStudio's Safety Options dialog greys the
/// toggle out on `2` with "Unavailable while heating maintenance function is on."
/// (`SafetyOptionsDialog.cpp`, `updateIdelHeatingProtect`); that meaning comes from UI text only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdleHeatingProtection {
    /// Off.
    Off,
    /// On.
    On,
    /// Can't be changed while the heating maintenance function runs.
    Unavailable,
}

impl IdleHeatingProtection {
    /// Decodes the two-bit field; `None` for the unassigned code `3`.
    #[must_use]
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(IdleHeatingProtection::Off),
            1 => Some(IdleHeatingProtection::On),
            2 => Some(IdleHeatingProtection::Unavailable),
            _ => None,
        }
    }
}

/// A camera detector `xcam_control_set` addresses by `module_name` (BambuStudio `DevPrintOptions.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum XcamModule {
    /// AI monitoring, the older global switch.
    PrintingMonitor,
    /// Spaghetti detection.
    SpaghettiDetector,
    /// Purge chute pile-up detection.
    PileupDetector,
    /// Nozzle clumping detection.
    ClumpDetector,
    /// Camera air-printing detection (not `print_option`'s non-visual one).
    AirprintDetector,
    /// First-layer inspection.
    FirstLayerInspector,
    /// Build plate marker (plate type) detection.
    BuildplateMarkerDetector,
    /// Build plate alignment detection.
    PlateOffsetSwitch,
    /// Foreign object detection.
    FodCheck,
    /// Displacement detection.
    ModelMovementCheck,
}

wire_enum!(XcamModule {
    PrintingMonitor => "printing_monitor",
    SpaghettiDetector => "spaghetti_detector",
    PileupDetector => "pileup_detector",
    ClumpDetector => "clump_detector",
    AirprintDetector => "airprint_detector",
    FirstLayerInspector => "first_layer_inspector",
    BuildplateMarkerDetector => "buildplate_marker_detector",
    PlateOffsetSwitch => "plate_offset_switch",
    FodCheck => "fod_check",
    ModelMovementCheck => "model_movement_check",
});

impl XcamModule {
    /// Whether BambuStudio sends a `halt_print_sensitivity` with this module.
    #[must_use]
    pub const fn takes_sensitivity(self) -> bool {
        matches!(
            self,
            XcamModule::PrintingMonitor
                | XcamModule::SpaghettiDetector
                | XcamModule::PileupDetector
                | XcamModule::ClumpDetector
                | XcamModule::AirprintDetector
        )
    }
}

/// How eagerly a camera detector halts the print, as `xcam_control_set`'s `halt_print_sensitivity`.
///
/// `NeverHalt` only notifies. It is the AI-monitoring level BambuStudio offers alongside the three
/// [`XcamSensitivity`](crate::types::XcamSensitivity) levels the per-detector telemetry reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum XcamHaltSensitivity {
    /// Notify only.
    NeverHalt,
    /// Least eager to halt.
    Low,
    /// Medium.
    Medium,
    /// Most eager to halt.
    High,
}

wire_enum!(XcamHaltSensitivity {
    NeverHalt => "never_halt",
    Low => "low",
    Medium => "medium",
    High => "high",
});

impl XcamHaltSensitivity {
    /// Decodes `print.cfg`'s two-bit AI-monitoring sensitivity field (bits 13-14).
    ///
    /// Unlike a per-detector field, all four codes are assigned: `0` is never-halt
    /// (BambuStudio `DevPrintOptionsParser::ParseDetectionV1_0`).
    #[must_use]
    pub(crate) const fn from_ai_monitoring_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(XcamHaltSensitivity::NeverHalt),
            1 => Some(XcamHaltSensitivity::Low),
            2 => Some(XcamHaltSensitivity::Medium),
            3 => Some(XcamHaltSensitivity::High),
            _ => None,
        }
    }
}

impl From<crate::types::XcamSensitivity> for XcamHaltSensitivity {
    fn from(level: crate::types::XcamSensitivity) -> Self {
        match level {
            crate::types::XcamSensitivity::Low => XcamHaltSensitivity::Low,
            crate::types::XcamSensitivity::Medium => XcamHaltSensitivity::Medium,
            crate::types::XcamSensitivity::High => XcamHaltSensitivity::High,
        }
    }
}

/// One camera detector's last reported state, as [`Telemetry::xcam_detector_state`](crate::client::Telemetry::xcam_detector_state) answers it.
///
/// Either field is `None` when no report has carried it yet, when the module's source never
/// carries it on this printer's generation, or (for `sensitivity`) when the module takes none
/// ([`XcamModule::takes_sensitivity`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct XcamDetectorState {
    /// Whether the detector is on.
    pub enabled: Option<bool>,
    /// How eagerly it halts the print. Only AI monitoring reports [`XcamHaltSensitivity::NeverHalt`].
    pub sensitivity: Option<XcamHaltSensitivity>,
}

/// Velocity and acceleration scaling presets for active print jobs [REF-MQTT-LIFECYCLE].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum PrintSpeed {
    /// 50% max acceleration and feedrate limits.
    Silent = 1,
    /// 100% nominal feedrate limit.
    Standard = 2,
    /// 124% nominal feedrate limit.
    Sport = 3,
    /// 166% nominal feedrate limit.
    Ludicrous = 4,
}

impl PrintSpeed {
    /// Every level, slowest first.
    pub const ALL: &'static [PrintSpeed] = &[
        PrintSpeed::Silent,
        PrintSpeed::Standard,
        PrintSpeed::Sport,
        PrintSpeed::Ludicrous,
    ];

    /// Classifies a raw `spd_lvl` telemetry value (`1`-`4`, the same values `print_speed` sends); `None` for an out-of-range level.
    #[must_use]
    pub fn from_level(level: u8) -> Option<Self> {
        match level {
            1 => Some(PrintSpeed::Silent),
            2 => Some(PrintSpeed::Standard),
            3 => Some(PrintSpeed::Sport),
            4 => Some(PrintSpeed::Ludicrous),
            _ => None,
        }
    }

    /// The wire level, `1`-`4` — the inverse of [`from_level`](Self::from_level).
    #[must_use]
    pub const fn level(self) -> u8 {
        self as u8
    }
}

/// Decoded classification of the printer's high-level `gcode_state` telemetry field.
///
/// `Unknown` covers an unrecognized wire value; callers needing to tell that apart from a known
/// state should inspect the raw `gcode_state` string directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrintStatus {
    /// No print job active or loaded (wire: `"IDLE"`).
    Idle,
    /// Print preparing to start — homing, bed leveling, or priming, physical
    /// motion in progress (wire: `"PREPARE"`).
    Preparing,
    /// A job is in flight and the printer is processing its G-code (wire: `"SLICING"`).
    ///
    /// Some firmware reports it briefly between `PREPARE` and `RUNNING` while parsing the
    /// G-code (bambuddy, `print_scheduler.py` `_ACTIVE_PRINT_STATES`), so motion may already
    /// have started. It is a busy state: treat it like the other active states when
    /// deciding whether the printer can accept new work.
    Slicing,
    /// Print job actively executing (wire: `"RUNNING"`).
    Running,
    /// Print job paused, resumable (wire: `"PAUSE"`).
    Paused,
    /// Print job completed successfully (wire: `"FINISH"`).
    Finished,
    /// Print job aborted by an error condition (wire: `"FAILED"`).
    Failed,
    /// Unrecognized wire value — see the enum's doc comment.
    Unknown,
}

impl PrintStatus {
    /// Classifies a raw `gcode_state` wire value (firmware casing: `"IDLE"`, `"PREPARE"`, `"SLICING"`, `"RUNNING"`, `"PAUSE"`, `"FINISH"`, `"FAILED"` [REF-MQTT-IDLEBUG]).
    #[must_use]
    pub fn from_gcode_state(state: &str) -> Self {
        match state {
            "IDLE" => PrintStatus::Idle,
            "PREPARE" => PrintStatus::Preparing,
            "SLICING" => PrintStatus::Slicing,
            "RUNNING" => PrintStatus::Running,
            "PAUSE" => PrintStatus::Paused,
            "FINISH" => PrintStatus::Finished,
            "FAILED" => PrintStatus::Failed,
            _ => PrintStatus::Unknown,
        }
    }

    /// The `gcode_state` wire value for this status; `None` for [`Unknown`](Self::Unknown).
    #[must_use]
    pub const fn as_str(self) -> Option<&'static str> {
        match self {
            PrintStatus::Idle => Some("IDLE"),
            PrintStatus::Preparing => Some("PREPARE"),
            PrintStatus::Slicing => Some("SLICING"),
            PrintStatus::Running => Some("RUNNING"),
            PrintStatus::Paused => Some("PAUSE"),
            PrintStatus::Finished => Some("FINISH"),
            PrintStatus::Failed => Some("FAILED"),
            PrintStatus::Unknown => None,
        }
    }

    /// True while a job is in flight — preparing, slicing, running or paused — so the printer
    /// shouldn't be given new work or motion that could collide with a part.
    ///
    /// `Unknown` is not busy, so a caller gating on safety must treat a missing status
    /// (`PrinterClient::print_status() == None`) or `Unknown` as "can't confirm idle" itself.
    #[must_use]
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            PrintStatus::Preparing
                | PrintStatus::Slicing
                | PrintStatus::Running
                | PrintStatus::Paused
        )
    }
}

/// A printer LED fixture addressed by `ledctrl` and reported in `lights_report`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum LedNode {
    /// The chamber light (`chamber_light`).
    #[cfg_attr(feature = "cli", value(name = "chamber"))]
    Chamber,
    /// The second chamber light on models with two (`chamber_light2`).
    #[cfg_attr(feature = "cli", value(name = "chamber2"))]
    Chamber2,
    /// The work light (`work_light`).
    #[cfg_attr(feature = "cli", value(name = "work"))]
    Work,
}

wire_enum!(LedNode {
    Chamber => "chamber_light",
    Chamber2 => "chamber_light2",
    Work => "work_light",
});

/// An LED fixture's mode, as sent in `ledctrl` and reported in `lights_report`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LightMode {
    /// Lit.
    On,
    /// Dark.
    Off,
    /// Cycling on a flash timing.
    Flashing,
}

wire_enum!(LightMode {
    On => "on",
    Off => "off",
    Flashing => "flashing",
});

/// Bitmask flags for selecting hardware calibration routines [REF-MQTT-LIFECYCLE].
///
/// Combine flags with `|` (or collect an iterator of them) to trigger several routines at once,
/// e.g. `CalibrationOption::BED_LEVELING | CalibrationOption::VIBRATION_COMPENSATION`. Only the
/// named constants can be built, so a value never carries bits no routine owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CalibrationOption(pub(crate) u32);

impl CalibrationOption {
    /// Automatic bed mesh leveling.
    pub const BED_LEVELING: Self = Self(2);
    /// Input shaper vibration compensation tuning.
    pub const VIBRATION_COMPENSATION: Self = Self(4);
    /// Motor noise cancellation profiling.
    pub const MOTOR_NOISE_CANCELLATION: Self = Self(8);
    /// First-layer nozzle height calibration.
    pub const NOZZLE_HEIGHT: Self = Self(16);
    /// Heated bed thermal compensation mapping.
    pub const HEATBED_THERMAL: Self = Self(32);

    /// No routines.
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// The wire `option` bitmask.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether every routine in `other` is also in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no routine is selected.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The routines in both `self` and `other`.
    #[must_use]
    pub(crate) const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// The routines in `self` but not in `other`.
    #[must_use]
    pub(crate) const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl core::ops::BitOr for CalibrationOption {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl core::ops::BitOrAssign for CalibrationOption {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl core::iter::FromIterator<CalibrationOption> for CalibrationOption {
    fn from_iter<I: IntoIterator<Item = CalibrationOption>>(iter: I) -> Self {
        iter.into_iter().fold(Self::empty(), |acc, opt| acc | opt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::str::FromStr;

    #[test]
    fn test_print_status_is_busy() {
        use PrintStatus::*;
        for status in [Preparing, Slicing, Running, Paused] {
            assert!(status.is_busy(), "{status:?}");
        }
        for status in [Idle, Finished, Failed, Unknown] {
            assert!(!status.is_busy(), "{status:?}");
        }
    }

    #[test]
    fn test_print_status_round_trips_its_wire_value() {
        use PrintStatus::*;
        for status in [Idle, Preparing, Slicing, Running, Paused, Finished, Failed] {
            let wire = status.as_str().expect("known status has a wire value");
            assert_eq!(PrintStatus::from_gcode_state(wire), status);
        }
        assert_eq!(PrintStatus::from_gcode_state(""), Unknown);
        assert_eq!(Unknown.as_str(), None);
    }

    #[test]
    fn test_print_speed_level_round_trips() {
        for &speed in PrintSpeed::ALL {
            assert_eq!(PrintSpeed::from_level(speed.level()), Some(speed));
        }
        assert_eq!(PrintSpeed::from_level(9), None);
    }

    #[test]
    fn test_wire_enums_parse_their_display_form() {
        for &node in LedNode::ALL {
            assert_eq!(LedNode::from_str(&node.to_string()).unwrap(), node);
        }
        assert!(LedNode::from_str("chamber_ligt").is_err());
        assert_eq!(BuzzerMode::Chirp.code(), 2);
        assert_eq!(FanTarget::Auxiliary2.write_port(), 10);
        assert_eq!(
            FanTarget::ALL
                .iter()
                .map(|fan| fan.airduct_part_id())
                .collect::<Vec<_>>(),
            [16, 32, 48, 160]
        );
    }

    #[test]
    fn test_calibration_option_collects_and_contains() {
        let opts: CalibrationOption = [
            CalibrationOption::BED_LEVELING,
            CalibrationOption::NOZZLE_HEIGHT,
        ]
        .into_iter()
        .collect();
        assert!(opts.contains(CalibrationOption::BED_LEVELING));
        assert!(!opts.contains(CalibrationOption::HEATBED_THERMAL));
        assert_eq!(opts.bits(), 2 | 16);
        let mut more = CalibrationOption::empty();
        more |= CalibrationOption::HEATBED_THERMAL;
        assert_eq!(more.bits(), 32);
    }
}
