//! Every wire bitmask and sentinel the telemetry decoders read, with the small helpers that apply them.
//!
//! Both the per-report decoders on [`PrinterTelemetry`](super::PrinterTelemetry) and the cached
//! accessors on `PrinterClient` call these helpers, so a mask is written down once and the two
//! readings of the same field cannot drift apart.

use crate::quirks::Axis;

// ---------------------------------------------------------------------------
// `home_flag` [REF-HOMEFLAG]
// ---------------------------------------------------------------------------

/// `home_flag` bit 0: X homed.
pub(crate) const HOME_FLAG_X: u32 = 1 << 0;
/// `home_flag` bit 1: Y homed.
pub(crate) const HOME_FLAG_Y: u32 = 1 << 1;
/// `home_flag` bit 2: Z homed.
pub(crate) const HOME_FLAG_Z: u32 = 1 << 2;
/// `home_flag` bits 0-2 together.
pub(crate) const HOME_FLAG_XYZ: u32 = HOME_FLAG_X | HOME_FLAG_Y | HOME_FLAG_Z;
/// `home_flag` bit 3: mains wired for the 220V region.
pub(crate) const HOME_FLAG_POWER_220V: u32 = 1 << 3;
/// Shift to `home_flag`'s two-bit SD-card state field (bits 8-9).
pub(crate) const HOME_FLAG_SDCARD_SHIFT: u32 = 8;
/// Width mask of the SD-card state field once shifted down.
pub(crate) const HOME_FLAG_SDCARD_MASK: u32 = 0x3;
/// Shift to `job_attr`'s four-bit job state field (bits 4-7).
pub(crate) const JOB_ATTR_STATE_SHIFT: u32 = 4;
/// Width mask of the job state field once shifted down.
pub(crate) const JOB_ATTR_STATE_MASK: u32 = 0xF;
/// The highest job state that may be resumed remotely (BambuStudio `MachineObject::check_resume_condition`).
pub(crate) const JOB_STATE_MAX_REMOTE_RESUME: u32 = 1;
/// Bit 23 of `home_flag` (X1) and of the hex `stat` field (H2/P2/X2): door open [REF-NET-DOOR].
pub(crate) const DOOR_OPEN: u64 = 1 << 23;
/// Bit 24 of the hex `stat` field: top cover open [REF-NET-DOOR]. Not `home_flag` bit 24, which is nozzle blob detection.
///
/// Bits 25 (left door) and 26 (right door) are the same kind of sensor; no model is known to
/// report them, so they have no constant.
pub(crate) const STAT_TOP_COVER_OPEN: u64 = 1 << 24;

/// Whether `axis`'s homed bit is set in `home_flag`.
pub(crate) fn is_axis_homed(home_flag: u32, axis: Axis) -> bool {
    let bit = match axis {
        Axis::X => HOME_FLAG_X,
        Axis::Y => HOME_FLAG_Y,
        Axis::Z => HOME_FLAG_Z,
    };
    home_flag & bit != 0
}

/// Whether X, Y and Z are all homed in `home_flag`.
pub(crate) fn is_all_axes_homed(home_flag: u32) -> bool {
    home_flag & HOME_FLAG_XYZ == HOME_FLAG_XYZ
}

/// Whether `home_flag` reports mains wired for the 220V region.
pub(crate) fn is_220v(home_flag: u32) -> bool {
    home_flag & HOME_FLAG_POWER_220V != 0
}

/// `home_flag`'s two-bit SD-card state field (bits 8-9), shifted down.
pub(crate) fn sdcard_state_bits(home_flag: u32) -> u32 {
    (home_flag >> HOME_FLAG_SDCARD_SHIFT) & HOME_FLAG_SDCARD_MASK
}

/// `print.job_attr`'s job state (bits 4-7), shifted down: BambuStudio's `jobState_` (`DeviceManager.cpp`, `parse_json`).
pub(crate) fn job_state(job_attr: u32) -> u32 {
    (job_attr >> JOB_ATTR_STATE_SHIFT) & JOB_ATTR_STATE_MASK
}

/// Whether the top-cover bit is set in a decoded `stat` value.
pub(crate) fn is_top_cover_open(stat: u64) -> bool {
    stat & STAT_TOP_COVER_OPEN != 0
}

/// Whether the door bit is set in a `home_flag` or decoded `stat` value.
pub(crate) fn is_door_open(value: u64) -> bool {
    value & DOOR_OPEN != 0
}

// ---------------------------------------------------------------------------
// Network [REF-NET-PORTS]
// ---------------------------------------------------------------------------

/// `print.net.conf` bit 0: wired Ethernet is the active connection.
pub(crate) const NET_CONF_WIRED: u32 = 1 << 0;
/// The fixed `wifi_signal` a wired-only printer reports in place of a signal strength.
pub(crate) const WIRED_WIFI_SIGNAL: &str = "-90dBm";

/// Whether `print.net.conf` reports wired Ethernet as the active connection.
pub(crate) fn is_wired(net_conf: u32) -> bool {
    net_conf & NET_CONF_WIRED != 0
}

/// Whether a `wifi_signal` value is the wired-only sentinel.
pub(crate) fn is_wired_wifi_signal(wifi_signal: &str) -> bool {
    wifi_signal == WIRED_WIFI_SIGNAL
}

// ---------------------------------------------------------------------------
// Capability strings
// ---------------------------------------------------------------------------

/// `fun` bit 29: MQTT signature required — clear means Developer LAN Mode is on [REF-MQTT-ENV §3.2.1].
pub(crate) const FUN_MQTT_SIGNATURE_REQUIRED_BIT: u32 = 29;
/// `fun2` bit reporting the printer's own remote-dry support (`DeviceManager.cpp`).
pub const FUN2_REMOTE_DRY_BIT: u32 = 5;
/// `print.aux` bit 37: the air purifier (APS) is in place (BambuStudio `DevAirPurifier`, `DevAirPurifier.cpp`).
pub(crate) const AUX_AIR_PURIFIER_BIT: u32 = 37;
/// `print.aux` bit 29: a Filament Track Switch is installed (BambuStudio `DevFilaSwitch::ParseFilaSwitchInfo`, `DevFilaSwitch.cpp`).
pub(crate) const AUX_FILAMENT_SWITCH_BIT: u32 = 29;
/// `flag3` bit 3, BambuStudio's `is_support_filament_setting_inprinting`.
pub(crate) const FLAG3_FILAMENT_SETTING_WHILE_PRINTING: u32 = 1 << 3;
/// `flag3` bit 9, BambuStudio's `is_enable_ams_np`.
pub(crate) const FLAG3_AMS_NEW_PROTOCOL: u32 = 1 << 9;
/// `flag3` bit 20, BambuStudio's `is_support_timelapse_memory` on printers without `fun2`.
pub(crate) const FLAG3_TIMELAPSE_MEMORY: u32 = 1 << 20;
/// `fun2` bit 36, BambuStudio's `is_support_timelapse_memory` (`DeviceManager.cpp`, `parse_new_info`).
pub(crate) const FUN2_TIMELAPSE_MEMORY_BIT: u32 = 36;

// ---------------------------------------------------------------------------
// `xcam.cfg`
// ---------------------------------------------------------------------------

/// Bit positions within `xcam.cfg`, per BambuStudio `DeviceCore/DevPrintOptions.cpp`.
///
/// The four AI failure detectors sit on a stride-3 layout: an enable bit, then a two-bit
/// sensitivity field immediately *above* it. bambuddy places the sensitivity pair *below* the
/// enable bit instead (`bambu_mqtt.py`, `decode_detector(5)`) — a pure phase difference.
/// BambuStudio is followed here; see `src/types/telemetry/CLAUDE.md` before "fixing" it back.
pub(crate) mod xcam_cfg {
    /// Spaghetti-detection enable bit; sensitivity in bits 8-9.
    pub(crate) const SPAGHETTI: u32 = 7;
    /// Purge-chute-pileup enable bit; sensitivity in bits 11-12.
    pub(crate) const PURGE_CHUTE_PILEUP: u32 = 10;
    /// Nozzle-clumping enable bit; sensitivity in bits 14-15.
    pub(crate) const NOZZLE_CLUMPING: u32 = 13;
    /// Air-printing enable bit; sensitivity in bits 17-18.
    pub(crate) const AIR_PRINTING: u32 = 16;
    /// Buildplate-alignment detection enable bit (no sensitivity field).
    pub(crate) const BUILDPLATE_ALIGN: u32 = 20;
    /// Foreign-object-detection check enable bit (no sensitivity field).
    pub(crate) const FOD_CHECK: u32 = 21;
    /// Displacement-detection enable bit (no sensitivity field).
    pub(crate) const DISPLACEMENT: u32 = 22;

    /// Offset from a detector's enable bit to the low bit of its sensitivity field.
    pub(crate) const SENSITIVITY_OFFSET: u32 = 1;
    /// Width of a detector's sensitivity field, in bits.
    pub(crate) const SENSITIVITY_WIDTH: u32 = 2;
}

// ---------------------------------------------------------------------------
// `print_option` settings [REF-MQTT-TELEMETRY]
// ---------------------------------------------------------------------------

/// Where one `print_option` setting's current value is reported: a `print.cfg` bit, a `home_flag` bit, or both.
///
/// Bit indices per BambuStudio `DevPrintOptions.cpp` `ParseDetectionV1_0` and
/// `DeviceManager.cpp` (`parse_home_flag`, the `/*cfg*/` block of `parse_new_info`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct SettingBits {
    /// Bit index in the top-level `print.cfg` hex string.
    pub(crate) cfg: Option<u32>,
    /// Bit index in `home_flag`.
    pub(crate) home_flag: Option<u32>,
}

impl SettingBits {
    /// Reads the setting, preferring `cfg` whenever one has been seen.
    ///
    /// Once a printer has sent `cfg` it is read alone, never mixed with `home_flag`: P1 and A1
    /// omit `cfg` entirely, and H2D sends heartbeat frames with a partial `home_flag`
    /// [REF-MQTT-TELEMETRY]. A setting `cfg` doesn't carry still reads `home_flag`, which the
    /// caller takes only from full reports on a printer that sends `cfg`.
    pub(crate) fn read(self, cfg: Option<&str>, home_flag: Option<u32>) -> Option<bool> {
        match (self.cfg, cfg) {
            (Some(bit), Some(cfg)) => hex_bit(cfg, bit),
            _ => Some(home_flag? & (1 << self.home_flag?) != 0),
        }
    }
}

/// Prompt sound enabled.
pub(crate) const PROMPT_SOUND: SettingBits = SettingBits {
    cfg: Some(22),
    home_flag: Some(17),
};
/// Step-loss auto-recovery enabled.
pub(crate) const AUTO_RECOVERY: SettingBits = SettingBits {
    cfg: Some(16),
    home_flag: Some(4),
};
/// AMS Filament Backup (auto-refill) enabled.
pub(crate) const FILAMENT_BACKUP: SettingBits = SettingBits {
    cfg: Some(18),
    home_flag: Some(10),
};
/// Filament tangle detection enabled.
pub(crate) const FILAMENT_TANGLE_DETECT: SettingBits = SettingBits {
    cfg: Some(23),
    home_flag: Some(20),
};
/// Nozzle blob detection (v1) enabled.
pub(crate) const NOZZLE_BLOB_DETECT: SettingBits = SettingBits {
    cfg: Some(24),
    home_flag: Some(24),
};
/// Non-visual air-printing detection enabled; `cfg` doesn't carry it.
pub(crate) const AIR_PRINT_DETECT: SettingBits = SettingBits {
    cfg: None,
    home_flag: Some(28),
};
/// Store sent files on external storage; `print.cfg` only (`DeviceManager.cpp`).
pub(crate) const STORE_SENT_FILES: SettingBits = SettingBits {
    cfg: Some(19),
    home_flag: None,
};
/// Non-visual air-printing detection enabled (`air_printing_detection`); `print.cfg` bit 41 only (`DevPrintOptions.cpp`).
pub(crate) const NON_VISUAL_AIR_PRINT_DETECT: SettingBits = SettingBits {
    cfg: Some(41),
    home_flag: None,
};
/// Low bit of `print.cfg`'s two-bit door-open check mode (bits 20-21, `DeviceManager.cpp`).
pub(crate) const CFG_DOOR_OPEN_CHECK: u32 = 20;
/// Low bit of `print.cfg`'s two-bit idle heating protection state (bits 32-33).
pub(crate) const CFG_IDLE_HEATING_PROTECTION: u32 = 32;
/// Low bit of `print.cfg`'s two-bit air purification mode (bits 36-37).
pub(crate) const CFG_AIR_PURIFICATION: u32 = 36;
/// Low bit of `print.cfg`'s two-bit smart nozzle blob detection mode (bits 43-44).
pub(crate) const CFG_SMART_NOZZLE_BLOB_DETECT: u32 = 43;

/// `home_flag` bit 18: prompt sound supported.
pub(crate) const HOME_FLAG_PROMPT_SOUND_SUPPORTED_BIT: u32 = 18;
/// `home_flag` bit 19: filament tangle detection supported.
pub(crate) const HOME_FLAG_TANGLE_DETECT_SUPPORTED_BIT: u32 = 19;
/// `home_flag` bit 25: nozzle blob detection (v1) supported.
pub(crate) const HOME_FLAG_NOZZLE_BLOB_DETECT_SUPPORTED_BIT: u32 = 25;
/// `home_flag` bit 29: non-visual air-printing detection supported (`DeviceManager.cpp`).
pub(crate) const HOME_FLAG_AIR_PRINT_DETECT_SUPPORTED_BIT: u32 = 29;
/// `fun` bit 8: prompt sound supported.
pub(crate) const FUN_PROMPT_SOUND_BIT: u32 = 8;
/// `fun` bit 9: filament tangle detection supported.
pub(crate) const FUN_TANGLE_DETECT_BIT: u32 = 9;
/// `fun` bit 13: nozzle blob detection (v1) supported.
pub(crate) const FUN_NOZZLE_BLOB_DETECT_BIT: u32 = 13;
/// `fun` bit 12: door-open check supported (`DeviceManager.cpp`).
pub(crate) const FUN_DOOR_OPEN_CHECK_BIT: u32 = 12;
/// `fun` bit 60: the printer supports a hotend rack (BambuStudio `DevNozzleSystem::SetSupportNozzleRack`, `MachineObject::parse_new_info`, `DeviceManager.cpp`).
pub(crate) const FUN_NOZZLE_RACK_BIT: u32 = 60;
/// `fun` bit 62: idle heating protection supported (`DevPrintOptions.cpp`).
pub(crate) const FUN_IDLE_HEATING_PROTECTION_BIT: u32 = 62;
/// `fun` bit 31: the port-6000 file tunnel is served, BambuStudio's `is_support_brtc` ("support tcp and upload protocol", `DeviceManager.hpp`) [REF-FILESVC].
pub(crate) const FUN_BRTC_BIT: u32 = 31;
/// `fun` bit 42: camera spaghetti detection supported.
pub(crate) const FUN_SPAGHETTI_BIT: u32 = 42;
/// `fun` bit 43: camera purge chute pile-up detection supported.
pub(crate) const FUN_PILEUP_BIT: u32 = 43;
/// `fun` bit 44: camera nozzle clumping detection supported.
pub(crate) const FUN_NOZZLE_CLUMPING_BIT: u32 = 44;
/// `fun` bit 45: camera air-printing detection supported.
pub(crate) const FUN_AIR_PRINTING_BIT: u32 = 45;
/// `fun2` bit 2: build plate alignment detection supported.
pub(crate) const FUN2_PLATE_ALIGN_BIT: u32 = 2;
/// `fun2` bit 13: foreign object detection supported.
pub(crate) const FUN2_FOD_CHECK_BIT: u32 = 13;
/// `fun2` bit 14: displacement detection supported.
pub(crate) const FUN2_DISPLACEMENT_BIT: u32 = 14;
/// `print.cfg` bit 12: first-layer inspection enabled.
pub(crate) const FIRST_LAYER_INSPECT: SettingBits = SettingBits {
    cfg: Some(12),
    home_flag: None,
};
/// `print.cfg` bit 15: AI monitoring enabled.
pub(crate) const AI_MONITORING: SettingBits = SettingBits {
    cfg: Some(15),
    home_flag: None,
};
/// `print.cfg` bit 54: the AMS "filament tab auto read RFID" option's current value, not support for it.
///
/// BambuStudio `MachineObject::parse_new_info` (`DeviceManager.cpp`) stores it with
/// `SetFilamentTabAutoReadRfidEnabled`; support is per unit, `info` bit 32.
pub(crate) const AMS_FILAMENT_TAB_AUTO_READ_RFID: SettingBits = SettingBits {
    cfg: Some(54),
    home_flag: None,
};
/// Low bit of `print.cfg`'s two-bit AI monitoring sensitivity (bits 13-14).
pub(crate) const CFG_AI_MONITORING_SENSITIVITY: u32 = 13;
/// `fun2` bit 4: air purification at print end supported.
pub(crate) const FUN2_AIR_PURIFICATION_BIT: u32 = 4;
/// `fun2` bit 15: smart nozzle blob detection (v2) supported.
pub(crate) const FUN2_SMART_NOZZLE_BLOB_DETECT_BIT: u32 = 15;
/// `fun2` bit 3: the per-job PA profile mode is supported (BambuStudio `is_support_pa_mode`, `DeviceManager.cpp`).
pub(crate) const FUN2_PA_MODE_BIT: u32 = 3;
/// `fun2` bit 0: the printer can print from its internal storage (BambuStudio `is_support_print_with_emmc`, `DeviceManager.cpp`).
pub(crate) const FUN2_PRINT_WITH_EMMC_BIT: u32 = 0;
/// `fun2` bit 17: the printer serves reads of its internal-storage models (BambuStudio `is_support_model_internal_storage`, `DeviceManager.cpp`).
pub(crate) const FUN2_INTERNAL_MODEL_READ_BIT: u32 = 17;
/// `fun2` bit 27: the door-open check has a slow-down mode (BambuStudio `is_support_door_open_check_slow_down`, `DeviceManager.cpp`).
pub(crate) const FUN2_DOOR_OPEN_CHECK_SLOW_DOWN_BIT: u32 = 27;
/// `fun2` bit 32: non-visual air-printing detection (`air_printing_detection`) supported (BambuStudio `is_support_detect`, `DevPrintOptions.cpp`).
pub(crate) const FUN2_NON_VISUAL_AIR_PRINT_DETECT_BIT: u32 = 32;
/// `fun2` bit 23: a slot's colour is set through `cols`/`ctype` (BambuStudio `is_support_filament_manual_multi_color`, `DeviceManager.cpp`, `parse_new_info`; bambuddy `manual_multi_color`).
pub(crate) const FUN2_MANUAL_MULTI_COLOR_BIT: u32 = 23;
/// `fun2` bit 25: the printer reports refill groups as `print.RefillInfo` and takes the `refill` command (BambuStudio selects `RefillVersion::RefillInfo` from it, `DeviceManager.cpp`, `parse_new_info`).
pub(crate) const FUN2_REFILL_INFO_BIT: u32 = 25;
/// `fun2` bit 26: refill groups may be edited by hand (BambuStudio `DevFilaAutoRefillMgr::SetSupportManualEdit`, `DeviceManager.cpp`, `parse_new_info`).
pub(crate) const FUN2_REFILL_MANUAL_EDIT_BIT: u32 = 26;
/// `fun` bit 7: per-job flow dynamics calibration supported (BambuStudio `is_support_pa_calibration`).
pub(crate) const FUN_PA_CALIBRATION_BIT: u32 = 7;
/// `home_flag` bit 16: per-job flow dynamics calibration supported (`parse_home_flag`).
pub(crate) const HOME_FLAG_PA_CALIBRATION_SUPPORTED_BIT: u32 = 16;

/// Whether `bit` is set in `home_flag`.
pub(crate) fn home_flag_bit(home_flag: u32, bit: u32) -> bool {
    home_flag & (1 << bit) != 0
}

// ---------------------------------------------------------------------------
// Hex fields
// ---------------------------------------------------------------------------

/// Strips surrounding whitespace and an optional `0x`/`0X` prefix.
fn strip_hex_prefix(s: &str) -> &str {
    let s = s.trim();
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s)
}

/// Parses a fixed-width hex field (`stat`, `print_error`, an AMS `info`) into a `u64`.
///
/// Whitespace and an optional `0x`/`0X` prefix are ignored. `None` for anything else that isn't
/// hex, or for more than 16 digits — use [`hex_bit`] for capability strings, which can be longer.
pub(crate) fn hex_u64(s: &str) -> Option<u64> {
    u64::from_str_radix(strip_hex_prefix(s), 16).ok()
}

/// Reads one bit of an unbounded-length hex capability string (`fun`, `fun2`), LSB-first from the right.
///
/// `fun2` "may have infinite length" per BambuStudio's own comment (`DeviceManager.cpp`),
/// which is why this walks hex digits from the right instead of parsing into an integer — a
/// string longer than 16 digits would fail that parse outright and report every capability as
/// absent.
///
/// Mirrors `DevUtil::get_flag_bits_no_border` (`DevUtil.cpp`): whitespace, a `0x`/`0X`
/// prefix and any non-hex characters are ignored, and an index past the end of the string reads
/// `false` rather than failing. Returns `None` only when no hex digits remain after filtering.
#[must_use]
pub fn hex_bit(hex: &str, bit: u32) -> Option<bool> {
    let digits = strip_hex_prefix(hex).as_bytes();
    let nibble_from_right = (bit / 4) as usize;
    let mut seen = 0usize;
    let mut any = false;
    for &byte in digits.iter().rev() {
        let Some(value) = (byte as char).to_digit(16) else {
            continue;
        };
        any = true;
        if seen == nibble_from_right {
            return Some((value >> (bit % 4)) & 1 == 1);
        }
        seen += 1;
    }
    // Ran off the left end of the string: those bits are zero, not unknown — but a string with
    // no hex digits at all never told us anything.
    any.then_some(false)
}

/// Reads a `width`-bit field starting at bit `low` of a hex string, via [`hex_bit`].
///
/// `None` only when the string carries no hex digits.
pub(crate) fn hex_field(hex: &str, low: u32, width: u32) -> Option<u32> {
    (0..width).try_fold(0, |acc, i| {
        Some(acc | (u32::from(hex_bit(hex, low + i)?) << i))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hex_u64_accepts_prefix_case_and_whitespace() {
        assert_eq!(hex_u64("0x00800000"), Some(0x0080_0000));
        assert_eq!(hex_u64(" 0X20000000"), Some(0x2000_0000));
        assert_eq!(hex_u64("ff"), Some(0xff));
        assert_eq!(hex_u64("zzzz"), None);
        assert_eq!(hex_u64(""), None);
    }

    #[test]
    fn test_hex_bit_accepts_uppercase_prefix_and_whitespace() {
        assert_eq!(hex_bit(" 0X20000000", 29), Some(true));
        assert_eq!(hex_bit("0x20", 5), Some(true));
    }

    #[test]
    fn test_setting_reads_cfg_alone_once_seen() {
        // cfg bit 22 clear, home_flag bit 17 set: cfg wins.
        assert_eq!(PROMPT_SOUND.read(Some("0"), Some(1 << 17)), Some(false));
        assert_eq!(PROMPT_SOUND.read(Some("400000"), Some(0)), Some(true));
        // No cfg yet: home_flag answers.
        assert_eq!(PROMPT_SOUND.read(None, Some(1 << 17)), Some(true));
        assert_eq!(PROMPT_SOUND.read(None, None), None);
        // A setting cfg doesn't carry reads home_flag even once cfg is seen.
        assert_eq!(AIR_PRINT_DETECT.read(Some("0"), Some(1 << 28)), Some(true));
    }

    #[test]
    fn test_ams_filament_tab_auto_read_rfid_is_cfg_bit_54_only() {
        // Bit 54 = nibble 13, bit 2 of it: 0x40 followed by 13 zero digits.
        assert_eq!(
            AMS_FILAMENT_TAB_AUTO_READ_RFID.read(Some("0x40000000000000"), None),
            Some(true)
        );
        assert_eq!(
            AMS_FILAMENT_TAB_AUTO_READ_RFID.read(Some("3FFFFFFFFFFFFF"), None),
            Some(false)
        );
        // No cfg, and no home_flag fallback.
        assert_eq!(AMS_FILAMENT_TAB_AUTO_READ_RFID.read(None, Some(!0)), None);
    }

    #[test]
    fn test_hex_field_reads_two_bit_modes() {
        // Bits 43-44 = 0b10 (auto), bits 36-37 = 0b01 (inside).
        let cfg = "0x100000000000";
        assert_eq!(hex_field(cfg, CFG_SMART_NOZZLE_BLOB_DETECT, 2), Some(0b10));
        let cfg = "0x1000000000";
        assert_eq!(hex_field(cfg, CFG_AIR_PURIFICATION, 2), Some(0b01));
        assert_eq!(hex_field("", CFG_AIR_PURIFICATION, 2), None);
    }

    #[test]
    fn test_homing_helpers() {
        assert!(is_axis_homed(HOME_FLAG_Y, Axis::Y));
        assert!(!is_axis_homed(HOME_FLAG_Y, Axis::X));
        assert!(is_all_axes_homed(HOME_FLAG_XYZ | HOME_FLAG_POWER_220V));
        assert!(!is_all_axes_homed(HOME_FLAG_X | HOME_FLAG_Z));
    }
}
