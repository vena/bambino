//! AMS-related MQTT command payloads (filament change, drying, RFID scan, settings).

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use super::ClampedTaskId;
use crate::error::Error;
use crate::types::telemetry::refill::deserialize_lenient_vec;
use crate::types::telemetry::{
    RefillSlot, deserialize_permissive_opt_int, deserialize_permissive_string,
};

/// Normalizes a filament colour to the `RRGGBBAA` form the firmware stores, or rejects it.
///
/// Strips a leading `#`, appends an opaque `FF` alpha to a 6-digit `RRGGBB`, and uppercases the
/// hex digits. The printer parses lowercase hex letters in `tray_color` as `0` — measured on a
/// P1S running firmware `01.10.00.00`, where `09ff00ff` came back as `09000000` while
/// `090000FF` survived intact — and the corruption is silent, because the
/// `ams_filament_setting` ack echoes what was sent and reports success. Mirrors bambuddy's
/// single normalization point (`bambu_mqtt.py`), which applies the same strip-and-uppercase.
///
/// `reference/05_materials_ams.md` defines the field as 8 hex digits; anything else is an
/// [`Error::InvalidArgument`] rather than a value the printer would misread.
fn normalize_tray_color(color_hex: &str) -> Result<String, Error> {
    let trimmed = color_hex.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::InvalidArgument(
            format!("tray color {color_hex:?} is not hex").into(),
        ));
    }
    match digits.len() {
        8 => Ok(digits.to_ascii_uppercase()),
        6 => Ok(format!("{}FF", digits.to_ascii_uppercase())),
        _ => Err(Error::InvalidArgument(
            format!("tray color {color_hex:?} must be RRGGBB or RRGGBBAA").into(),
        )),
    }
}

/// The description an `ams_filament_setting` can't do without.
///
/// Required by [`AmsFilamentSettingRequest::new`]: sending the command without them writes an
/// empty material with a 0–0 °C nozzle window to the tray, and the printer acks it as success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilamentSpec<'a> {
    /// **Short-format** filament preset code, e.g. `"GFA01"` — see
    /// [`AmsFilamentSettingPayload::tray_info_idx`].
    pub preset: &'a str,
    /// Material type, e.g. `"PLA"`.
    pub material: &'a str,
    /// Minimum safe nozzle temperature, °C.
    pub nozzle_temp_min: u32,
    /// Maximum safe nozzle temperature, °C.
    pub nozzle_temp_max: u32,
}

/// The optional parts of an `ams_filament_setting`, each applied only when `Some`.
///
/// Passed to `PrinterClient::set_tray_filament` beside the required [`FilamentSpec`]. Each field
/// maps to the [`AmsFilamentSettingRequest`] builder of the same meaning:
///
/// * `color` is [`with_color`](AmsFilamentSettingRequest::with_color), or
///   [`with_color_list`](AmsFilamentSettingRequest::with_color_list) on a printer that reports
///   `fun2` bit 23, so it is normalized and an invalid value is an error.
/// * `sub_brands` is [`with_sub_brands`](AmsFilamentSettingRequest::with_sub_brands).
/// * `setting_id` is [`with_setting_id`](AmsFilamentSettingRequest::with_setting_id).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrayFilamentDetails<'a> {
    /// Tray colour as `RRGGBB` or `RRGGBBAA` hex, optionally `#`-prefixed.
    pub color: Option<&'a str>,
    /// Sub-brand label; the default is `"{material} Basic"`.
    pub sub_brands: Option<&'a str>,
    /// Long-form preset identifier, e.g. `"GFSL05_07"` or a `"PF"`-prefixed id.
    pub setting_id: Option<&'a str>,
}

/// Overwrites physical attributes or custom slicer presets assigned to a specific tray.
#[derive(Debug, Clone, Serialize)]
pub struct AmsFilamentSettingPayload {
    /// Wire command name, always `"ams_filament_setting"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Target AMS unit or external-spool address — see the addressing cheat-sheet on [`AmsFilamentSettingRequest::new`].
    pub ams_id: i32,
    /// Slot position within the unit, as supplied by the caller.
    ///
    /// Distinct from [`tray_id`](Self::tray_id), and both are sent: they coincide on a standard
    /// AMS but not on an external spool, where this stays `0` while `tray_id` is `254`.
    pub slot_id: i32,
    /// Derived addressing field — `254` for either external-spool `ams_id` (254/255), otherwise
    /// the slot index.
    ///
    /// Computed by [`AmsFilamentSettingRequest::new`] rather than caller-supplied, matching
    /// BambuStudio's `command_ams_filament_settings` (`DeviceManager.cpp`), so a
    /// caller cannot pair a `slot_id` with a `tray_id` that contradicts it.
    pub tray_id: i32,
    /// **Short-format** filament preset code, e.g. `"GFA01"` or `"GFL05"` [REF-AMS-SP_CFG].
    ///
    /// Set from [`FilamentSpec::preset`].
    ///
    /// This is *not* where a long `"PF"`-prefixed preset id belongs — that goes in
    /// [`setting_id`](Self::setting_id), which is a separate wire field. Putting a 19-character
    /// cloud id here is what produced the "truncation" an A1 was measured doing: it stored only
    /// the first 8 characters, uppercased, while acking the command as `"success"`, after which
    /// the slot resolves to Generic and drops out of the calibration table (which is keyed on
    /// this field).
    ///
    /// Both upstreams agree on the split: BambuStudio's `command_ams_filament_settings`
    /// (`DeviceManager.cpp`) assigns `tray_info_idx = filament_id` and
    /// `setting_id = setting_id` as two separate keys, and bambuddy's `ams_set_filament_setting`
    /// documents this parameter as "Filament ID short format (e.g. `GFL05`)" against its own
    /// distinct `setting_id`.
    pub tray_info_idx: String,
    /// Material type string (e.g. "PLA", "PETG").
    pub tray_type: String,
    /// Sub-brand label (e.g. "Generic Basic"); defaults to `"{material_type} Basic"` when not given.
    pub tray_sub_brands: String,
    /// Structural hexadecimal color in RRGGBBAA format (e.g., "FFFF00FF").
    ///
    /// **Must be uppercase.** The firmware parses lowercase hex digits as `0` and stores the
    /// corrupted value silently — [`AmsFilamentSettingRequest::with_color`] normalizes for you.
    pub tray_color: String,
    /// Minimum safe nozzle temperature (°C) for this filament.
    pub nozzle_temp_min: u32,
    /// Maximum safe nozzle temperature (°C) for this filament.
    pub nozzle_temp_max: u32,
    /// Full preset identifier — the long form, e.g. `"GFSL05_07"` or a `"PF"`-prefixed id.
    ///
    /// Omitted from the wire when `None`, matching both upstreams: BambuStudio always sends the
    /// key, bambuddy includes it only when non-empty, and the firmware accepts its absence.
    /// Supplying it helps the slicer resolve the correct profile for the slot.
    ///
    /// Distinct from [`tray_info_idx`](Self::tray_info_idx), which takes the *short* code — see
    /// that field for what goes wrong when the two are conflated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting_id: Option<String>,
    /// The slot's colours, each in the form of [`tray_color`](Self::tray_color); omitted when `None`.
    ///
    /// A printer that sets `fun2` bit 23 takes the slot's colour from here and keeps the old one
    /// without it; both upstreams send it to those printers only. Set with
    /// [`ctype`](Self::ctype) by [`AmsFilamentSettingRequest::with_color_list`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cols: Option<Vec<String>>,
    /// How [`cols`](Self::cols) combine: `0` gradient, `1` multi-colour, `2` single (BambuStudio `DevFilaColorType`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ctype: Option<i32>,
}

/// `ctype` of a single-colour filament (BambuStudio `DevFilaColorType::CTYPE_SINGLE`, `DevDefs.h`).
pub(crate) const FILAMENT_COLOR_TYPE_SINGLE: i32 = 2;

/// Sets filament properties (type, color, temperature range) on an AMS tray or external spool.
pub type AmsFilamentSettingRequest = super::Print<AmsFilamentSettingPayload>;

impl AmsFilamentSettingRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ams_filament_setting";

    /// Creates a request payload to update slot parameters.
    ///
    /// **Polymorphic Tray Rule [REF-MQTT-LIFECYCLE]:**
    /// For standard physical slots, `ams_id` matches the expansion unit index (0-3). For an
    /// external spool, pass the virtual `ams_id` (`255` single-nozzle / Ext-R, `254` Ext-L)
    /// with `slot_id: 0`. An A2L-attached AMS Lite takes its physical wire id `16` with a local
    /// `0..=3` slot, not the normalized `6` telemetry reports it as (bambuddy
    /// `ams_set_filament_setting`, matching the firmware's own `ams_mapping2`).
    ///
    /// **`slot_id` is what you pass; `tray_id` is derived.** Both reach the wire, and they
    /// differ on a virtual tray: `tray_id` becomes `254` for either external `ams_id` and the
    /// slot index otherwise. Deriving it here rather than accepting it means a caller cannot
    /// send a `slot_id`/`tray_id` pair that contradicts itself — the same reasoning as
    /// `PrinterClient::change_filament()` deriving `target`.
    ///
    /// Confirmed against BambuStudio's `command_ams_filament_settings`
    /// (`DeviceManager.cpp`), whose `tag_tray_id` maps either
    /// `VIRTUAL_TRAY_MAIN_ID`/`VIRTUAL_TRAY_DEPUTY_ID` to `254` and whose own call sites pass
    /// `slot_id: 0` for a virtual tray (`MachineObject::check_ams_filament_valid`); and against bambuddy's
    /// `ams_set_filament_setting`, which sends `ams_id: 255`, `tray_id: 254`, `slot_id: 0` for
    /// a single external slot.
    ///
    /// **IDEX External-Spool Addressing Cheat-Sheet [REF-MQTT-LIFECYCLE]:** external-spool
    /// addressing differs by command family — this rule is *not* the same one used by
    /// `extrusion_cali_sel` (K-profile binding, see
    /// [`crate::diagnostics::ExtrusionCaliSelRequest::new`]):
    /// * `ams_filament_setting` (this command) — Single-Nozzle Platforms: `ams_id: 255` /
    ///   `tray_id: 254`. Dual-Nozzle IDEX: both Ext-L (`ams_id: 254`) and Ext-R
    ///   (`ams_id: 255`) require `tray_id: 254` (confirmed against
    ///   `command_ams_filament_settings`, `DeviceManager.cpp` — `tag_ams_id ==
    ///   VIRTUAL_TRAY_MAIN_ID(255) || VIRTUAL_TRAY_DEPUTY_ID(254)` always maps to
    ///   `tag_tray_id = VIRTUAL_TRAY_DEPUTY_ID(254)`, never `0`).
    /// * `extrusion_cali_sel` — Single-Nozzle Platforms: `ams_id: 255` / `tray_id: 255`
    ///   (BambuStudio `AMSMaterialsSetting::save_pa_profile_selection`).
    ///   Dual-Nozzle IDEX: Ext-L requires `ams_id: 254` / `tray_id: 254`; Ext-R requires
    ///   `ams_id: 255` / `tray_id: 255`. **Warning:** targeting the wrong address for
    ///   Ext-R on IDEX machines mis-routes the pressure advance profile to the left
    ///   carriage (Ext-L) EEPROM, leaving the primary right carriage completely
    ///   uncalibrated.
    ///
    /// The filament's essential description is the named [`FilamentSpec`]; the genuinely
    /// optional fields (color, sub-brand, long setting id) are `with_*` methods. Named fields
    /// rather than positional arguments because the temperature bounds were adjacent `u32`s,
    /// transposable without a compile error on a command whose failures are already silent.
    ///
    /// Unset optional fields: an empty color, a `"{material} Basic"` sub-brand, and no
    /// `setting_id` on the wire.
    pub fn new(
        ams_id: i32,
        slot_id: i32,
        filament: FilamentSpec<'_>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            print: AmsFilamentSettingPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                ams_id,
                slot_id,
                // `254` for either external-spool address, the slot otherwise — BambuStudio's
                // `tag_tray_id` derivation, which never yields `0` for a virtual tray.
                tray_id: if ams_id == i32::from(crate::ams::ids::AMS_EXTERNAL_SPOOL_MAIN_ID)
                    || ams_id == i32::from(crate::ams::ids::AMS_EXTERNAL_SPOOL_DEPUTY_ID)
                {
                    i32::from(crate::ams::ids::AMS_EXTERNAL_SPOOL_DEPUTY_ID)
                } else {
                    slot_id
                },
                tray_info_idx: String::from(filament.preset),
                tray_type: String::from(filament.material),
                tray_sub_brands: format!("{} Basic", filament.material),
                tray_color: String::new(),
                nozzle_temp_min: filament.nozzle_temp_min,
                nozzle_temp_max: filament.nozzle_temp_max,
                setting_id: None,
                cols: None,
                ctype: None,
            },
        }
    }

    /// Overrides the sub-brand label (default `"{material} Basic"`). Case is meaningful and is left alone.
    #[must_use]
    pub fn with_sub_brands(mut self, sub_brands: &str) -> Self {
        self.print.tray_sub_brands = String::from(sub_brands);
        self
    }

    /// Sets the tray color from `RRGGBB` or `RRGGBBAA` hex, optionally `#`-prefixed.
    ///
    /// Normalized to the 8-digit uppercase form the firmware stores: a 6-digit color gets an
    /// opaque `FF` alpha, and lowercase digits are uppercased. The printer parses lowercase hex
    /// letters in `tray_color` as `0` and the corruption is silent: the `ams_filament_setting`
    /// ack echoes the value that was sent and reports `result: "success"`, and only the next
    /// AMS push status reveals it (measured on a P1S running firmware `01.10.00.00` —
    /// `09ff00ff` stored as `09000000`, `090000FF` intact).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for anything that isn't 6 or 8 hex digits.
    pub fn with_color(mut self, color_hex: &str) -> Result<Self, Error> {
        self.print.tray_color = normalize_tray_color(color_hex)?;
        self.print.cols = None;
        self.print.ctype = None;
        Ok(self)
    }

    /// Sets one colour as [`with_color`](Self::with_color) does, and also as a one-entry `cols` list.
    ///
    /// For a printer that sets `fun2` bit 23, which ignores `tray_color` alone: sends
    /// `cols: [tray_color]` with `ctype` `2` (single), as BambuStudio's
    /// `AMSMaterialsSetting::on_select_ok` does. `PrinterClient::set_tray_filament` picks between
    /// the two methods.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for anything that isn't 6 or 8 hex digits.
    pub fn with_color_list(self, color_hex: &str) -> Result<Self, Error> {
        let mut request = self.with_color(color_hex)?;
        request.print.cols = Some(Vec::from([request.print.tray_color.clone()]));
        request.print.ctype = Some(FILAMENT_COLOR_TYPE_SINGLE);
        Ok(request)
    }

    /// Attaches the full preset identifier, which is a separate wire field from
    /// `tray_info_idx` and is omitted entirely when not set.
    ///
    /// Pass the long form here — `"GFSL05_07"`, or a `"PF"`-prefixed id — and keep the short
    /// code in [`FilamentSpec::preset`]. See
    /// [`AmsFilamentSettingPayload::tray_info_idx`] for what the printer does when a long id is
    /// put in the short field instead.
    #[must_use]
    pub fn with_setting_id(mut self, setting_id: &str) -> Self {
        self.print.setting_id = Some(String::from(setting_id));
        self
    }
}

/// An `ams_control` operation on the AMS feed mechanism.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmsControlOp {
    /// Resume feeding (`resume`).
    Resume,
    /// Pause feeding (`pause`).
    Pause,
    /// Reset the feed state (`reset`).
    Reset,
    /// Confirm that the filament came out of the nozzle (`done`).
    Done,
    /// Abandon the filament change in progress (`abort`).
    Abort,
}

impl AmsControlOp {
    /// The wire `param` value.
    #[must_use]
    pub const fn as_wire(self) -> &'static str {
        match self {
            AmsControlOp::Resume => "resume",
            AmsControlOp::Pause => "pause",
            AmsControlOp::Reset => "reset",
            AmsControlOp::Done => "done",
            AmsControlOp::Abort => "abort",
        }
    }
}

/// Payload of `ams_control`: one operation on a filament load or change.
#[derive(Debug, Clone, Serialize)]
pub struct AmsControlPayload {
    /// Wire command name, always `"ams_control"`.
    pub command: &'static str,
    /// Target operation — see [`AmsControlOp`].
    pub param: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Whether the printer should stop reminding about the fault this resume answers; `None`
    /// (omitted from the wire) except on [`AmsControlRequest::resume_dont_remind`].
    ///
    /// BambuStudio's `MachineObject::command_ams_control` (`DeviceManager.cpp`) writes
    /// `mc_remind_disable` only when `AmsControlOptions` (`DeviceManager.hpp`) sets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mc_remind_disable: Option<bool>,
}

/// Sends an [`AmsControlOp`] to the AMS feed mechanism.
pub type AmsControlRequest = super::Print<AmsControlPayload>;

impl AmsControlRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ams_control";

    /// Builds an `ams_control` request for `operation`.
    pub fn new(operation: AmsControlOp, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: AmsControlPayload {
                command: Self::COMMAND,
                param: operation.as_wire(),
                sequence_id: sequence_id.into(),
                mc_remind_disable: None,
            },
        }
    }

    /// Builds a `resume` that also asks the printer not to remind about this fault again.
    ///
    /// This is the AMS error dialog's "Ignore. Don't Remind Next Time" button (BambuStudio
    /// `DeviceErrorDialog.cpp` `on_button_click`, `AMS_RESUME_REMIND`): `param: "resume"` with
    /// `mc_remind_disable: true`. Unlike `command_dont_remind_next_time`, it needs no entry from
    /// Bambu's cloud HMS dictionary, so it is the LAN-reachable way to silence an AMS error.
    pub fn resume_dont_remind(sequence_id: impl Into<ClampedTaskId>) -> Self {
        let mut request = Self::new(AmsControlOp::Resume, sequence_id);
        request.print.mc_remind_disable = Some(true);
        request
    }
}

/// Triggers physical filament feeder movement to scan proprietary RFID tag properties.
#[derive(Debug, Clone, Serialize)]
pub struct AmsGetRfidPayload {
    /// Wire command name, always `"ams_get_rfid"`.
    pub command: &'static str,
    /// Target AMS unit index.
    pub ams_id: i32,
    /// Target slot index within the AMS unit.
    pub slot_id: i32,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// Requests an RFID tag scan on a specific AMS slot.
pub type AmsGetRfidRequest = super::Print<AmsGetRfidPayload>;

impl AmsGetRfidRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ams_get_rfid";

    /// Builds an `ams_get_rfid` request.
    pub fn new(ams_id: i32, slot_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: AmsGetRfidPayload {
                command: Self::COMMAND,
                ams_id,
                slot_id,
                sequence_id: sequence_id.into(),
            },
        }
    }
}

/// Smallest weight in grams `set_filament_weight` accepts, for `total` and for `remain`.
///
/// BambuStudio's `DevFilamentWeight::MIN_TOTAL_GRAMS` (`DeviceCore/DevFilamentWeight.h`), which it
/// applies to `remain` as well, so `0` is refused for both.
pub const FILAMENT_WEIGHT_MIN_GRAMS: i32 = 1;

/// Largest weight in grams `set_filament_weight` accepts, for `total` and for `remain`.
///
/// BambuStudio's `DevFilamentWeight::MAX_TOTAL_GRAMS`. Its dialog additionally caps `remain` at
/// `1000` g for a Bambu RFID spool (`MAX_RFID_REMAIN_GRAMS`), which is an input limit in the UI,
/// not part of `DevFilamentWeight::Validate`, so it is not enforced here.
pub const FILAMENT_WEIGHT_MAX_GRAMS: i32 = 10_000;

/// The `src_id` BambuStudio sends with every `set_filament_weight`; its meaning is unrecorded.
const SET_FILAMENT_WEIGHT_SRC_ID: i32 = 1;

/// Payload of `set_filament_weight`: a tray's spool weight and the weight left on it.
#[derive(Debug, Clone, Serialize)]
pub struct SetFilamentWeightPayload {
    /// Wire command name, always `"set_filament_weight"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Target AMS unit or external-spool address.
    pub ams_id: i32,
    /// Target slot within the unit.
    pub slot_id: i32,
    /// The full spool weight in grams.
    pub total: i32,
    /// The weight left on the spool in grams.
    pub remain: i32,
    /// Always `1`, as BambuStudio sends it.
    pub src_id: i32,
}

/// Sets a tray's spool weight and remaining weight, as BambuStudio's AMS material dialog does.
///
/// BambuStudio (`DevFilaSystem::CtrlSetFilamentWeight`, `DeviceCore/DevFilaSystemCtrl.cpp`) and
/// bambuddy (`ams_set_filament_weight`, `bambu_mqtt.py`) send the same fields. The printer answers
/// with a `set_filament_weight` report carrying `result` and `reason`, which bambuddy logs. Neither
/// matches that answer by `sequence_id`, so the command is not in `ACK_CORRELATED_COMMANDS` and its
/// handle settles on publish. bambino's own framing is unverified on hardware.
pub type SetFilamentWeightRequest = super::Print<SetFilamentWeightPayload>;

impl SetFilamentWeightRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "set_filament_weight";

    /// Builds a `set_filament_weight` request after BambuStudio's `DevFilamentWeight::Validate`.
    ///
    /// The rules, in BambuStudio's order: `remain` must not exceed `total`; `remain` and `total`
    /// must each be `1..=10000` ([`FILAMENT_WEIGHT_MIN_GRAMS`]..=[`FILAMENT_WEIGHT_MAX_GRAMS`]).
    /// BambuStudio drops an invalid pair without sending, and so does this.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for a pair that breaks a rule above.
    pub fn new(
        ams_id: i32,
        slot_id: i32,
        total: i32,
        remain: i32,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Result<Self, Error> {
        let valid = FILAMENT_WEIGHT_MIN_GRAMS..=FILAMENT_WEIGHT_MAX_GRAMS;
        let problem = if remain > total {
            Some("remain must not exceed total")
        } else if !valid.contains(&remain) {
            Some("remain must be 1..=10000 g")
        } else if !valid.contains(&total) {
            Some("total must be 1..=10000 g")
        } else {
            None
        };
        if let Some(problem) = problem {
            return Err(Error::InvalidArgument(
                format!("set_filament_weight: {problem} (total {total}, remain {remain})").into(),
            ));
        }
        Ok(Self {
            print: SetFilamentWeightPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                ams_id,
                slot_id,
                total,
                remain,
                src_id: SET_FILAMENT_WEIGHT_SRC_ID,
            },
        })
    }
}

/// `ams_get_slots_rfid` `mode` that has the unit read every slot's tag now.
const RFID_MODE_READ_ALL: i32 = 1;
/// `ams_get_slots_rfid` `mode` BambuStudio's automatic refresh and its probe send.
const RFID_MODE_AUTO: i32 = 0;

/// Asks an AMS unit to read the RFID tags of all its slots, or to say whether a read is needed.
#[derive(Debug, Clone, Serialize)]
pub struct AmsGetSlotsRfidPayload {
    /// Wire command name, always `"ams_get_slots_rfid"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Target AMS unit.
    pub ams_id: i32,
    /// `1` reads every slot now; `0` is BambuStudio's automatic-refresh and probe mode.
    pub mode: i32,
    /// `true` on a probe, whose reply says whether a refresh is needed instead of reading; `None`
    /// (omitted from the wire) otherwise.
    #[serde(rename = "try", skip_serializing_if = "Option::is_none")]
    pub probe: Option<bool>,
}

/// Requests an RFID read of every slot of one AMS unit, as BambuStudio does for an AMS 3P.
///
/// Single-source (BambuStudio `MachineObject::command_ams_read_all` and
/// `DevAmsRfidRefreshCtrl::PublishAutoRefresh`/`PublishProbe`); neither bambuddy nor ha-bambulab
/// sends it. No ack evidence, so it is not in `ACK_CORRELATED_COMMANDS`. Wire framing is
/// unverified on hardware.
pub type AmsGetSlotsRfidRequest = super::Print<AmsGetSlotsRfidPayload>;

impl AmsGetSlotsRfidRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ams_get_slots_rfid";

    /// Builds a request reading every slot of the unit at `ams_id` now (`mode: 1`).
    ///
    /// This is `command_ams_read_all(ams_id, 1)`, which BambuStudio's device page and its
    /// "Sync machine info" refresh send to each AMS 3P unit.
    pub fn read_all(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(ams_id, RFID_MODE_READ_ALL, None, sequence_id)
    }

    /// Builds the automatic refresh request, `mode: 0`, as `DevAmsRfidRefreshCtrl::PublishAutoRefresh` sends.
    ///
    /// BambuStudio sends it only to an AMS 3P whose `info` bit 32 is set, when its
    /// "filament tab auto read RFID" option is on and the printer is idle.
    pub fn auto_refresh(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(ams_id, RFID_MODE_AUTO, None, sequence_id)
    }

    /// Builds the probe, `mode: 0` with `try: true`, as `DevAmsRfidRefreshCtrl::PublishProbe` sends.
    ///
    /// BambuStudio reads the reply's `result` (`"success"` means a refresh is needed, `"fail"`
    /// that none is) and ignores anything else.
    pub fn probe(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(ams_id, RFID_MODE_AUTO, Some(true), sequence_id)
    }

    fn build(
        ams_id: i32,
        mode: i32,
        probe: Option<bool>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            print: AmsGetSlotsRfidPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                ams_id,
                mode,
                probe,
            },
        }
    }
}

/// One of the AMS options `ams_user_setting` carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmsUserOption {
    /// Read RFID tags when the printer starts (`startup_read_option`).
    ReadOnStartup,
    /// Read the RFID tag when a spool is inserted (`tray_read_option`).
    ReadOnInsert,
    /// Update the remaining filament capacity (`calibrate_remain_flag`).
    UpdateRemaining,
}

/// Sets the AMS-wide RFID-read and remaining-capacity options.
#[derive(Debug, Clone, Serialize)]
pub struct AmsUserSettingPayload {
    /// Wire command name, always `"ams_user_setting"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Always `-1`, meaning every AMS, as BambuStudio sends.
    pub ams_id: i32,
    /// Read RFID tags on startup.
    pub startup_read_option: bool,
    /// Read the RFID tag when a spool is inserted.
    pub tray_read_option: bool,
    /// Update the remaining filament capacity.
    pub calibrate_remain_flag: bool,
    /// Read RFID when the filament tab is opened; `None` (omitted from the wire) unless
    /// [`AmsUserSettingRequest::with_filament_tab_auto_read_rfid`] is called.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament_tab_auto_read_rfid: Option<bool>,
}

/// Sets all of the AMS's user options in one command.
///
/// The command always carries the three base options together, so changing one means sending
/// the other two as well. Single-source (BambuStudio `MachineObject::command_ams_user_settings`);
/// neither bambuddy nor ha-bambulab sends it. No ack evidence, so it is not in
/// `ACK_CORRELATED_COMMANDS`. Wire framing is unverified on hardware.
pub type AmsUserSettingRequest = super::Print<AmsUserSettingPayload>;

/// `ams_user_setting` `ams_id` meaning every AMS (`command_ams_user_settings`).
const AMS_USER_SETTING_ALL_AMS: i32 = -1;

impl AmsUserSettingRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ams_user_setting";

    /// Builds a request setting the three base options, leaving `filament_tab_auto_read_rfid` off the wire.
    pub fn new(
        startup_read_option: bool,
        tray_read_option: bool,
        calibrate_remain_flag: bool,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            print: AmsUserSettingPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                ams_id: AMS_USER_SETTING_ALL_AMS,
                startup_read_option,
                tray_read_option,
                calibrate_remain_flag,
                filament_tab_auto_read_rfid: None,
            },
        }
    }

    /// Adds `filament_tab_auto_read_rfid`, which BambuStudio sends only for that checkbox.
    ///
    /// Which units honour it is `info` bit 32 of the AMS unit (`DevAms::SupportsFilamentTabAutoReadRfid`);
    /// the printer-wide `print.cfg` bit 54 reports its current value, not support.
    #[must_use]
    pub fn with_filament_tab_auto_read_rfid(mut self, enabled: bool) -> Self {
        self.print.filament_tab_auto_read_rfid = Some(enabled);
        self
    }
}

/// Triggers filament load or unload sequences on physical AMS units or virtual external spools [REF-AMS-MAP].
#[derive(Debug, Clone, Serialize)]
pub struct AmsChangeFilamentPayload {
    /// Wire command name, always `"ams_change_filament"`.
    pub command: &'static str,
    /// Target AMS unit index (or external-spool address per the caller's convention).
    pub ams_id: i32,
    /// Target slot index within the AMS unit.
    pub slot_id: i32,
    /// Load/unload destination slot, derived by [`AmsChangeFilamentRequest::load`]/`unload` —
    /// see there.
    pub target: i32,
    /// Current nozzle temperature (-1 = let firmware decide).
    pub curr_temp: i32,
    /// Target nozzle temperature (-1 = let firmware decide).
    pub tar_temp: i32,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Which hotend to feed — `0` = right/main, `1` = left/deputy. Omitted from the wire when
    /// `None`, matching BambuStudio, whose `MachineObject::command_ams_change_filament` takes
    /// it as an optional field and leaves it out unless a Filament Track Switch is fitted.
    ///
    /// **Required on a Filament Track Switch machine.** Without a switch each AMS is wired to
    /// exactly one hotend and the firmware derives the target from that binding, so naming it
    /// is redundant. With one fitted the situation inverts: every AMS reports its extruder as
    /// "not fixed" (`0xE`, see [`crate::types::telemetry::ExtruderInfo`]) and is plumbed into
    /// one of the switch's two inlets, from which it can reach either hotend — so a command
    /// naming neither extruder is **discarded in silence**. On an H2C that presents as load
    /// and unload simply doing nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extruder_id: Option<u8>,
    /// `Some(false)` to skip the printer's chamber-temperature check on a load; `None` (omitted
    /// from the wire) otherwise. Set by [`AmsChangeFilamentRequest::without_temper_check`].
    ///
    /// BambuStudio runs `check_chamber_soft_temp` before a load, comparing the chamber
    /// temperature with the filament's softening temperature minus 5 °C (43 °C for an unknown
    /// filament). After the user confirms the warning it re-sends with `temper_check: false`.
    /// Studio only ever writes `false`, never `true`. What the firmware does with the field is
    /// described only by Studio's own comments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temper_check: Option<bool>,
}

/// Loads or unloads filament from an AMS slot or external spool to the toolhead.
pub type AmsChangeFilamentRequest = super::Print<AmsChangeFilamentPayload>;

impl AmsChangeFilamentRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ams_change_filament";

    /// Builds a request loading slot `slot_id` of the unit at wire address `ams_id`.
    ///
    /// `target` is derived, never caller-supplied, per BambuStudio's
    /// `command_ams_change_filament` (`DeviceManager.cpp`): the `ams_id` itself for
    /// any unit at wire address 16 or above (an A2L's AMS Lite, AMS-HT, an external spool), or
    /// the flat global tray (`ams_id * 4 + slot_id`) for a standard unit. A caller-supplied
    /// `target` that didn't match was a real hardware misconfiguration risk (`07FF_8012` class);
    /// it mirrored `slot_id` only coincidentally, for `ams_id: 0`.
    ///
    /// `ams_id` is the *wire* address — an A2L's AMS Lite is `16` here, not the `6` telemetry
    /// reports. `PrinterClient::change_filament` validates the address and converts it.
    ///
    /// Pass `extruder_id: None` on any printer without a Filament Track Switch — see
    /// [`AmsChangeFilamentPayload::extruder_id`] for why an FTS machine requires it.
    pub fn load(
        ams_id: u8,
        slot_id: u8,
        temps: ChangeTemps,
        extruder_id: Option<u8>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        let target = if ams_id >= crate::ams::ids::AMS_LITE_ON_A2L_PHYSICAL_ID {
            ams_id
        } else {
            ams_id * crate::ams::ids::AMS_SLOTS_PER_UNIT + slot_id
        };
        Self::build(ams_id, slot_id, target, temps, extruder_id, sequence_id)
    }

    /// Builds a request unloading (retracting) the filament fed from the unit at wire address `ams_id`.
    ///
    /// `slot_id` and `target` are both the `255` unload sentinel, as in BambuStudio.
    pub fn unload(
        ams_id: u8,
        temps: ChangeTemps,
        extruder_id: Option<u8>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        let unload = crate::ams::ids::SLOT_UNLOAD;
        Self::build(ams_id, unload, unload, temps, extruder_id, sequence_id)
    }

    /// Builds a request unloading `slot` of a rack AMS unit (the AMS 3H) at wire address `ams_id`.
    ///
    /// Sends `target: 255` and `slot_id: 255 - slot`, the encoding BambuStudio's web device page
    /// uses for a real AMS slot (`PageFilament.cpp` `s_command_unload_filament`,
    /// `ViewModelActions.cpp` `command_unload_slot`); a plain `slot_id: 255` is read as "unload
    /// whatever is loaded" and does not retract that slot's feeder. Which models besides the H3C
    /// need this encoding is unrecorded; every other unit and external spools use
    /// [`unload`](Self::unload). A slot past the unit's own is the caller's to refuse, as
    /// `PrinterClient` does.
    pub fn unload_slot(
        ams_id: u8,
        slot: u8,
        temps: ChangeTemps,
        extruder_id: Option<u8>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        let unload = crate::ams::ids::SLOT_UNLOAD;
        Self::build(
            ams_id,
            unload - slot,
            unload,
            temps,
            extruder_id,
            sequence_id,
        )
    }

    /// Sets `temper_check: false`, so the printer skips its chamber-temperature check.
    ///
    /// See [`AmsChangeFilamentPayload::temper_check`] for what BambuStudio's check compares and
    /// when it sends this. Wire framing is unverified on hardware.
    #[must_use]
    pub fn without_temper_check(mut self) -> Self {
        self.print.temper_check = Some(false);
        self
    }

    fn build(
        ams_id: u8,
        slot_id: u8,
        target: u8,
        temps: ChangeTemps,
        extruder_id: Option<u8>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            print: AmsChangeFilamentPayload {
                command: Self::COMMAND,
                ams_id: i32::from(ams_id),
                slot_id: i32::from(slot_id),
                target: i32::from(target),
                curr_temp: temps.current,
                tar_temp: temps.target,
                sequence_id: sequence_id.into(),
                extruder_id,
                temper_check: None,
            },
        }
    }
}

/// One slot of a [`MultiSlotAmsChangeFilamentRequest`]'s `request_array`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MultiSlotChangeEntry {
    /// Wire AMS unit id.
    pub ams_id: i32,
    /// Slot as encoded for the direction: the plain slot on a load; on an unload `255 - slot` for a
    /// rack unit and the `255` sentinel for any other.
    pub slot_id: i32,
}

/// Loads or unloads several AMS slots in one `multi_slot_ams_change_filament` command.
#[derive(Debug, Clone, Serialize)]
pub struct MultiSlotAmsChangeFilamentPayload {
    /// Wire command name, always `"multi_slot_ams_change_filament"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// `true` to load the listed slots, `false` to unload them.
    pub is_load: bool,
    /// `Some(false)` to skip the chamber-temperature check; `None` (omitted) otherwise. See
    /// [`AmsChangeFilamentPayload::temper_check`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temper_check: Option<bool>,
    /// The slots to act on.
    pub request_array: Vec<MultiSlotChangeEntry>,
}

/// Loads or unloads several AMS slots at once, as BambuStudio's rack "Unload All" does.
pub type MultiSlotAmsChangeFilamentRequest = super::Print<MultiSlotAmsChangeFilamentPayload>;

impl MultiSlotAmsChangeFilamentRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "multi_slot_ams_change_filament";

    /// Builds a request loading each `(wire ams_id, local slot)` in `slots`, sent as the plain slot.
    ///
    /// Mirrors BambuStudio's `MachineObject::command_multi_slot_ams_change_filament`
    /// (`DeviceManager.cpp`), which falls back to `ams_change_filament` for a single slot; this
    /// builder does not, so a caller with one slot should use [`AmsChangeFilamentRequest`].
    ///
    /// **Wire framing is unverified on hardware.** See [`unload`](Self::unload) for the two
    /// shapes seen upstream.
    pub fn load(slots: &[(u8, u8)], sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(true, slots, sequence_id)
    }

    /// Builds a request unloading each `(wire ams_id, local slot)` in `slots`.
    ///
    /// Each `slot_id` is `255 - slot` for a rack unit
    /// (`is_rack_unit_id` in `src/ams/ids.rs`: `32` and `33`) and the plain `255`
    /// sentinel for any other unit, as BambuStudio's `command_multi_slot_ams_change_filament`
    /// encodes it.
    ///
    /// The shape is BambuStudio's: `command`, `sequence_id`, `is_load` and `request_array`, plus
    /// `temper_check` only when [`without_temper_check`](Self::without_temper_check) is called.
    /// The H3C's own touchscreen "Unload All", captured by bambuddy (`CAPTURED_UNLOAD_ALL` in
    /// `test_h3c_ams3h.py`), also adds `soft_temp: 0` to every entry and at the top level, and an
    /// explicit `temper_check: true`. This builder sends Studio's shape, not the touchscreen's.
    ///
    /// **Wire framing is unverified on hardware.**
    pub fn unload(slots: &[(u8, u8)], sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(false, slots, sequence_id)
    }

    /// Sets `temper_check: false`, so the printer skips its chamber-temperature check.
    ///
    /// See [`AmsChangeFilamentPayload::temper_check`].
    #[must_use]
    pub fn without_temper_check(mut self) -> Self {
        self.print.temper_check = Some(false);
        self
    }

    fn build(is_load: bool, slots: &[(u8, u8)], sequence_id: impl Into<ClampedTaskId>) -> Self {
        let unload = crate::ams::ids::SLOT_UNLOAD;
        let request_array = slots
            .iter()
            .map(|&(ams_id, slot)| {
                let slot_id = if is_load {
                    slot
                } else if crate::ams::ids::is_rack_unit_id(ams_id) {
                    unload - slot
                } else {
                    unload
                };
                MultiSlotChangeEntry {
                    ams_id: i32::from(ams_id),
                    slot_id: i32::from(slot_id),
                }
            })
            .collect();
        Self {
            print: MultiSlotAmsChangeFilamentPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                is_load,
                temper_check: None,
                request_array,
            },
        }
    }
}

/// The nozzle temperatures an `ams_change_filament` carries, °C; `-1` lets the firmware decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChangeTemps {
    /// Current nozzle temperature (`curr_temp`).
    pub current: i32,
    /// Target nozzle temperature (`tar_temp`).
    pub target: i32,
}

impl ChangeTemps {
    /// Both temperatures left to the firmware (`-1`).
    pub const FIRMWARE: Self = Self {
        current: -1,
        target: -1,
    };
}

/// Initiates or terminates dry-chamber heating cycles on AMS 2 Pro and AMS-HT units [REF-AMS-DRYER].
///
/// Field set and shapes rewritten to match the real wire protocol — confirmed
/// against BambuStudio's `DevDryer::CtrlStartDrying`/`CtrlStopDrying` (`DevDryer.cpp`, the
/// sole outbound `ams_filament_drying` constructor in the tree, with the unit and zone
/// filled by `DevDryer::FillCommandTarget`) and independently corroborated by bambuddy's `send_drying_command`
/// (`bambu_mqtt.py`, whose own comment cites real-hardware silent-rejection
/// incident #1447).
#[derive(Debug, Clone, Serialize)]
pub struct AmsFilamentDryingPayload {
    /// Wire command name, always `"ams_filament_drying"`.
    pub command: &'static str,
    /// Target AMS unit index.
    pub ams_id: i32,
    /// 1 = start drying (`OnTime`), 0 = stop drying (`Off`) — `DevAms::DryCtrlMode`.
    pub mode: i32,
    /// Filament material type being dried (e.g. "PA-CF").
    pub filament: String,
    /// Drying temperature (°C).
    pub temp: u32,
    /// Drying duration in **hours** (e.g., an 8-hour cycle = 8) — the wire field, unlike the
    /// old `dry_time`, is not in minutes.
    pub duration: u32,
    /// Target humidity (0 = firmware default / no target).
    pub humidity: u32,
    /// Whether to periodically rotate the tray during drying.
    pub rotate_tray: bool,
    /// Cooling temperature applied after the drying cycle completes.
    pub cooling_temp: u32,
    /// Always `false`: what `true` does is unknown, so nothing in this crate can set it.
    ///
    /// BambuStudio, bambuddy, ha-bambulab and bambu-printer-manager all send a constant `false`,
    /// and only the name suggests that `true` skips the insufficient-power check
    /// ([`DryBlockReason::InsufficientPower`](crate::types::telemetry::DryBlockReason::InsufficientPower)),
    /// which could overload the supply. Don't expose it without evidence of what the firmware does
    /// with it (`reference/05_materials_ams.md`, [REF-AMS-DRYER]).
    pub close_power_conflict: bool,
    /// The drying zone a start names; `None` (omitted from the wire) on a stop.
    ///
    /// BambuStudio writes `zone_id` on every start: `DevDryer::CtrlStartDrying` passes
    /// `zone_id.value_or(0)` to `DevDryer::FillCommandTarget`, so a unit without zones gets `0`;
    /// `DevDryer::CtrlStopDrying` passes none (`DevDryer.cpp`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<u8>,
    /// `1` when the target is the optional `ht` drying module rather than the AMS itself; `None`
    /// (omitted from the wire) otherwise.
    ///
    /// BambuStudio's `DevDryer::FillCommandTarget` adds `"is_ht": 1` when the dryer is the
    /// `DevHtDryerModule` (`DevDryer.cpp`), for the start and the stop alike, with `ams_id` the
    /// module's host AMS. **Not verified on hardware:** this changes wire framing, and no capture
    /// of an `ht`-targeted command exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_ht: Option<u8>,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// Starts or stops a filament drying cycle on an AMS unit with a built-in heater.
pub type AmsFilamentDryingRequest = super::Print<AmsFilamentDryingPayload>;

/// `ams_filament_drying` mode that starts a cycle (`DevAms::DryCtrlMode::OnTime`).
const DRYING_MODE_START: i32 = 1;
/// `ams_filament_drying` mode that stops a cycle (`DevAms::DryCtrlMode::Off`).
const DRYING_MODE_STOP: i32 = 0;
/// `is_ht` value that targets the `ht` drying module (`DevDryer::FillCommandTarget`).
const IS_HT_MODULE: u8 = 1;
/// `zone_id` a start carries when the module is the target: BambuStudio sends `0` instead of the
/// requested zone (`m_module ? 0 : *zone_id`).
const HT_MODULE_ZONE_ID: u8 = 0;

/// Everything a drying-cycle start carries besides the unit and the mode.
///
/// `Default` is the all-zero/empty set BambuStudio sends to stop a cycle; a start needs at
/// least `temp` and `duration_hours`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DryingParams {
    /// Filament material type being dried (e.g. "PA-CF").
    pub filament: String,
    /// Drying temperature (°C).
    pub temp: u32,
    /// Drying duration in whole hours.
    pub duration_hours: u32,
    /// Target humidity (0 = firmware default / no target).
    pub humidity: u32,
    /// Whether to periodically rotate the tray during drying.
    pub rotate_tray: bool,
    /// Cooling temperature applied after the cycle; BambuStudio sends the filament's
    /// softening temperature here.
    pub cooling_temp: u32,
    /// The zone to dry on a unit with several (the AMS 3H); `0` otherwise, as BambuStudio sends.
    pub zone_id: u8,
}

impl AmsFilamentDryingRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ams_filament_drying";

    /// Builds a request starting a drying cycle on the unit at `ams_id`.
    pub fn start(ams_id: i32, params: DryingParams, sequence_id: impl Into<ClampedTaskId>) -> Self {
        let zone_id = Some(params.zone_id);
        Self::build(
            ams_id,
            DRYING_MODE_START,
            params,
            zone_id,
            None,
            sequence_id,
        )
    }

    /// Builds a request starting a drying cycle on the `ht` module hosted by the AMS at `ams_id`.
    ///
    /// Adds `is_ht: 1` and forces `zone_id` to `0` whatever `params.zone_id` holds, as
    /// BambuStudio's `DevDryer::FillCommandTarget` does for a module. Wire framing unverified on
    /// hardware.
    pub fn start_on_ht_module(
        ams_id: i32,
        params: DryingParams,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self::build(
            ams_id,
            DRYING_MODE_START,
            params,
            Some(HT_MODULE_ZONE_ID),
            Some(IS_HT_MODULE),
            sequence_id,
        )
    }

    /// Builds a request stopping the drying cycle on the `ht` module hosted by the AMS at `ams_id`.
    ///
    /// A stop carries no `zone_id` but does carry `is_ht: 1` (`DevDryer::CtrlStopDrying` calls
    /// `FillCommandTarget` with no zone). Wire framing unverified on hardware.
    pub fn stop_on_ht_module(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(
            ams_id,
            DRYING_MODE_STOP,
            DryingParams::default(),
            None,
            Some(IS_HT_MODULE),
            sequence_id,
        )
    }

    /// Builds a request stopping the drying cycle on the unit at `ams_id`.
    ///
    /// Mirrors BambuStudio's `DevDryer::CtrlStopDrying` (`DevDryer.cpp`): every field
    /// but the unit and mode zeroed.
    pub fn stop(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(
            ams_id,
            DRYING_MODE_STOP,
            DryingParams::default(),
            None,
            None,
            sequence_id,
        )
    }

    fn build(
        ams_id: i32,
        mode: i32,
        params: DryingParams,
        zone_id: Option<u8>,
        is_ht: Option<u8>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            print: AmsFilamentDryingPayload {
                command: Self::COMMAND,
                ams_id,
                mode,
                filament: params.filament,
                temp: params.temp,
                duration: params.duration_hours,
                humidity: params.humidity,
                rotate_tray: params.rotate_tray,
                cooling_temp: params.cooling_temp,
                close_power_conflict: false,
                zone_id,
                is_ht,
                sequence_id: sequence_id.into(),
            },
        }
    }
}

/// `refill` `version` of every command but the one-shot group edit.
const REFILL_VERSION: i32 = 0;
/// `refill` `version` of the edit that creates a group in one shot (BambuStudio `kMqttEditByQueneVersion`).
const REFILL_VERSION_EDIT_BY_QUEUE: i32 = 1;
/// `refill_command` that drops a group's manually added members.
const REFILL_COMMAND_RESET: i32 = 1;
/// `refill_command` that edits a group.
const REFILL_COMMAND_EDIT: i32 = 3;
/// `refill_command` that asks which slots may start a group.
const REFILL_COMMAND_QUERY: i32 = 5;
/// `refill_command` that asks which slots may join a group once one is picked.
const REFILL_COMMAND_QUERY_NEXT: i32 = 6;

/// A `refill` command's `pos`: one packed slot, or the members of a group created in one shot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum RefillPos {
    /// One packed slot, `(ams_id << 8) | slot_id`.
    One(u16),
    /// The packed slots that follow the head of a group created by version 1.
    Many(Vec<u16>),
}

/// Reads or edits the AMS refill groups, whichever the `refill_command` selects.
#[derive(Debug, Clone, Serialize)]
pub struct RefillPayload {
    /// Wire command name, always `"refill"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire, which pairs the reply with it.
    pub sequence_id: ClampedTaskId,
    /// `0`, or `1` for the one-shot group edit.
    pub version: i32,
    /// `1` reset, `3` edit, `5` query, `6` query next.
    pub refill_command: i32,
    /// The group to reset (reset only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_tag: Option<String>,
    /// The slot to move (edit), or the group's other members (version 1 edit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pos: Option<RefillPos>,
    /// The slot to link `pos` to (edit), the group's head (version 1 edit), or the slot picked so far (query next).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_pos: Option<u16>,
    /// Whether `pos` becomes the chain's head (edit only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub as_head: Option<bool>,
}

/// Requests a read or an edit of the AMS refill groups, as BambuStudio's refill manager sends.
///
/// Single-source (BambuStudio `DevFilaAutoRefillMgrCtrl.cpp`); neither bambuddy nor ha-bambulab
/// sends it, and no request or reply was ever captured. In `ACK_CORRELATED_COMMANDS`, on
/// BambuStudio's reply matching alone. The reply carries an integer `result`, not `"success"`,
/// so it is the answer: decode it with [`RefillReply::from_reply`], not the event's outcome.
/// [`PrinterClient::refill_query`](crate::client::PrinterClient::refill_query) matches it by
/// `sequence_id`. Wire framing is unverified on hardware.
pub type RefillRequest = super::Print<RefillPayload>;

impl RefillRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "refill";

    /// Builds a reset of the group named `group_tag` (`RefillInfo[].tag`).
    ///
    /// BambuStudio's comment says it drops the manually added members only, keeping the ones
    /// the printer linked itself.
    pub fn reset(group_tag: &str, sequence_id: impl Into<ClampedTaskId>) -> Self {
        let mut request = Self::build(REFILL_VERSION, REFILL_COMMAND_RESET, sequence_id);
        request.print.group_tag = Some(group_tag.into());
        request
    }

    /// Builds an edit linking `pos` to `to_pos`, making `pos` the chain's head when `as_head`.
    ///
    /// BambuStudio's conventions (`DevFilaAutoRefillMgr`): `pos == to_pos` with `as_head` opens a
    /// new chain on that slot, `pos == to_pos` without it unlinks the slot, and `as_head` false
    /// with two slots appends `to_pos` after `pos`.
    pub fn edit(
        pos: RefillSlot,
        to_pos: RefillSlot,
        as_head: bool,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        let mut request = Self::build(REFILL_VERSION, REFILL_COMMAND_EDIT, sequence_id);
        request.print.pos = Some(RefillPos::One(pos.pos()));
        request.print.to_pos = Some(to_pos.pos());
        request.print.as_head = Some(as_head);
        request
    }

    /// Builds the version 1 edit that creates a group in one shot: `head` in `to_pos`, `members` in a `pos` array.
    ///
    /// BambuStudio's `CtrlEditByQuene` (its spelling), used for a group of more than one slot.
    pub fn edit_by_queue(
        head: RefillSlot,
        members: &[RefillSlot],
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        let mut request = Self::build(
            REFILL_VERSION_EDIT_BY_QUEUE,
            REFILL_COMMAND_EDIT,
            sequence_id,
        );
        request.print.to_pos = Some(head.pos());
        request.print.pos = Some(RefillPos::Many(
            members.iter().map(|slot| slot.pos()).collect(),
        ));
        request
    }

    /// Builds the query for the slots that may start a group.
    pub fn query(sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(REFILL_VERSION, REFILL_COMMAND_QUERY, sequence_id)
    }

    /// Builds the query for the slots that may join a group once `to` has been picked.
    pub fn query_next(to: RefillSlot, sequence_id: impl Into<ClampedTaskId>) -> Self {
        let mut request = Self::build(REFILL_VERSION, REFILL_COMMAND_QUERY_NEXT, sequence_id);
        request.print.to_pos = Some(to.pos());
        request
    }

    fn build(version: i32, refill_command: i32, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            print: RefillPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                version,
                refill_command,
                group_tag: None,
                pos: None,
                to_pos: None,
                as_head: None,
            },
        }
    }
}

/// The integer `result` a `refill` reply carries (BambuStudio `DevFilaRefillAckResult`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefillResult {
    /// `0`: done.
    Success,
    /// `1`: done, with a warning.
    SuccessWithWarning,
    /// `-1`: the printer could not parse the request.
    RequestParseFailed,
    /// `-2`: the auto-refill switch is off.
    AutoRefillDisabled,
    /// `-3`: `pos`, `to_pos` or `group_tag` is invalid.
    InvalidArgument,
    /// `-4`: the slot cannot be operated.
    SlotNotOperable,
    /// `-5`: the slot is empty.
    EmptySlot,
    /// `-6`: the group head or target chain could not be configured.
    HeadConfigureFailed,
}

impl RefillResult {
    /// Maps a wire `result`, or `None` for a code BambuStudio doesn't know.
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Success),
            1 => Some(Self::SuccessWithWarning),
            -1 => Some(Self::RequestParseFailed),
            -2 => Some(Self::AutoRefillDisabled),
            -3 => Some(Self::InvalidArgument),
            -4 => Some(Self::SlotNotOperable),
            -5 => Some(Self::EmptySlot),
            -6 => Some(Self::HeadConfigureFailed),
            _ => None,
        }
    }

    /// The wire `result`.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Success => 0,
            Self::SuccessWithWarning => 1,
            Self::RequestParseFailed => -1,
            Self::AutoRefillDisabled => -2,
            Self::InvalidArgument => -3,
            Self::SlotNotOperable => -4,
            Self::EmptySlot => -5,
            Self::HeadConfigureFailed => -6,
        }
    }

    /// Whether the printer accepted the command: `0` and `1`.
    #[must_use]
    pub const fn is_success(self) -> bool {
        matches!(self, Self::Success | Self::SuccessWithWarning)
    }

    /// BambuStudio's own wording for the code.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::SuccessWithWarning => "success with warning",
            Self::RequestParseFailed => "request parse failed",
            Self::AutoRefillDisabled => "auto-refill switch is off",
            Self::InvalidArgument => "invalid pos, to_pos, or group_tag",
            Self::SlotNotOperable => "slot cannot be operated",
            Self::EmptySlot => "cannot operate an empty slot",
            Self::HeadConfigureFailed => "failed to configure group head or target chain",
        }
    }
}

impl core::fmt::Display for RefillResult {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{} ({})", self.message(), self.code())
    }
}

/// How a blocked slot may still be used when building a group (BambuStudio `DevFilaRefillBlockLevel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RefillBlockLevel {
    /// Nothing blocks the slot.
    Available,
    /// The slot may be used after a warning.
    Warning,
    /// The slot may not be used.
    Disabled,
}

/// Why a query reported a slot as blocked (BambuStudio `DevFilaRefillBlockCode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefillBlockCode {
    /// `1`: the slot is empty.
    EmptySlot,
    /// `2`: the feed channel is invalid.
    InvalidFeedChannel,
    /// `3`: the toolhead is disconnected.
    ToolheadDisconnected,
    /// `4`: the toolhead is not a nozzle.
    ToolheadIsNotNozzle,
    /// `5`: the tool-rack slot is not calibrated.
    ToolRackSlotNotCalibrated,
    /// `6`: the filament is not loaded to the extruder.
    FilamentNotLoadedToExtruder,
    /// `7`: hidden by a nozzle exclusion.
    HiddenByNozzleExclusion,
    /// `8`: the filament identity is unavailable.
    FilamentIdentityUnavailable,
    /// `9`: the slot is already in another chain.
    AlreadyInAnotherChain,
    /// `10`: the printer assigned the slot to another chain itself.
    AutoAssignedToAnotherChain,
    /// `20`: the source filament's tag is unknown.
    SourceFilamentTagUnknown,
    /// `21`: the target position is duplicated.
    DuplicateTargetPosition,
    /// `22`: the nozzle diameter differs.
    NozzleDiameterMismatch,
    /// `23`: the nozzle flow differs.
    NozzleFlowMismatch,
    /// `24`: the custom filament was not found.
    CustomFilamentNotFound,
    /// `25`: the filament category differs.
    FilamentCategoryMismatch,
    /// `26`: the support property differs.
    SupportPropertyMismatch,
    /// `27`: the nozzle is not calibrated (a warning).
    NozzleNotCalibrated,
    /// `28`: the filament subtype differs (a warning).
    FilamentSubtypeMismatch,
    /// `29`: layer lines would be visible (a warning).
    VisibleLayerLines,
    /// `30`: the nozzle information is unknown.
    NozzleInfoUnknown,
    /// A code BambuStudio has no name for; it classifies it as disabling.
    Unknown(i32),
}

impl RefillBlockCode {
    /// Maps a wire `block` other than `0` (which means available and is never reported as blocked).
    #[must_use]
    pub const fn from_code(code: i32) -> Self {
        match code {
            1 => Self::EmptySlot,
            2 => Self::InvalidFeedChannel,
            3 => Self::ToolheadDisconnected,
            4 => Self::ToolheadIsNotNozzle,
            5 => Self::ToolRackSlotNotCalibrated,
            6 => Self::FilamentNotLoadedToExtruder,
            7 => Self::HiddenByNozzleExclusion,
            8 => Self::FilamentIdentityUnavailable,
            9 => Self::AlreadyInAnotherChain,
            10 => Self::AutoAssignedToAnotherChain,
            20 => Self::SourceFilamentTagUnknown,
            21 => Self::DuplicateTargetPosition,
            22 => Self::NozzleDiameterMismatch,
            23 => Self::NozzleFlowMismatch,
            24 => Self::CustomFilamentNotFound,
            25 => Self::FilamentCategoryMismatch,
            26 => Self::SupportPropertyMismatch,
            27 => Self::NozzleNotCalibrated,
            28 => Self::FilamentSubtypeMismatch,
            29 => Self::VisibleLayerLines,
            30 => Self::NozzleInfoUnknown,
            other => Self::Unknown(other),
        }
    }

    /// The wire `block`.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::EmptySlot => 1,
            Self::InvalidFeedChannel => 2,
            Self::ToolheadDisconnected => 3,
            Self::ToolheadIsNotNozzle => 4,
            Self::ToolRackSlotNotCalibrated => 5,
            Self::FilamentNotLoadedToExtruder => 6,
            Self::HiddenByNozzleExclusion => 7,
            Self::FilamentIdentityUnavailable => 8,
            Self::AlreadyInAnotherChain => 9,
            Self::AutoAssignedToAnotherChain => 10,
            Self::SourceFilamentTagUnknown => 20,
            Self::DuplicateTargetPosition => 21,
            Self::NozzleDiameterMismatch => 22,
            Self::NozzleFlowMismatch => 23,
            Self::CustomFilamentNotFound => 24,
            Self::FilamentCategoryMismatch => 25,
            Self::SupportPropertyMismatch => 26,
            Self::NozzleNotCalibrated => 27,
            Self::FilamentSubtypeMismatch => 28,
            Self::VisibleLayerLines => 29,
            Self::NozzleInfoUnknown => 30,
            Self::Unknown(code) => code,
        }
    }

    /// How BambuStudio classifies the code: `27..=29` warn, every other reported code disables.
    #[must_use]
    pub const fn level(self) -> RefillBlockLevel {
        match self.code() {
            27..=29 => RefillBlockLevel::Warning,
            _ => RefillBlockLevel::Disabled,
        }
    }
}

/// A `refill` reply, the whole `print` message.
#[derive(Debug, Clone, Deserialize)]
pub struct RefillResponse {
    /// The reply's `print` object.
    pub print: RefillReply,
}

/// The `print` object of a `refill` reply.
#[derive(Debug, Clone, Deserialize)]
pub struct RefillReply {
    /// Wire command name, `"refill"`.
    pub command: String,
    /// The request's `sequence_id`, which pairs the reply with it.
    #[serde(deserialize_with = "deserialize_permissive_string")]
    pub sequence_id: String,
    /// The `refill_command` the reply answers; BambuStudio requires `5` or `6` before reading a query's `blocked`.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub refill_command: Option<i32>,
    /// The integer verdict; decode it with [`result_code`](Self::result_code).
    ///
    /// Read through the crate's permissive integer reader, which also takes a decimal string;
    /// BambuStudio accepts only a JSON integer.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub result: Option<i32>,
    /// A query's blocked slots; an entry that isn't an object with integer `pos` and `block` is dropped, as BambuStudio does.
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    pub blocked: Vec<RefillBlocked>,
}

/// One entry of a query reply's `blocked` array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct RefillBlocked {
    /// The packed slot, `(ams_id << 8) | slot_id`.
    pub pos: i64,
    /// The block code; `0` means available.
    pub block: i64,
}

/// A slot a query reported as blocked, with every distinct reason the printer gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefillQuerySlot {
    /// The slot, the A2L-attached AMS Lite normalized to id `6`.
    pub slot: RefillSlot,
    /// The reasons, in the order reported.
    pub blocks: Vec<RefillBlockCode>,
}

impl RefillQuerySlot {
    /// The most severe level among the reasons.
    #[must_use]
    pub fn level(&self) -> RefillBlockLevel {
        self.blocks
            .iter()
            .map(|block| block.level())
            .max()
            .unwrap_or(RefillBlockLevel::Available)
    }
}

/// What a query or query-next reply says, decoded.
///
/// Only slots the printer reported as blocked are listed; every other slot is available.
/// BambuStudio seeds its own result with every slot of the AMS units it knows and drops a
/// `blocked` entry for a slot outside them; this type has no such list, so it keeps every entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefillQueryResult {
    /// The reply's verdict, [`RefillResult::Success`] or [`RefillResult::SuccessWithWarning`].
    pub result: RefillResult,
    /// The blocked slots.
    pub blocked: Vec<RefillQuerySlot>,
}

impl RefillQueryResult {
    /// The reasons `slot` is blocked, empty when it is available.
    ///
    /// An A2L-attached AMS Lite is found by either id, `6` or its physical `16`.
    #[must_use]
    pub fn blocks_of(&self, slot: RefillSlot) -> &[RefillBlockCode] {
        let slot = slot.normalized();
        self.blocked
            .iter()
            .find(|entry| entry.slot == slot)
            .map_or(&[], |entry| entry.blocks.as_slice())
    }
}

impl RefillReply {
    /// Reads a `refill` reply out of a report-topic payload.
    ///
    /// Works on the payload of a `TelemetryEvent::Command` message and of a
    /// `TelemetryEvent::Unknown` one alike. The event's `CommandOutcome` is not this reply's
    /// verdict: `result` is an integer, which the outcome decoder doesn't read. Decide with
    /// [`verdict`](Self::verdict) or [`query_verdict`](Self::query_verdict).
    ///
    /// - `None`: the payload is not a reply to this command (another or no `command`, or not JSON).
    /// - `Some(Err(Error::Serialization(_)))`: it names this command but doesn't parse.
    /// - `Some(Ok(_))`: parsed.
    ///
    /// The `sequence_id` is not checked; matching a reply to a request is the command handle's job.
    #[must_use]
    pub fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>> {
        let value: serde_json::Value = serde_json::from_slice(payload).ok()?;
        if value.get("print")?.get("command")?.as_str()? != RefillRequest::COMMAND {
            return None;
        }
        Some(
            serde_json::from_value::<RefillResponse>(value)
                .map(|resp| resp.print)
                .map_err(|e| {
                    Error::Serialization(format!("{} reply: {e}", RefillRequest::COMMAND).into())
                }),
        )
    }

    /// Decodes an edit reply's `result`, failing for a refusal or a code BambuStudio doesn't know.
    ///
    /// # Errors
    ///
    /// [`Error::ProtocolViolation`] for a refusal, an unknown code or a reply with no integer
    /// `result`.
    pub fn verdict(&self) -> Result<RefillResult, Error> {
        match (self.result, self.result_code()) {
            (_, Some(result)) if result.is_success() => Ok(result),
            (_, Some(result)) => Err(Error::ProtocolViolation(
                format!("refill refused: {result}").into(),
            )),
            (Some(code), None) => Err(Error::ProtocolViolation(
                format!("refill reply carries an unknown result {code}").into(),
            )),
            (None, None) => Err(Error::ProtocolViolation(
                "refill reply carries no integer result".into(),
            )),
        }
    }

    /// Decodes a query reply, refusing a failed one or one that doesn't answer a query.
    ///
    /// # Errors
    ///
    /// As [`verdict`](Self::verdict), plus [`Error::ProtocolViolation`] when the reply isn't a
    /// query result (its `refill_command` isn't `5` or `6`).
    pub fn query_verdict(&self) -> Result<RefillQueryResult, Error> {
        self.verdict()?;
        self.query_result().ok_or_else(|| {
            Error::ProtocolViolation(
                format!(
                    "refill reply is not a query result (refill_command {:?})",
                    self.refill_command
                )
                .into(),
            )
        })
    }

    /// The decoded `result`, `None` when it is absent or a code BambuStudio doesn't know.
    #[must_use]
    pub fn result_code(&self) -> Option<RefillResult> {
        RefillResult::from_code(self.result?)
    }

    /// Decodes a query or query-next reply's `blocked` array, as BambuStudio's `ParseQueryResult` does.
    ///
    /// `None` unless `refill_command` is `5` or `6` and `result` is a success. An entry with a
    /// `pos` outside `0..=65535` or a `block` of `0` or outside `i32` is dropped.
    #[must_use]
    pub fn query_result(&self) -> Option<RefillQueryResult> {
        if !matches!(
            self.refill_command,
            Some(REFILL_COMMAND_QUERY | REFILL_COMMAND_QUERY_NEXT)
        ) {
            return None;
        }
        let result = self.result_code().filter(|result| result.is_success())?;
        let mut blocked: Vec<RefillQuerySlot> = Vec::new();
        for entry in &self.blocked {
            let (Ok(pos), Ok(block)) = (u16::try_from(entry.pos), i32::try_from(entry.block))
            else {
                continue;
            };
            if block == 0 {
                continue;
            }
            let slot = RefillSlot::from_pos(u32::from(pos)).normalized();
            let code = RefillBlockCode::from_code(block);
            match blocked.iter_mut().find(|known| known.slot == slot) {
                Some(known) if known.blocks.contains(&code) => {}
                Some(known) => known.blocks.push(code),
                None => blocked.push(RefillQuerySlot {
                    slot,
                    blocks: core::iter::once(code).collect(),
                }),
            }
        }
        Some(RefillQueryResult { result, blocked })
    }
}

#[cfg(test)]
mod set_filament_weight_tests {
    use super::*;

    #[test]
    fn test_set_filament_weight_request_json() {
        let request = SetFilamentWeightRequest::new(2, 3, 1000, 750, 10030).unwrap();
        assert_eq!(
            serde_json::to_vec(&request).unwrap(),
            br#"{"print":{"command":"set_filament_weight","sequence_id":"10030","ams_id":2,"slot_id":3,"total":1000,"remain":750,"src_id":1}}"#
        );
    }

    #[test]
    fn test_set_filament_weight_accepts_the_bounds() {
        let (min, max) = (FILAMENT_WEIGHT_MIN_GRAMS, FILAMENT_WEIGHT_MAX_GRAMS);
        assert!(SetFilamentWeightRequest::new(0, 0, min, min, 1u64).is_ok());
        assert!(SetFilamentWeightRequest::new(0, 0, max, max, 1u64).is_ok());
        // remain == total is allowed; only remain > total is refused.
        assert!(SetFilamentWeightRequest::new(0, 0, 500, 500, 1u64).is_ok());
    }

    #[test]
    fn test_set_filament_weight_refuses_each_broken_rule() {
        let (min, max) = (FILAMENT_WEIGHT_MIN_GRAMS, FILAMENT_WEIGHT_MAX_GRAMS);
        let refused = [
            // remain > total
            (1000, 1001),
            // remain below the minimum, including BambuStudio's "-1: not provided"
            (1000, min - 1),
            (1000, -1),
            // remain above the maximum (also exceeds total)
            (max + 1, max + 1),
            // total outside the range with a valid remain
            (min - 1, min),
            (max + 1, 500),
            (0, 0),
        ];
        for (total, remain) in refused {
            let result = SetFilamentWeightRequest::new(0, 0, total, remain, 1u64);
            assert!(
                matches!(result, Err(Error::InvalidArgument(_))),
                "total {total}, remain {remain} must be refused"
            );
        }
    }
}
