//! Hardware control commands (LEDs, fans, airduct mode, buzzer, `print_option` settings).

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;

use serde::Serialize;

use super::ClampedTaskId;
use crate::error::Error;
use crate::types::control::{
    AirPurificationMode, BuzzerMode, DoorOpenCheck, LedNode, LightMode, NozzleBlobDetectMode,
    XcamHaltSensitivity, XcamModule,
};

/// Chamber illumination and toolhead LED control configurations.
#[derive(Debug, Clone, Serialize)]
pub struct LedCtrlPayload {
    /// Wire command name, always `"ledctrl"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The fixture addressed — see [`LedNode`].
    pub led_node: &'static str,
    /// The mode set — see [`LightMode`].
    pub led_mode: &'static str,
    /// On-time per flash cycle (ms); only meaningful in flashing mode.
    pub led_on_time: u32,
    /// Off-time per flash cycle (ms); only meaningful in flashing mode.
    pub led_off_time: u32,
    /// Number of flash loops; only meaningful in flashing mode.
    pub loop_times: u32,
    /// Interval between flash cycles (ms); only meaningful in flashing mode.
    pub interval_time: u32,
}

/// Turns chamber or toolhead LEDs on or off.
pub type LedCtrlRequest = super::System<LedCtrlPayload>;

/// Flash cycle timing for [`LedCtrlRequest::new_flashing`]; every field is in milliseconds except `loops`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FlashTiming {
    /// Time lit per cycle, in ms.
    pub on_ms: u32,
    /// Time dark per cycle, in ms.
    pub off_ms: u32,
    /// Number of cycles.
    pub loops: u32,
    /// Pause between cycles, in ms.
    pub interval_ms: u32,
}

impl LedCtrlRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ledctrl";

    /// Builds a simple on/off `ledctrl` request for `node`.
    pub fn new(node: LedNode, turn_on: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        let mode = if turn_on {
            LightMode::On
        } else {
            LightMode::Off
        };
        Self::build(node, mode, FlashTiming::default(), sequence_id)
    }

    /// Builds a flashing-mode request (`led_mode: "flashing"`) with explicit timing [REF-MQTT-LIFECYCLE].
    pub fn new_flashing(
        node: LedNode,
        timing: FlashTiming,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self::build(node, LightMode::Flashing, timing, sequence_id)
    }

    fn build(
        node: LedNode,
        mode: LightMode,
        timing: FlashTiming,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            system: LedCtrlPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                led_node: node.as_wire(),
                led_mode: mode.as_wire(),
                led_on_time: timing.on_ms,
                led_off_time: timing.off_ms,
                loop_times: timing.loops,
                interval_time: timing.interval_ms,
            },
        }
    }
}

/// Airduct operating mode, the `modeId` of `set_airduct` [REF-MQTT-LIFECYCLE].
///
/// Values and names follow BambuStudio's `AIR_DUCT` enum (`DeviceCore/DevFan.h`), and the
/// variant docs quote its descriptions (`Widgets/FanControl.cpp`). The printer lists the modes it
/// offers in `device.airduct.modeList`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum AirductMode {
    /// "Suitable for printing PLA/PETG/TPU materials and filters the chamber air."
    Cooling = 0,
    /// "Suitable for printing ABS/ASA/PC/PA materials and circulates filters the chamber air."
    Heating = 1,
    /// Exhaust mode, which BambuStudio describes only by name.
    ///
    /// Probably the airflow for laser work, which the firmware selects itself (inferred; no Bambu
    /// source ties the id to laser). In ha-bambulab's captures only H2-series printers and the R1
    /// laser list it, and the chamber exhaust is the only fan the user controls in it.
    ///
    /// Sendable here, but a consumer should not offer it as a choice, and should still show it
    /// when `modeCur` reports it. BambuStudio leaves it out of its mode list (`DevFan::ParseV3_0`),
    /// and ha-bambulab shows it, as "laser", without letting the user select it.
    Exhaust = 2,
    /// "Strong cooling mode is suitable for printing PLA/TPU materials. In this mode, the printouts will be fully cooled."
    FullCooling = 3,
}

/// Selects the airduct mode.
#[derive(Debug, Clone, Serialize)]
pub struct AirductPayload {
    /// Wire command name, always `"set_airduct"`.
    pub command: &'static str,
    /// Airduct mode: 0 cooling, 1 heating, 2 exhaust, 3 full cooling ([`AirductMode`]) [REF-MQTT-LIFECYCLE].
    #[serde(rename = "modeId")]
    pub mode_id: i32,
    /// Damper submode; always `-1` (unused) — [`AirductRequest::new`] never sets it otherwise.
    pub submode: i32,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// Switches the airduct between its modes ([`AirductMode`]).
pub type AirductRequest = super::Print<AirductPayload>;

impl AirductRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "set_airduct";

    /// Builds a `set_airduct` request for the given damper mode.
    pub fn new(mode: AirductMode, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: AirductPayload {
                command: Self::COMMAND,
                mode_id: mode as i32,
                submode: -1,
                sequence_id: sequence_id.into(),
            },
        }
    }
}

/// Turns prompt notification sounds on or off; BambuStudio's model profiles enable it on A1, A1 Mini and A2L, and a printer can report support itself.
///
/// See [`ModelQuirks::prompt_sound_support`](crate::quirks::ModelQuirks::prompt_sound_support).
/// H2-series buzzer alerts use the separate `buzzer_ctrl` command — see [`BuzzerPayload`].
#[derive(Debug, Clone, Serialize)]
pub struct PromptSoundPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Whether notification sounds are enabled.
    pub sound_enable: bool,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// Enables or disables the printer's notification sounds.
pub type PromptSoundRequest = super::Print<PromptSoundPayload>;

impl PromptSoundRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request enabling or disabling notification sounds.
    pub fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: PromptSoundPayload {
                command: Self::COMMAND,
                sound_enable: enable,
                sequence_id: sequence_id.into(),
            },
        }
    }
}

/// Bit of `print_option`'s `option` field carrying auto-recovery, BambuStudio's `PRINT_OP_AUTO_RECOVERY` (`DeviceManager.hpp`).
pub(crate) const PRINT_OP_AUTO_RECOVERY: u32 = 0;

/// Turns step-loss auto-recovery on or off.
///
/// Carries the setting twice, as BambuStudio's `command_set_printing_option` does
/// (`DeviceManager.cpp`): as bit `PRINT_OP_AUTO_RECOVERY` (0) of `option` and as
/// `auto_recovery`. bambuddy sends only `auto_recovery`.
#[derive(Debug, Clone, Serialize)]
pub struct AutoRecoveryPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The setting as a bit of the legacy option bitmask.
    pub option: u32,
    /// Whether auto-recovery is enabled.
    pub auto_recovery: bool,
}

/// Enables or disables step-loss auto-recovery.
pub type AutoRecoveryRequest = super::Print<AutoRecoveryPayload>;

impl AutoRecoveryRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request enabling or disabling step-loss auto-recovery.
    pub fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: AutoRecoveryPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                option: u32::from(enable) << PRINT_OP_AUTO_RECOVERY,
                auto_recovery: enable,
            },
        }
    }
}

/// Turns AMS Filament Backup (auto-refill from a matching spool) on or off.
#[derive(Debug, Clone, Serialize)]
pub struct FilamentBackupPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Whether Filament Backup is enabled.
    pub auto_switch_filament: bool,
}

/// Enables or disables AMS Filament Backup.
pub type FilamentBackupRequest = super::Print<FilamentBackupPayload>;

impl FilamentBackupRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request enabling or disabling Filament Backup.
    pub fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: FilamentBackupPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                auto_switch_filament: enable,
            },
        }
    }
}

/// Turns filament tangle detection on or off.
#[derive(Debug, Clone, Serialize)]
pub struct FilamentTangleDetectPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Whether tangle detection is enabled.
    pub filament_tangle_detect: bool,
}

/// Enables or disables filament tangle detection.
pub type FilamentTangleDetectRequest = super::Print<FilamentTangleDetectPayload>;

impl FilamentTangleDetectRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request enabling or disabling filament tangle detection.
    pub fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: FilamentTangleDetectPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                filament_tangle_detect: enable,
            },
        }
    }
}

/// Turns nozzle blob detection (the original, on/off form) on or off.
#[derive(Debug, Clone, Serialize)]
pub struct NozzleBlobDetectPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Whether nozzle blob detection is enabled.
    pub nozzle_blob_detect: bool,
}

/// Enables or disables nozzle blob detection.
pub type NozzleBlobDetectRequest = super::Print<NozzleBlobDetectPayload>;

impl NozzleBlobDetectRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request enabling or disabling nozzle blob detection.
    pub fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: NozzleBlobDetectPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                nozzle_blob_detect: enable,
            },
        }
    }
}

/// Sets the smart nozzle blob detection mode (off, on, or auto).
#[derive(Debug, Clone, Serialize)]
pub struct SmartNozzleBlobDetectPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The mode's code — see [`NozzleBlobDetectMode::code`].
    pub nozzle_blob_detect_v2: u8,
}

/// Sets the smart nozzle blob detection mode.
pub type SmartNozzleBlobDetectRequest = super::Print<SmartNozzleBlobDetectPayload>;

impl SmartNozzleBlobDetectRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request setting the smart nozzle blob detection mode.
    pub fn new(mode: NozzleBlobDetectMode, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: SmartNozzleBlobDetectPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                nozzle_blob_detect_v2: mode.code(),
            },
        }
    }
}

/// Turns non-visual air-printing detection on or off.
///
/// Not the camera's AI air-printing detector, which `xcam_control_set` drives.
#[derive(Debug, Clone, Serialize)]
pub struct AirPrintDetectPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Whether air-printing detection is enabled.
    pub air_print_detect: bool,
}

/// Enables or disables non-visual air-printing detection.
pub type AirPrintDetectRequest = super::Print<AirPrintDetectPayload>;

impl AirPrintDetectRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request enabling or disabling air-printing detection.
    pub fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: AirPrintDetectPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                air_print_detect: enable,
            },
        }
    }
}

/// Turns the second non-visual air-printing detection on or off.
///
/// Not [`AirPrintDetectPayload`]'s `air_print_detect` setting (`home_flag` bit 28) and not the
/// camera's AI air-printing detector. BambuStudio captions it "Detects air printing caused by
/// nozzle clogging, filament tangling, or filament grinding"
/// (`DevPrintOptions::command_non_visual_airprinting_detection`). Single source (BambuStudio);
/// no capture shows `fun2` bit 32 set.
#[derive(Debug, Clone, Serialize)]
pub struct NonVisualAirPrintDetectPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Whether the detection is enabled.
    pub air_printing_detection: bool,
}

/// Enables or disables the second non-visual air-printing detection (`air_printing_detection`).
pub type NonVisualAirPrintDetectRequest = super::Print<NonVisualAirPrintDetectPayload>;

impl NonVisualAirPrintDetectRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request enabling or disabling the detection.
    pub fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: NonVisualAirPrintDetectPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                air_printing_detection: enable,
            },
        }
    }
}

/// Sets where chamber air is purified at the end of a print.
#[derive(Debug, Clone, Serialize)]
pub struct AirPurificationPayload {
    /// Wire command name, always `"print_option"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The mode's code — see [`AirPurificationMode::code`].
    pub air_purification: u8,
}

/// Sets the end-of-print air purification mode.
pub type AirPurificationRequest = super::Print<AirPurificationPayload>;

impl AirPurificationRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_option";

    /// Builds a `print_option` request setting the end-of-print air purification mode.
    pub fn new(mode: AirPurificationMode, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: AirPurificationPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                air_purification: mode.code(),
            },
        }
    }
}

/// Sets what the printer does when its door opens mid-print.
#[derive(Debug, Clone, Serialize)]
pub struct DoorOpenCheckPayload {
    /// Wire command name, always `"set_door_stat"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The mode's code — see [`DoorOpenCheck::code`].
    pub config: u8,
}

/// Sets the door-open check mode (BambuStudio `MachineObject::command_set_door_open_check`).
pub type DoorOpenCheckRequest = super::System<DoorOpenCheckPayload>;

impl DoorOpenCheckRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "set_door_stat";

    /// Builds a `set_door_stat` request.
    pub fn new(mode: DoorOpenCheck, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            system: DoorOpenCheckPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                config: mode.code(),
            },
        }
    }
}

/// Turns idle heating protection on or off.
#[derive(Debug, Clone, Serialize)]
pub struct IdleHeatingProtectionPayload {
    /// Wire command name, always `"set_against_continued_heating_mode"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Whether idle heating protection is enabled.
    pub enable: bool,
}

/// Turns idle heating protection on or off (BambuStudio `DevPrintOptions::command_set_against_continued_heating_mode`).
pub type IdleHeatingProtectionRequest = super::Print<IdleHeatingProtectionPayload>;

impl IdleHeatingProtectionRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "set_against_continued_heating_mode";

    /// Builds a `set_against_continued_heating_mode` request.
    pub fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: IdleHeatingProtectionPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                enable,
            },
        }
    }
}

/// Sets whether files sent from Bambu Studio, Bambu Handy and MakerWorld are kept on external storage.
#[derive(Debug, Clone, Serialize)]
pub struct StoreSentFilesPayload {
    /// Wire command name, always `"print_cache_set"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Whether sent files are kept.
    pub config: bool,
}

/// Sets whether sent files are kept on external storage (BambuStudio `MachineObject::command_set_save_remote_print_file_to_storage`).
pub type StoreSentFilesRequest = super::System<StoreSentFilesPayload>;

impl StoreSentFilesRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "print_cache_set";

    /// Builds a `print_cache_set` request.
    pub fn new(store: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            system: StoreSentFilesPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                config: store,
            },
        }
    }
}

/// Turns one camera detector on or off, optionally with its halt sensitivity.
///
/// `enable` and `print_halt` are the old protocol's fields; BambuStudio still sends both, with
/// `print_halt` always `true` (`DevPrintOptions::command_xcam_control`).
#[derive(Debug, Clone, Serialize)]
pub struct XcamControlPayload {
    /// Wire command name, always `"xcam_control_set"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The detector addressed — see [`XcamModule`].
    pub module_name: &'static str,
    /// Whether the detector runs.
    pub control: bool,
    /// Old-protocol copy of `control`.
    pub enable: bool,
    /// Old-protocol flag, always `true`.
    pub print_halt: bool,
    /// The halt sensitivity — see [`XcamHaltSensitivity`]; omitted when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub halt_print_sensitivity: Option<&'static str>,
}

/// Turns a camera detector on or off (BambuStudio `DevPrintOptions::command_xcam_control`).
pub type XcamControlRequest = super::Xcam<XcamControlPayload>;

impl XcamControlRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "xcam_control_set";

    /// Builds an `xcam_control_set` request.
    pub fn new(
        module: XcamModule,
        enable: bool,
        sensitivity: Option<XcamHaltSensitivity>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            xcam: XcamControlPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                module_name: module.as_wire(),
                control: enable,
                enable,
                print_halt: true,
                halt_print_sensitivity: sensitivity.map(XcamHaltSensitivity::as_wire),
            },
        }
    }
}

/// Modifies active alarm or attention chime parameters on the printer cabinet buzzer module.
#[derive(Debug, Clone, Serialize)]
pub struct BuzzerPayload {
    /// Wire command name, always `"buzzer_ctrl"`.
    pub command: &'static str,
    /// Alarm state representation: `0` (Silent), `1` (Alarm), `2` (Chirp/Beep) [REF-MQTT-LIFECYCLE].
    pub mode: i32,
    /// Reason string shown alongside the alarm; always empty in practice, per [`BuzzerRequest::new`].
    pub reason: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// Controls the printer's buzzer alarm mode (silent, alarm, or chirp).
pub type BuzzerRequest = super::Print<BuzzerPayload>;

impl BuzzerRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "buzzer_ctrl";

    /// Builds a `buzzer_ctrl` request for the given alarm mode.
    pub fn new(mode: BuzzerMode, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: BuzzerPayload {
                command: Self::COMMAND,
                mode: mode.code(),
                reason: "",
                sequence_id: sequence_id.into(),
            },
        }
    }
}

/// Air purifier (APS) fan speed, the `action` of `part_control` for module `aps` and the decoded `device.aps.gear`.
///
/// Values follow BambuStudio's `AIR_PURIFIER_GEAR` (`DeviceCore/DevAirPurifier.hpp`);
/// ha-bambulab's `pybambu/air_purifier.py` sends the same codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PurifierGear {
    /// Off (`0`).
    Off = 0,
    /// Silent, low speed (`1`).
    Silent = 1,
    /// Standard, mid speed (`2`).
    Standard = 2,
    /// Max, high speed (`3`).
    Max = 3,
    /// Automatic (`15`).
    Auto = 15,
}

impl PurifierGear {
    /// The gear's numeric code, as reported in `device.aps.gear`.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decodes a `device.aps.gear` value; `None` for a code BambuStudio doesn't define.
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Off),
            1 => Some(Self::Silent),
            2 => Some(Self::Standard),
            3 => Some(Self::Max),
            15 => Some(Self::Auto),
            _ => None,
        }
    }

    /// The `action` string sent on the wire: the decimal code, as BambuStudio's `std::to_string(gear)`.
    #[must_use]
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Off => "0",
            Self::Silent => "1",
            Self::Standard => "2",
            Self::Max => "3",
            Self::Auto => "15",
        }
    }
}

/// Sets a printer part's state; here the air purifier's gear.
#[derive(Debug, Clone, Serialize)]
pub struct PartControlPayload {
    /// Wire command name, always `"part_control"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The part addressed; `"aps"` for the air purifier.
    pub module: &'static str,
    /// The setting, a decimal string: a JSON string, not a number — see [`PurifierGear::as_wire`].
    pub action: &'static str,
}

/// Sets the air purifier's gear (BambuStudio `DevAirPurifier`, `part_control` with module `aps`).
pub type PartControlRequest = super::Print<PartControlPayload>;

/// The `part_control` module name of the air purifier.
pub(crate) const PART_CONTROL_MODULE_APS: &str = "aps";

impl PartControlRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "part_control";

    /// Builds a `part_control` request setting the air purifier's gear.
    pub fn air_purifier(gear: PurifierGear, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: PartControlPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                module: PART_CONTROL_MODULE_APS,
                action: gear.as_wire(),
            },
        }
    }
}

/// `src` of `sntp`: the sender is BambuStudio (`1`), the only value documented.
pub(crate) const SNTP_SRC_STUDIO: u8 = 1;
/// `path` of `sntp`: LAN-only connection (`2`); BambuStudio's others are `1` internet and `3` USB wired.
pub(crate) const SNTP_PATH_LAN: u8 = 2;
/// Lowest accepted UTC offset for `sntp`, UTC-12:00, in minutes.
pub(crate) const SNTP_MIN_UTC_OFFSET_MINUTES: i32 = -12 * 60;
/// Highest accepted UTC offset for `sntp`, UTC+14:00, in minutes.
pub(crate) const SNTP_MAX_UTC_OFFSET_MINUTES: i32 = 14 * 60;
/// Microseconds in a second; `sntp`'s `us` must stay below it.
pub(crate) const MICROS_PER_SECOND: u32 = 1_000_000;

/// Sets the printer's clock.
#[derive(Debug, Clone, Serialize)]
pub struct SntpPayload {
    /// Wire command name, always `"sntp"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Unix time, whole seconds.
    pub second: u64,
    /// Microseconds past `second`, below 1,000,000.
    pub us: u32,
    /// The UTC offset in effect now, as `"UTC+HH:MM"` or `"UTC-HH:MM"`.
    pub tz: String,
    /// Sender kind, always `1`: BambuStudio's value, the only one documented.
    pub src: u8,
    /// Connection path, always `2` (LAN only).
    pub path: u8,
}

/// Sets the printer's clock (BambuStudio `MachineObject::command_set_sntp`).
///
/// A LAN-only printer with no route to an NTP server keeps whatever clock it has, and that clock
/// stamps `hms[].ts_unix`, which `reference/07_diagnostics_hms.md` §7.1 says is not guaranteed
/// UTC. Sending this is how BambuStudio sets it.
///
/// BambuStudio ignores an `err_code` in the reply (`MachineObject::parse_json`), so a printer
/// that doesn't support the command may answer with an error. Which firmware honours it is not
/// recorded. Not in `ACK_CORRELATED_COMMANDS`.
pub type SntpRequest = super::System<SntpPayload>;

impl SntpRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "sntp";

    /// Builds an `sntp` request for the given Unix time and the UTC offset in effect now.
    ///
    /// `src` is `1`, BambuStudio's value and the only documented one; `path` is `2` (LAN only).
    /// The offset must be the one in force at `unix_seconds`, daylight saving included: the
    /// printer stores it as a plain offset.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when `micros` is 1,000,000 or more, or when
    /// `utc_offset_minutes` is outside -12:00 to +14:00.
    pub fn new(
        unix_seconds: u64,
        micros: u32,
        utc_offset_minutes: i32,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Result<Self, Error> {
        if micros >= MICROS_PER_SECOND {
            return Err(Error::InvalidArgument(
                format!("sntp microseconds {micros} must be below {MICROS_PER_SECOND}").into(),
            ));
        }
        if !(SNTP_MIN_UTC_OFFSET_MINUTES..=SNTP_MAX_UTC_OFFSET_MINUTES)
            .contains(&utc_offset_minutes)
        {
            return Err(Error::InvalidArgument(
                format!("UTC offset {utc_offset_minutes} min is outside -12:00 to +14:00").into(),
            ));
        }
        Ok(Self {
            system: SntpPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                second: unix_seconds,
                us: micros,
                tz: format_utc_offset(utc_offset_minutes),
                src: SNTP_SRC_STUDIO,
                path: SNTP_PATH_LAN,
            },
        })
    }
}

/// Formats a UTC offset as BambuStudio's `get_timezone_utc_hm` does: `"UTC+HH:MM"`, or `"UTC-HH:MM"` when negative.
fn format_utc_offset(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let abs = minutes.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", abs / 60, abs % 60)
}
