//! AMS telemetry types (tray slots, units, dry settings, virtual trays).

#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::loose::{
    deserialize_permissive_opt_bool, deserialize_permissive_opt_f64,
    deserialize_permissive_opt_int, deserialize_permissive_opt_string,
};
use super::merge::{Mergeable, keep_new, merge_keyed, merge_opt};
use super::refill::{
    deserialize_lenient_nullable_vec, deserialize_lenient_vec, deserialize_string_only,
};
use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

/// Normalizes `AmsUnit::id` on the way in, so the whole crate addresses one id per unit.
///
/// The only id this rewrites is an A2L-attached AMS Lite's physical 16, which becomes 6 — see
/// [`crate::ams::normalize_ams_unit_id`] for why, and for where the physical id is restored.
/// A non-numeric id is passed through untouched rather than rejected: this field is a
/// `String` on the wire and failing here would discard the entire telemetry frame.
fn deserialize_normalized_ams_unit_id<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    match raw.trim().parse::<u8>() {
        Ok(id) => {
            let normalized = crate::ams::normalize_ams_unit_id(id);
            if normalized == id {
                Ok(raw)
            } else {
                #[cfg(not(feature = "std"))]
                use alloc::string::ToString;
                Ok(normalized.to_string())
            }
        }
        Err(_) => Ok(raw),
    }
}

/// One `zone_slots` entry as it may arrive: an integer, a numeric string, or something else.
#[derive(Deserialize)]
#[serde(untagged)]
enum ZoneSlotValue {
    Int(i64),
    Str(String),
    Other(serde::de::IgnoredAny),
}

/// Reads `zone_slots`, keeping the entries that are a slot number in either wire spelling.
fn deserialize_zone_slots<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
where
    D: Deserializer<'de>,
{
    // A non-array (or null) reads as no slots, like an entry of the wrong shape.
    let raw = deserialize_lenient_vec::<_, ZoneSlotValue>(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|slot| match slot {
            ZoneSlotValue::Int(i) => u8::try_from(i).ok(),
            ZoneSlotValue::Str(s) => s.trim().parse().ok(),
            ZoneSlotValue::Other(_) => None,
        })
        .collect())
}

/// Per-slot filament-change step code. Mirrors BambuStudio's `DevFilamentStep` enum
/// (`DevDefs.h`) — used to type `AmsStatusReport.cfs`. `CheckPosition` covers both `0x08`
/// wire values (`STEP_CHECK_POSITION`/`STEP_CONFIRM_EXTRUDED` share the same discriminant in
/// the source enum). `Unknown` preserves any other raw value rather than failing to decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "i64", into = "i64")]
pub enum AmsFilamentStep {
    /// No filament-change activity in progress.
    Idle,
    /// Change sequence paused.
    Pause,
    /// Heating the nozzle before the change.
    HeatNozzle,
    /// Cutting the current filament.
    CutFilament,
    /// Retracting the current filament out of the toolhead.
    PullCurrFilament,
    /// Feeding the new filament toward the toolhead.
    PushNewFilament,
    /// Grabbing the new filament at the AMS slot.
    GrabNewFilament,
    /// Purging leftover old filament from the nozzle.
    PurgeOldFilament,
    /// Verifying filament position (wire value `0x08`, shared with `STEP_CONFIRM_EXTRUDED`).
    CheckPosition,
    /// Switching to a different extruder (IDEX).
    SwitchExtruder,
    /// Switching to a different hotend (tool-changer).
    SwitchHotend,
    /// Cooling the filament inside the AMS unit.
    AmsFilaCooling,
    /// Pushing filament into the tool-changer switcher.
    PushSwitcherFila,
    /// Pulling filament out of the tool-changer switcher.
    PullSwitcherFila,
    /// Switching the tool-changer's active position.
    SwitcherSwitch,
    /// Pulling several filaments back in one batch (BambuStudio: "Batch pull back the filaments").
    BatchPullFila,
    /// Nesting the print tool (BambuStudio: "Nesting PrintTool").
    NestingPrintTool,
    /// Purging filament (BambuStudio: "Purge filament").
    PurgeFilament,
    /// Purging residual filament (BambuStudio: "Purge Residual Filament").
    PurgeRemainFilament,
    /// Any wire value not covered by a named variant, preserved verbatim.
    Unknown(i64),
}

/// Wire code of every named [`AmsFilamentStep`], the single table both conversions read.
const FILAMENT_STEP_CODES: [(i64, AmsFilamentStep); 19] = [
    (0x00, AmsFilamentStep::Idle),
    (0x01, AmsFilamentStep::Pause),
    (0x02, AmsFilamentStep::HeatNozzle),
    (0x03, AmsFilamentStep::CutFilament),
    (0x04, AmsFilamentStep::PullCurrFilament),
    (0x05, AmsFilamentStep::PushNewFilament),
    (0x06, AmsFilamentStep::GrabNewFilament),
    (0x07, AmsFilamentStep::PurgeOldFilament),
    (0x08, AmsFilamentStep::CheckPosition),
    (0x09, AmsFilamentStep::SwitchExtruder),
    (0x0A, AmsFilamentStep::SwitchHotend),
    (0x0B, AmsFilamentStep::AmsFilaCooling),
    (0x0C, AmsFilamentStep::PushSwitcherFila),
    (0x0D, AmsFilamentStep::PullSwitcherFila),
    (0x0E, AmsFilamentStep::SwitcherSwitch),
    (0x0F, AmsFilamentStep::BatchPullFila),
    (0x10, AmsFilamentStep::NestingPrintTool),
    (0x11, AmsFilamentStep::PurgeFilament),
    (0x12, AmsFilamentStep::PurgeRemainFilament),
];

impl From<i64> for AmsFilamentStep {
    fn from(raw: i64) -> Self {
        FILAMENT_STEP_CODES
            .iter()
            .find(|(code, _)| *code == raw)
            .map_or(Self::Unknown(raw), |&(_, step)| step)
    }
}

impl From<AmsFilamentStep> for i64 {
    fn from(step: AmsFilamentStep) -> Self {
        match step {
            AmsFilamentStep::Unknown(raw) => raw,
            named => FILAMENT_STEP_CODES
                .iter()
                .find(|(_, s)| *s == named)
                .map(|&(code, _)| code)
                .expect("every named AmsFilamentStep is in FILAMENT_STEP_CODES"),
        }
    }
}

/// A row of step codes, or anything else.
#[derive(Deserialize)]
#[serde(untagged)]
enum StepRow {
    Steps(Vec<AmsFilamentStep>),
    Other(IgnoredAny),
}

/// The `cfs_m` value: a list of rows, or anything else.
#[derive(Deserialize)]
#[serde(untagged)]
enum StepMatrix {
    Rows(Vec<StepRow>),
    Other(IgnoredAny),
}

/// Reads `cfs_m`, a row that isn't a list of integers as an empty row and a non-list as no rows.
///
/// BambuStudio reads the whole value with `DevJsonValParser::GetVal`, which turns any type
/// mismatch into an empty list (`DevFilaSystemParser::ParseV1_0`). A row is kept, empty, rather
/// than dropped, because a row's position is the printer's sub-step it belongs to.
fn deserialize_cfs_m<'de, D>(deserializer: D) -> Result<Option<Vec<Vec<AmsFilamentStep>>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Some(match StepMatrix::deserialize(deserializer)? {
        StepMatrix::Rows(rows) => rows
            .into_iter()
            .map(|row| match row {
                StepRow::Steps(steps) => steps,
                StepRow::Other(_) => Vec::new(),
            })
            .collect(),
        StepMatrix::Other(_) => Vec::new(),
    }))
}

/// Reads `csl`/`cs`, the slots currently changing filament, dropping an entry that isn't an integer.
fn deserialize_slot_codes<'de, D>(deserializer: D) -> Result<Option<Vec<i32>>, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_lenient_vec(deserializer).map(Some)
}

/// Reads a tray's `print_status`, an integer or a decimal string, as an [`AmsTrayPrintStatus`].
fn deserialize_tray_print_status<'de, D>(
    deserializer: D,
) -> Result<Option<AmsTrayPrintStatus>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(deserialize_permissive_opt_int::<_, i64>(deserializer)?.map(AmsTrayPrintStatus::from))
}

/// What the AMS is doing with a tray, from the tray's `print_status`.
///
/// Mirrors BambuStudio's `DevAmsTray::PrintStatus` (`DeviceCore/DevFilaSystem.h`), which
/// reads the value as an integer and treats a tray that doesn't report it (older firmware) as
/// not known, not as `Idle`; that is `None` on [`AmsTray::print_status`]. BambuStudio's dryer
/// logic reads anything but `Idle` as the tray being in use for a print (`DevDryer::IsInPrintUse`).
/// Single-source: ha-bambulab's `MOCK-H3C.json` and `MOCK-P3C.json` carry `"print_status": 0`
/// on their trays, which fits `Idle` but shows no other value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "i64", into = "i64")]
pub enum AmsTrayPrintStatus {
    /// Not in use (wire `0`).
    Idle,
    /// Feeding the print (wire `1`).
    Using,
    /// Waiting as a refill backup for another tray (wire `2`).
    RefillBackup,
    /// Any other wire value, preserved verbatim.
    Unknown(i64),
}

impl From<i64> for AmsTrayPrintStatus {
    fn from(raw: i64) -> Self {
        match raw {
            0 => Self::Idle,
            1 => Self::Using,
            2 => Self::RefillBackup,
            other => Self::Unknown(other),
        }
    }
}

impl From<AmsTrayPrintStatus> for i64 {
    fn from(status: AmsTrayPrintStatus) -> Self {
        match status {
            AmsTrayPrintStatus::Idle => 0,
            AmsTrayPrintStatus::Using => 1,
            AmsTrayPrintStatus::RefillBackup => 2,
            AmsTrayPrintStatus::Unknown(raw) => raw,
        }
    }
}

/// The AMS task run status in bits 0-3 of `ams.stat`.
///
/// Mirrors BambuStudio's `DevAmsTaskRunStatus` (`DeviceCore/DevDefs.h`), which only names `0` and
/// `1`; BambuStudio uses `Abnormal` to offer a filament-change retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmsTaskRunStatus {
    /// No fault (value `0`).
    Normal,
    /// The running AMS task faulted (value `1`).
    Abnormal,
    /// Any other value of the four bits, preserved verbatim.
    Unknown(u8),
}

/// Mask of the task-run-status bits of `ams.stat` (bits 0-3).
const AMS_STAT_TASK_RUN_MASK: i32 = 0xF;

/// Shift of the AMS id in a `csl`/`cs` entry (`ams_id << 8 | slot`).
const CHANGING_SLOT_AMS_SHIFT: u32 = 8;

/// Mask of one byte of a `csl`/`cs` entry.
const CHANGING_SLOT_BYTE_MASK: i32 = 0xFF;

/// Top-level AMS status wrapper containing the units array and bus-wide metadata [REF-AMS-DECODE].
///
/// On the wire, AMS telemetry is nested as `print.ams.ams[...]` — this struct represents
/// the intermediate `print.ams` object.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AmsStatusReport {
    /// Array of connected AMS units on the expansion bus.
    ///
    /// `None` means the `ams` key was absent from this push, so cached units stay as they were.
    /// `Some(vec![])` means the key was present but empty, which removes every cached unit
    /// (see `merge_from`). Read through `units()` when the distinction doesn't matter.
    #[serde(default)]
    pub ams: Option<Vec<AmsUnit>>,

    /// Hexadecimal bitmask string indicating which AMS units are physically present.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub ams_exist_bits: Option<String>,

    /// Hexadecimal bitmask string indicating which tray slots contain a physical spool.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub tray_exist_bits: Option<String>,

    /// Hexadecimal bitmask string indicating which trays contain Bambu Lab branded spools.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub tray_is_bbl_bits: Option<String>,

    /// Index of the currently active tray feeding filament to the toolhead.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_now: Option<String>,

    /// Index of the previously active tray.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_pre: Option<String>,

    /// Target tray index.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_tar: Option<String>,

    /// AMS protocol version.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub version: Option<i32>,

    /// RFID read completion bitmask (hex string).
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub tray_read_done_bits: Option<String>,

    /// Active RFID read bitmask (hex string), in the same bit layout as `tray_exist_bits`
    /// ([REF-AMS-DECODE]).
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub tray_reading_bits: Option<String>,

    /// Whether the AMS "read RFID on insert" option is enabled.
    ///
    /// BambuStudio's `DevFilaSystemParser::ParseV1_0` (`DeviceCore/DevFilaSystem.cpp`) feeds it
    /// to `SetDetectOnInsertEnabled`. `print.cfg` bit 0 carries the same option
    /// (`MachineObject::parse_new_info`, `DeviceManager.cpp`). It is a user setting, not an
    /// insertion event ([REF-AMS-DECODE]).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_bool")]
    pub insert_flag: Option<bool>,

    /// Whether the AMS "read RFID on startup" option is enabled.
    ///
    /// BambuStudio's `DevFilaSystemParser::ParseV1_0` (`DeviceCore/DevFilaSystem.cpp`) feeds it
    /// to `SetDetectOnPowerupEnabled`. `print.cfg` bit 1 carries the same option
    /// (`MachineObject::parse_new_info`, `DeviceManager.cpp`). It is a user setting, not a power
    /// state, and is `false` on a normal idle printer; it does not qualify `tray_exist_bits`
    /// ([REF-AMS-DECODE]).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_bool")]
    pub power_on_flag: Option<bool>,

    /// Calibration tracking ID.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub cali_id: Option<i32>,

    /// Calibration tracking status.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub cali_stat: Option<i32>,

    /// Whether AMS-side remaining-filament detection is enabled (BambuStudio's "Update remaining capacity", which `ams_user_setting` sets). Confirmed
    /// independently by `bambu-printer-manager` (`bambucommands.py`, `bambutools.py`)
    /// and `OpenBambuAPI/local-printer-api.md` (community protocol spec).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_bool")]
    pub calibrate_remain_flag: Option<bool>,

    /// Per-slot filament-change step codes. Confirmed against BambuStudio's
    /// `DevFilaSystem.cpp` (`GetVal<std::vector<DevFilamentStep>>(jj["ams"], "cfs")`);
    /// consistent with pybambu's `MOCK-X2D.json:184-189` fixture (`"cfs": [2, 9, 5, 7]`).
    #[serde(default, deserialize_with = "deserialize_lenient_nullable_vec")]
    pub cfs: Option<Vec<AmsFilamentStep>>,

    /// The AMS-wide status word, read with [`task_run_status`](AmsStatusReport::task_run_status).
    ///
    /// BambuStudio reads it as an integer (`m_ams_stat`, `DevFilaSystemParser::ParseV1_0`) and
    /// decodes only bits 0-3. Not the same field as `print.ams_status` or a nozzle's `stat`.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub stat: Option<i32>,

    /// Filament-change steps per changing slot, one row each: the multi-slot counterpart of
    /// [`cfs`](Self::cfs), with the same step codes. Read it with
    /// [`filament_change_steps`](AmsStatusReport::filament_change_steps).
    ///
    /// Single-source (BambuStudio's `m_filament_change_steps_multi`, `ParseV1_0`); the only
    /// captures (ha-bambulab `MOCK-H3C.json`, `MOCK-P3C.json`) carry `"cfs_m": []`, so no row has
    /// been seen on the wire.
    #[serde(default, deserialize_with = "deserialize_cfs_m")]
    pub cfs_m: Option<Vec<Vec<AmsFilamentStep>>>,

    /// The slots currently changing filament, as the firmware encodes them; read with
    /// [`changing_slots`](AmsStatusReport::changing_slots). Newer firmware's spelling of
    /// [`cs`](Self::cs), and BambuStudio prefers it when both are present.
    ///
    /// Each entry is `ams_id << 8 | slot`. The captures carry `[8192]` (`0x2000`, unit `32` slot
    /// `0`) on the H3C and P3C while idle, so that value is observed; BambuStudio's decoding
    /// (`DevFilaSystem::DecodeFilamentChangingSlot`) is the rest of the evidence.
    #[serde(default, deserialize_with = "deserialize_slot_codes")]
    pub csl: Option<Vec<i32>>,

    /// The older spelling of [`csl`](Self::csl), used when the push has no `csl` key.
    #[serde(default, deserialize_with = "deserialize_slot_codes")]
    pub cs: Option<Vec<i32>>,
}

impl AmsStatusReport {
    /// The AMS task run status from bits 0-3 of [`stat`](Self::stat), or `None` before it is reported.
    #[must_use]
    pub fn task_run_status(&self) -> Option<AmsTaskRunStatus> {
        let bits = self.stat? & AMS_STAT_TASK_RUN_MASK;
        Some(match bits {
            0 => AmsTaskRunStatus::Normal,
            1 => AmsTaskRunStatus::Abnormal,
            other => AmsTaskRunStatus::Unknown(other as u8),
        })
    }

    /// The raw `ams_id << 8 | slot` entries of the slots changing filament: [`csl`](Self::csl) when
    /// the push carried it, else [`cs`](Self::cs), else none (BambuStudio's `csl`-then-`cs` rule).
    #[must_use]
    pub fn changing_slot_codes(&self) -> &[i32] {
        self.csl
            .as_deref()
            .or(self.cs.as_deref())
            .unwrap_or_default()
    }

    /// The `(ams_id, slot)` of each slot changing filament, in the order the firmware lists them.
    ///
    /// Decodes each entry as BambuStudio's `DecodeFilamentChangingSlot` does: the high byte is the
    /// unit and the low byte the slot, and an entry that names no reported tray that way is tried
    /// with the bytes swapped. An external spool (`254`/`255`) in the high byte decodes to slot `0`.
    /// An entry that matches no reported tray, or is negative, is left out, so the list can be
    /// shorter than [`changing_slot_codes`](Self::changing_slot_codes). The unit id is normalized
    /// (an A2L-attached AMS Lite is `6`).
    #[must_use]
    pub fn changing_slots(&self) -> Vec<(u8, u8)> {
        self.changing_slot_codes()
            .iter()
            .filter_map(|&code| self.decode_changing_slot(code))
            .collect()
    }

    fn decode_changing_slot(&self, code: i32) -> Option<(u8, u8)> {
        if code < 0 {
            return None;
        }
        let first = ((code >> CHANGING_SLOT_AMS_SHIFT) & CHANGING_SLOT_BYTE_MASK) as u8;
        let second = (code & CHANGING_SLOT_BYTE_MASK) as u8;
        let ams_id = crate::ams::normalize_ams_unit_id(first);
        if self.unit(ams_id).is_some() {
            if self.tray(ams_id, second).is_some() {
                return Some((ams_id, second));
            }
            let swapped = crate::ams::normalize_ams_unit_id(second);
            return self.tray(swapped, first).map(|_| (swapped, first));
        }
        crate::ams::ids::is_external_spool_id(first).then_some((first, 0))
    }

    /// The filament-change steps of the change in progress.
    ///
    /// With more than one slot changing and a [`cfs_m`](Self::cfs_m) row for `sub_step` (the
    /// printer's current sub-step), that row; otherwise [`cfs`](Self::cfs). This is BambuStudio's
    /// `DevFilaSystem::GetCurrentFilamentChangeSteps`; it takes the sub-step from the print task,
    /// so the caller supplies it.
    #[must_use]
    pub fn filament_change_steps(&self, sub_step: usize) -> &[AmsFilamentStep] {
        let rows = self.cfs_m.as_deref().unwrap_or_default();
        if rows.len() > 1 && rows.len() > sub_step && self.changing_slots().len() > 1 {
            return &rows[sub_step];
        }
        self.cfs.as_deref().unwrap_or_default()
    }

    /// The reported units, or an empty slice when the `ams` key was absent.
    #[must_use]
    pub fn units(&self) -> &[AmsUnit] {
        self.ams.as_deref().unwrap_or_default()
    }

    /// The unit at bus id `ams_id`.
    ///
    /// Ids are held as normalized on ingest (an A2L's AMS Lite is `6`); its physical id `16`
    /// finds it too.
    #[must_use]
    pub fn unit(&self, ams_id: u8) -> Option<&AmsUnit> {
        let ams_id = crate::ams::normalize_ams_unit_id(ams_id);
        self.units()
            .iter()
            .find(|unit| unit.ams_id() == Some(ams_id))
    }

    /// Slot `slot` of the unit at `ams_id`, if both were reported.
    #[must_use]
    pub fn tray(&self, ams_id: u8, slot: u8) -> Option<&AmsTray> {
        self.unit(ams_id)?
            .tray
            .as_deref()?
            .iter()
            .find(|tray| tray.slot() == Some(slot))
    }
}

impl Mergeable for AmsStatusReport {
    /// Merges a freshly-parsed `AmsStatusReport` into `self` field-by-field, instead of
    /// replacing `self` wholesale.
    ///
    /// Confirmed via a real P1S wire capture — an incremental `print.ams` push may
    /// carry only a subset of fields (e.g. `{"ams":{"tray_tar":"3"}}` during a tray-switch
    /// sequence), with `ams` (the unit/tray array, `#[serde(default)]`) and every other field
    /// simply absent rather than explicitly emptied. A caller that replaces its cached
    /// `AmsStatusReport` wholesale on any `print.ams: Some(_)` push loses the previously-known
    /// unit array and other fields on every such partial push. Mirrors the "each field
    /// independently keeps its most recently observed value" staleness policy `TelemetryCache`
    /// already documents at the `PrinterTelemetry` level, one layer deeper.
    ///
    /// `ams` itself is a keyed per-unit merge, not a wholesale array replace —
    /// see the loop body below and `AmsUnit::merge_from`.
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            ams,
            ams_exist_bits,
            tray_exist_bits,
            tray_is_bbl_bits,
            tray_now,
            tray_pre,
            tray_tar,
            version,
            tray_read_done_bits,
            tray_reading_bits,
            insert_flag,
            power_on_flag,
            cali_id,
            cali_stat,
            calibrate_remain_flag,
            cfs,
            stat,
            cfs_m,
            csl,
            cs,
        } = incoming;
        if ams.is_some() {
            // BambuStudio reads these only from a push that carries the unit array, and clears
            // them when that push omits them (`DevFilaSystemParser::ParseV1_0`): `cfs`, `cfs_m`,
            // `csl` and `cs` say what is changing *now*, so a stale value would keep reporting a
            // finished change.
            self.cfs.clone_from(cfs);
            self.cfs_m.clone_from(cfs_m);
            self.csl.clone_from(csl);
            self.cs.clone_from(cs);
        }
        if let Some(list) = ams {
            // Keyed per-unit merge, then prune: BambuStudio's `DevFilaSystemParser::ParseV1_0`
            // (`DevFilaSystem.cpp`) drops every cached unit whose id is absent from a present
            // `ams.ams` list, so an empty list removes them all. A mentioned unit's own fields
            // merge in via `AmsUnit::merge_from` rather than replacing the whole unit. An absent
            // key (`None`) leaves the cache untouched.
            let cached = self.ams.get_or_insert_with(Vec::new);
            merge_keyed(cached, list, |u| u.id.clone());
            cached.retain(|u| list.iter().any(|n| n.id == u.id));
        }
        keep_new(&mut self.ams_exist_bits, ams_exist_bits);
        keep_new(&mut self.tray_exist_bits, tray_exist_bits);
        keep_new(&mut self.tray_is_bbl_bits, tray_is_bbl_bits);
        keep_new(&mut self.tray_now, tray_now);
        keep_new(&mut self.tray_pre, tray_pre);
        keep_new(&mut self.tray_tar, tray_tar);
        keep_new(&mut self.version, version);
        keep_new(&mut self.tray_read_done_bits, tray_read_done_bits);
        keep_new(&mut self.tray_reading_bits, tray_reading_bits);
        keep_new(&mut self.insert_flag, insert_flag);
        keep_new(&mut self.power_on_flag, power_on_flag);
        keep_new(&mut self.cali_id, cali_id);
        keep_new(&mut self.cali_stat, cali_stat);
        keep_new(&mut self.calibrate_remain_flag, calibrate_remain_flag);
        keep_new(&mut self.stat, stat);
    }
}

/// Modular standard expansion unit managing up to 4 physical spool slots.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AmsUnit {
    /// Unique index representing the unit position on the physical expansion bus.
    ///
    /// Standard AMS units report 0-3 and AMS-HT units 128-135, both verbatim. The A2L's AMS
    /// Lite reports physical id **16** on the wire and is normalized to **6** here, so that
    /// `tray_exist_bits` (whose bit base for this unit is 24 = `6 * 4`), `resolve_global_tray_id`
    /// and the mapping builders all agree; `MaterialSource::AmsLite` puts the physical 16 back
    /// on the outbound `ams_mapping2`.
    #[serde(deserialize_with = "deserialize_normalized_ams_unit_id")]
    pub id: String,

    /// Ambient temperature inside the expansion enclosure, in degrees Celsius.
    ///
    /// Optional because BambuStudio reads it only when present (`ParseAmsInfo`,
    /// `DevFilaSystem.cpp`): a partial unit push without it must not fail the frame.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub temp: Option<String>,

    /// Enclosure climate relative humidity index (1-5 scale). Optional, as for `temp`.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub humidity: Option<String>,

    /// Actual relative humidity percentage (1-100) from the onboard sensor.
    /// Sent as a string on the wire (e.g., `"17"`).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub humidity_raw: Option<String>,

    /// Remaining drying time in minutes during an active dry cycle [REF-AMS-DRYER].
    /// Sent as an integer on the wire but may vary by firmware.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub dry_time: Option<u32>,

    /// Drying configuration settings (target temperature, duration, filament type).
    pub dry_setting: Option<AmsDrySetting>,

    /// Trays / spool slots configured inside the designated unit.
    ///
    /// `None` means this push's `tray` key was absent from the wire — leave previously
    /// cached trays untouched. `Some(vec![])` means the key was present but empty, which
    /// (per `AmsUnit::merge_from`) prunes every cached tray for this unit — `Option` gives
    /// exactly this absent-vs-present-empty distinction for free (absent key -> `None`,
    /// present key -> `Some(_)` however short), confirmed against BambuStudio's `DevFilaSystem.cpp`
    /// (`ParseAmsInfo`'s `if (j_ams.contains("tray"))` gate around both the per-tray parse
    /// loop and the prune-absent-ids loop).
    pub tray: Option<Vec<AmsTray>>,

    /// Hex-encoded bitmask: bits 0–3 = AMS type, bits 4–7 = dry_status, bits 8–11 = extruder assignment (IDEX routing).
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub info: Option<String>,

    /// Drying failure reason codes per slot (X2D).
    #[serde(default, deserialize_with = "deserialize_lenient_nullable_vec")]
    pub dry_sf_reason: Option<Vec<i32>>,

    /// Per-zone climate and drying state of an AMS 3H or AMS 3P, whose slots are split into
    /// independent drying zones. Absent on every other unit type.
    ///
    /// `None` means the key was absent from this push, so cached zones stay as they were; a
    /// present array replaces them wholesale. BambuStudio instead rebuilds its zone map on every
    /// push (`ParseAmsInfo` clears `m_zones` before reading `zone_info`), so an absent key
    /// empties it there; this crate keeps the cache, as for every other field of the unit.
    pub zone_info: Option<Vec<AmsZone>>,
}

/// One drying zone of an AMS 3H or AMS 3P (`zone_info[]` on the wire).
///
/// Mirrors BambuStudio's `DevAms::DevAmsZone` (`DeviceCore/DevFilaSystem.h`), parsed in
/// `ParseAmsInfo`. Field shapes are from ha-bambulab's `MOCK-H3C.json`: `zone_id` and
/// `dry_time` integers, climate values strings as on [`AmsUnit`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AmsZone {
    /// The zone's id (`0` and `1` in the capture); what a drying command's `zone_id` addresses.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub zone_id: Option<u8>,

    /// The unit-local slots this zone covers. A zone dries only with exactly two.
    ///
    /// Integers or numeric strings, as BambuStudio accepts both; an entry that is neither is
    /// dropped rather than failing the frame.
    #[serde(default, deserialize_with = "deserialize_zone_slots")]
    pub zone_slots: Vec<u8>,

    /// Zone temperature in degrees Celsius, as a string (e.g. `"16.7"`).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub temp: Option<String>,

    /// Coarse humidity level `1..=5`, `1` wettest, as for [`AmsUnit::humidity`].
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub humidity: Option<String>,

    /// Relative humidity percentage, as a string (e.g. `"27"`). The AMS 3H reports a real
    /// percentage (BambuStudio `SupportHumidityPercent` includes `ZMULTI_A`); the AMS 3P is not
    /// in that list, so read this only for a unit whose type is [`AmsUnitModel::Ams3H`].
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub humidity_raw: Option<String>,

    /// Remaining drying time in minutes.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub dry_time: Option<u32>,

    /// Drying cycle configuration of this zone.
    pub dry_setting: Option<AmsDrySetting>,

    /// Why the firmware will not start a drying cycle in this zone, as for
    /// [`AmsUnit::dry_sf_reason`].
    #[serde(default, deserialize_with = "deserialize_lenient_nullable_vec")]
    pub dry_sf_reason: Option<Vec<i32>>,

    /// Hex bitmask in the unit `info` layout (drying status in bits 4-7, fans 18-21, sub-status
    /// 22-23); the capture repeats the unit's own `info` here.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub info: Option<String>,

    /// Raw `zone_dry_info` string (`"1"` / `"0"` in the capture). Meaning unrecorded:
    /// BambuStudio doesn't read it.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub zone_dry_info: Option<String>,
}

impl AmsZone {
    /// Whether this zone can dry: exactly two slots, BambuStudio's
    /// `DevAmsZone::SupportDrying` (`zone_slots.size() == 2`).
    #[must_use]
    pub fn supports_drying(&self) -> bool {
        self.zone_slots.len() == 2
    }

    /// Zone temperature in °C, from the `temp` string.
    #[must_use]
    pub fn temperature_c(&self) -> Option<f32> {
        self.temp.as_deref()?.trim().parse().ok()
    }

    /// Relative humidity in percent, from `humidity_raw`.
    #[must_use]
    pub fn humidity_percent(&self) -> Option<u8> {
        self.humidity_raw.as_deref()?.trim().parse().ok()
    }

    /// Coarse humidity level `1..=5` from `humidity`, `1` wettest.
    #[must_use]
    pub fn humidity_level(&self) -> Option<u8> {
        self.humidity.as_deref()?.trim().parse().ok()
    }

    /// This zone's drying status, from bits 4–7 of its own `info`.
    #[must_use]
    pub fn dry_status(&self) -> Option<AmsDryStatus> {
        let info = super::bits::hex_u64(self.info.as_deref()?)?;
        let raw = (info >> AMS_UNIT_INFO_DRY_STATUS_SHIFT) & AMS_UNIT_INFO_DRY_STATUS_MASK;
        Some(AmsDryStatus::from_wire(raw as u8))
    }

    /// Decodes [`dry_sf_reason`](Self::dry_sf_reason), as [`AmsUnit::dry_block_reasons`] does.
    #[must_use]
    pub fn dry_block_reasons(&self) -> Option<Vec<DryBlockReason>> {
        self.dry_sf_reason.as_deref().map(decode_dry_block_reasons)
    }

    /// What this zone did with a drying start, as [`AmsUnit::drying_start_result`] for a unit.
    ///
    /// Use this one for a start that named a zone
    /// ([`DryingCycle::with_zone`](crate::client::DryingCycle::with_zone)).
    #[must_use]
    pub fn drying_start_result(&self) -> DryingStartResult {
        DryingStartResult::from_report(self.dry_status(), self.dry_block_reasons())
    }
}

impl Mergeable for AmsUnit {
    /// Merges a freshly-parsed `AmsUnit` into `self` field-by-field, instead of replacing
    /// `self` wholesale.
    ///
    /// Confirmed against BambuStudio's own `DevFilaSystem.cpp` (`ParseAmsInfo`,
    /// ~L590-720) — every field here (`temp`, `humidity`, `humidity_raw`, `dry_time` via
    /// `ParseVal`'s no-default overload, `dry_setting`, `dry_sf_reason`) is gated behind
    /// `.contains()` or `ParseVal`'s no-default overload against a persistent per-unit object,
    /// i.e. preserve-on-absence. `dry_time` specifically:
    /// `pybambu`'s own git history (`c517861` "Fix AMS2 updates") shows a hard `KeyError` on
    /// absence was replaced with a naive `.get(..., 0)` default to fix a real crash —
    /// confirming the field can be absent, but its own fix is the same naive-default class
    /// `bambuddy`'s `#1462` documents and corrects; 2 of 3 sources (BambuStudio, `bambuddy`)
    /// agree on preserve-on-absence as the correct handling.
    ///
    /// `tray` is now a keyed per-tray merge (not wholesale array replace), with pruning of
    /// cached tray ids absent from a *present* incoming array — confirmed against
    /// `ParseAmsInfo`'s `if (j_ams.contains("tray"))` block, which both keyed-merges
    /// (`curr_ams->GetTray(tray_id)`, create-or-reuse, field merge via `ParseAmsTrayInfo`) and
    /// prunes any previously-cached `tray_id` not present in `existing_tray_set` after the
    /// loop — but *only* when the `tray` key itself was present in this push (`tray: None`
    /// leaves the cached trays untouched entirely, matching every other field here).
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            // The caller matched this unit by id before merging.
            id: _,
            temp,
            humidity,
            humidity_raw,
            dry_time,
            dry_setting,
            tray,
            info,
            dry_sf_reason,
            zone_info,
        } = incoming;
        keep_new(&mut self.temp, temp);
        keep_new(&mut self.humidity, humidity);
        keep_new(&mut self.humidity_raw, humidity_raw);
        keep_new(&mut self.dry_time, dry_time);
        merge_opt(&mut self.dry_setting, dry_setting.as_ref());
        if let Some(incoming_trays) = tray {
            let cached_trays = self.tray.get_or_insert_with(Vec::new);
            merge_keyed(cached_trays, incoming_trays, |t| t.id.clone());
            cached_trays.retain(|t| incoming_trays.iter().any(|it| it.id == t.id));
        }
        keep_new(&mut self.info, info);
        keep_new(&mut self.dry_sf_reason, dry_sf_reason);
        keep_new(&mut self.zone_info, zone_info);
    }
}

/// Drying cycle configuration embedded within AMS unit telemetry [REF-AMS-DRYER].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AmsDrySetting {
    /// Target drying temperature in degrees Celsius.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub dry_temperature: Option<i32>,
    /// Configured drying duration in hours, not minutes.
    ///
    /// Confirmed against BambuStudio, which declares the same field as `dry_hour`
    /// (`DeviceCore/DevFilaSystem.h`, comment "hours") and parses it unscaled
    /// (`DevFilaSystem.cpp`); ha-bambulab likewise exposes it as a `UnitOfTime.HOURS` sensor
    /// with the value taken unmodified off the wire. The range a start accepts is
    /// [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`].
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub dry_duration: Option<i32>,
    /// Filament type string for the active drying profile (e.g. "PA-CF").
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub dry_filament: Option<String>,
}

impl Mergeable for AmsDrySetting {
    /// Merges a freshly-parsed `AmsDrySetting` into `self` field-by-field, mirroring
    /// `AmsTray::merge_from` -- a partial push (e.g. only `dry_temperature` mid-cycle) must not
    /// clobber cached fields the incoming object omits (issue #57).
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            dry_temperature,
            dry_duration,
            dry_filament,
        } = incoming;
        keep_new(&mut self.dry_temperature, dry_temperature);
        keep_new(&mut self.dry_duration, dry_duration);
        keep_new(&mut self.dry_filament, dry_filament);
    }
}

/// External spool holder: `vt_tray` on single-nozzle models, each `vir_slot` entry on IDEX.
///
/// Its wire schema is an AMS tray's, so it is the same type, with the same fields, accessors and
/// merge. `id` is the holder's address (`"254"`/`"255"`), or empty if a push omitted it.
pub type VirtualTray = AmsTray;

/// Native state code meaning "slot empty" [REF-AMS-DECODE].
///
/// The tray states and the loaded-spool rule live here, with the data they read, so `types/`
/// depends only on the dependency-free `ams::ids` and not on `ams::parser`.
pub(crate) const AMS_TRAY_STATE_EMPTY: u32 = 9;

/// Native state code reported by a powered-off AMS: always treated as no spool, on every unit
/// type including AMS-HT (`reference/05_materials_ams.md`).
pub(crate) const AMS_TRAY_STATE_POWER_OFF: u32 = 0;

/// Native state code meaning "spool loaded" [REF-AMS-DECODE], the one state that counts as a
/// spool even when the tray carries no filament metadata (bambuddy's `on_ams_change`, `main.py`).
pub(crate) const AMS_TRAY_STATE_LOADED: u32 = 11;

/// True for a `tray_type` that explicitly reports no material: empty, or the literal `"Empty"`.
fn is_blank_type(tray_type: &str) -> bool {
    tray_type.is_empty() || tray_type == "Empty"
}

/// Native state code meaning "spool physically present but not yet fed to the extruder"
/// [REF-AMS-DECODE]. On H2D-generation firmware this is one of the two explicit
/// "not loaded" signals alongside `AMS_TRAY_STATE_EMPTY` — a spool present in state 10 may
/// still have unconfirmed/stale metadata attached, so it's treated as an absent-equivalent
/// state for stale-data cleansing purposes, same as `AMS_TRAY_STATE_EMPTY`. On AMS-HT units
/// (`ams_id` 128-135) neither state 9 nor state 10 is a clearing signal (issue #181) — see
/// `clean_stale_tray_data`. Verified against `pybambu`/`Bambuddy`'s independent
/// reverse-engineering (`bambu_mqtt.py`'s `apply_tray_exist_bits` and incremental-merge
/// handler, `main.py`'s `on_ams_change` — `loaded = cur_state == 11 or (cur_state not in
/// (9, 10) and cur_type.strip())`, cross-tested against H2D, A1 Mini, and P1S firmware,
/// citing upstream issues #784/#1322).
pub(crate) const AMS_TRAY_STATE_SPOOL_NOT_FED: u32 = 10;

/// Material spool state descriptor representing a single physical tray slot.
///
/// On the wire, AMS trays and virtual/external trays (`vt_tray`, `vir_slot`)
/// share the same field schema. All descriptive fields are optional — under
/// standard P1/A1 firmware, removing a spool truncates the JSON to only the ID key.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AmsTray {
    /// The physical index representing the slot (0 to 3), or an external holder's address
    /// (`"254"`/`"255"`) for a [`VirtualTray`]. Sent as a string on the wire; empty if omitted.
    #[serde(default)]
    pub id: String,

    /// The native state code representing filament routing status [REF-AMS-DECODE].
    ///
    /// A `u32`, not a byte: values above 255 occur on the H3C's AMS 3H (`283` on loaded trays,
    /// `160` on empty ones; ha-bambulab `MOCK-H3C.json`). BambuStudio reads bits 5-7 as
    /// `remain_fetch_status` (`DevAmsTray`, `ParseAmsTrayInfo` in `DevFilaSystem.cpp`). On the
    /// AMS 3H, bambuddy reads `27` as "filament in the hotend" and `26` as "held at the AMS
    /// inlet" (`_RACK_TRAY_IN_HOTEND`, `rack_loaded_slots` in `bambu_mqtt.py`, from an H3C
    /// capture); that `283` is `0x100 | 27` is inferred, not verified, and the meaning of the
    /// remaining low-bit values is unrecorded. The loaded-spool rule compares the raw value
    /// against 0 / 9 / 10 only, so any other value falls through to the filament-metadata rule,
    /// as in bambuddy's `on_ams_change`.
    ///
    /// **Not a loaded signal on the P3C's AMS 3P (unit `33`).** It reports low bits `27` on every
    /// slot, loaded or not, so its loaded state comes from the nozzle `snow`
    /// ([`NozzleInfo::snow`](super::NozzleInfo::snow)). bambuddy's capture
    /// `backend/tests/unit/test_p3c_ams3p.py` `FRAME` has loaded slots at `283` and empty ones at
    /// `27`.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub state: Option<u32>,

    /// Material class abbreviation (e.g. "PLA", "PETG", "PA-CF").
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_type: Option<String>,

    /// RRGGBBAA hexadecimal color string defining the filament profile.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub tray_color: Option<String>,

    /// Short or unique customized preset index matching slicer calibrations.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub tray_info_idx: Option<String>,

    /// 16-character hexadecimal RFID tag UID, if reading a native spool.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub tag_uid: Option<String>,

    /// 32-character globally unique ID of the filament spool.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub tray_uuid: Option<String>,

    /// Remaining filament volume percentage (or -1 if uncalculated).
    ///
    /// Only estimated for a spool whose Bambu RFID tag was read (non-zero `tag_uid`); an
    /// untagged spool reports `-1`, and the external spool reports `0`. See
    /// `reference/05_materials_ams.md` ("Remaining Filament").
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub remain: Option<i32>,

    /// Sub-brand or variant string (e.g. "PLA Matte", "Support for PLA").
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_sub_brands: Option<String>,

    /// Maximum nozzle temperature for the loaded filament (sent as string).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub nozzle_temp_max: Option<String>,

    /// Minimum nozzle temperature for the loaded filament (sent as string).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub nozzle_temp_min: Option<String>,

    /// Filament diameter in mm (sent as string, e.g. `"1.75"`).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_diameter: Option<String>,

    /// Spool net weight in grams (sent as string).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_weight: Option<String>,

    /// Filament preset display name (e.g. "S02-W0", "A01-K1").
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_id_name: Option<String>,

    /// Filament drying temperature (sent as string). Newer firmware uses `drying_temp`.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_temp: Option<String>,

    /// Filament drying time (sent as string). Newer firmware uses `drying_time`.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tray_time: Option<String>,

    /// Drying temperature on newer firmware (alias for `tray_temp`).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub drying_temp: Option<String>,

    /// Drying time on newer firmware (alias for `tray_time`).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub drying_time: Option<String>,

    /// Per-tray bed temperature setting (sent as string).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub bed_temp: Option<String>,

    /// Bed temperature type/profile (sent as string).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub bed_temp_type: Option<String>,

    /// XCam inspection info hex string.
    #[serde(default, deserialize_with = "deserialize_string_only")]
    pub xcam_info: Option<String>,

    /// Flow rate calibration K factor.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_f64")]
    pub k: Option<f64>,

    /// Flow rate calibration N factor.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub n: Option<i32>,

    /// Calibration index; -1 means no K profile is selected.
    ///
    /// -1 is not only "never calibrated": an X1C power-cycled mid-print came back with every
    /// tray at -1 while the spools were unchanged (bambuddy #3219).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub cali_idx: Option<i32>,

    /// Multi-color columns array (e.g. `["000000FF"]`).
    #[serde(default, deserialize_with = "deserialize_lenient_nullable_vec")]
    pub cols: Option<Vec<String>>,

    /// Color type indicator.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub ctype: Option<i32>,

    /// Total filament spool length in mm.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub total_len: Option<u32>,

    /// Accurate remaining weight in grams, when firmware can resolve it. Distinct
    /// from `remain`'s coarse percentage estimate. Confirmed against BambuStudio's
    /// `DevFilaSystem.cpp`/`.h` (`remain_g`, introduced in commit `31637e013`,
    /// "ENH: support accurate filament remain weight", 2026-06-12) — firmware sends `-1` for
    /// "not provided", preserved here as the raw wire value; use `remaining_weight_grams()`
    /// for the sentinel-translated `Option<u32>`.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub remain_g: Option<i32>,

    /// Filament preset ID BambuStudio resolves and prefers for print-preset auto-matching,
    /// distinct from `tray_info_idx`. Wire key is `setting_id`; renamed here to
    /// avoid confusion with `tray_info_idx`'s own doc name collision. Confirmed against
    /// BambuStudio's `DevFilaSystem.cpp` (`filament_setting_id`) and `DevMapping.cpp`
    /// (commit `d1f121d26`, 2026-06-09), which prefers this field over the coarser
    /// `filament_id` when auto-matching a spool to a slicer preset.
    #[serde(
        default,
        rename = "setting_id",
        deserialize_with = "deserialize_string_only"
    )]
    pub filament_setting_id: Option<String>,

    /// What the AMS is doing with this tray, on firmware that reports it; `None` on older firmware.
    ///
    /// BambuStudio resets it on every tray push that omits it and never holds it back with the
    /// tray's edit hold-off (`ParseAmsTrayInfo`). This crate keeps the last reported value across a
    /// push that omits it, like every other tray field, because minimal `{"id":"N"}` pushes are
    /// routine.
    #[serde(default, deserialize_with = "deserialize_tray_print_status")]
    pub print_status: Option<AmsTrayPrintStatus>,
}

/// Which Filament Track Switch inlet an AMS unit feeds through.
///
/// The FTS is an accessory that lets one AMS feed either printer nozzle through a shared switch,
/// instead of being wired to a fixed extruder. A unit routed this way reports `0xE`
/// ("not fixed") for its extruder assignment, and the inlet below is the only thing that says
/// which physical nozzle it actually reaches.
///
/// An enum rather than a bare `u8` because the wire values (`0` = In-B, `1` = In-A) are inverted
/// relative to how the inlets read alphabetically, and every prior attempt to remember that from
/// a bare integer is a bug waiting to happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilamentSwitchInlet {
    /// Inlet In-A. Wire value `1`.
    InA,
    /// Inlet In-B. Wire value `0`.
    InB,
}

/// Minimum drying-chamber temperature (°C) accepted by an AMS unit's built-in heater.
///
/// Applies to both drying units. Confirmed via BambuStudio's own input validation
/// (`AMSDryControl.cpp`, and the field hints at 1442-1445 spelling out `"45-65°C"`
/// for the AMS 2 Pro and `"45-85°C"` for the AMS-HT).
pub(crate) const AMS_DRY_TEMP_MIN: u32 = 45;

/// Maximum drying-chamber temperature (°C) for an AMS-HT (`N3S`) unit's built-in heater.
///
/// Confirmed via Bambu Lab's own wiki (`wiki.bambulab.com/en/ams-ht/Intr-to-ams-ht-workflow-and-features`)
/// and BambuStudio's input validation (`AMSDryControl.cpp`). This is a property of the
/// physical AMS-HT hardware, not the host printer model.
pub(crate) const AMS_HT_DRY_TEMP_MAX: u32 = 85;

/// Maximum drying-chamber temperature (°C) for an AMS 2 Pro (`N3F`) unit's built-in heater.
///
/// Confirmed via Bambu Lab's own wiki (`wiki.bambulab.com/en/ams-2-pro/manual/drying-function`)
/// and BambuStudio's input validation (`AMSDryControl.cpp`). Property of the physical
/// AMS 2 Pro hardware, not the host printer model.
pub(crate) const AMS_STANDARD_DRY_TEMP_MAX: u32 = 65;

/// Maximum drying temperature (°C) for an AMS 3H (`ZMULTI_A`) drying zone.
///
/// Confirmed by Bambu Lab's H3C spec sheet (AMS 3H, "Max Drying Temperature" 85 °C) and
/// BambuStudio's input validation (`AMSDryControl.cpp`, `ams_limits`: `ZMULTI_A` 45–85).
pub(crate) const AMS_3H_DRY_TEMP_MAX: u32 = 85;

/// Which physical AMS accessory is attached, decoded from `info` bits 0–3.
///
/// **A property of the accessory, not of the host printer.** The quirks engine answers questions
/// about the printer; this answers questions about the box plugged into it, and the two are
/// orthogonal. Remote drying in particular needs *both* gates to pass: an AMS that physically has
/// a heater (here) and a printer whose firmware acts on the command rather than acking and
/// discarding it (`ModelQuirks::ams_remote_drying_support`). BambuStudio writes the same pair out
/// longhand at `Widgets/AMSControl.cpp`.
///
/// Do not infer any of this from `ams_id`: `0..=3` is shared by the original AMS, the AMS Lite and
/// the AMS 2 Pro, and only the last of those can dry.
///
/// Wire numbering matches BambuStudio's `DevAmsType` (`DevDefs.h`), which casts these four
/// bits straight to it (`DevFilaSystem.cpp`). bambuddy reaches the same taxonomy by an
/// independent route — the `info` module-name prefix, `"ams"`/`"n3f"`/`"n3s"`
/// (`bambu_mqtt.py`) — and ha-bambulab spells out the full prefix map (`ams/N`,
/// `ams_f1/N`, `n3f/N`, `n3s/N`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmsUnitModel {
    /// External spool / no unit. Wire value `0` (BambuStudio `EXT_SPOOL`).
    ExternalSpool,
    /// The original 4-slot AMS. Wire value `1`. **No drying chamber.**
    Ams,
    /// AMS Lite, as shipped with the A1 series. Wire value `2`. No drying chamber.
    AmsLite,
    /// AMS 2 Pro. Wire value `3` (BambuStudio `N3F`). 4 slots, dries.
    Ams2Pro,
    /// AMS-HT. Wire value `4` (BambuStudio `N3S`). Single slot, dries, higher ceiling.
    AmsHt,
    /// AMS Lite variant for N9. Wire value `5` (BambuStudio `AMS_LITE_MIXED`). No drying chamber.
    AmsLiteMixed,
    /// The H3C's built-in AMS 3H. Wire value `6` (BambuStudio `ZMULTI_A`). Nine slots, humidity
    /// reported as a percentage, and drying **per zone** rather than per unit: see
    /// [`AmsUnit::zone_info`] and [`AmsUnit::supports_drying`].
    Ams3H,
    /// The P3C's AMS 3P, unit id `33` with seven slots. Wire value `7`. BambuStudio's type for
    /// it is `ZMULTI_B` and its display name is "AMS-3P".
    ///
    /// It has no feeder motor: BambuStudio's `devAmsTypeUtil::CanAutoFeed` is false for it, so its
    /// filament reaches the hotend only when fed by hand. It cannot dry by itself: its one
    /// reported zone holds all seven slots, and a zone dries only with exactly two (BambuStudio
    /// `DevAmsZone::SupportDrying`). The P3C's separate `ht` module dries.
    Ams3P,
}

impl AmsUnitModel {
    /// Decodes a raw `info` bits 0–3 value, or `None` for a unit type this crate doesn't know.
    ///
    /// An unknown value is deliberately not folded onto a neighbouring variant — firmware has
    /// added unit types before ([`AmsLiteMixed`](Self::AmsLiteMixed) being the most recent), and
    /// guessing a capability for one is how a drying command reaches a unit that can't dry. Read
    /// [`AmsUnit::ams_type`] for the raw value when this returns `None`.
    #[must_use]
    pub fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::ExternalSpool),
            1 => Some(Self::Ams),
            2 => Some(Self::AmsLite),
            3 => Some(Self::Ams2Pro),
            4 => Some(Self::AmsHt),
            5 => Some(Self::AmsLiteMixed),
            6 => Some(Self::Ams3H),
            7 => Some(Self::Ams3P),
            _ => None,
        }
    }

    /// Returns true if this unit has a drying chamber at all.
    ///
    /// True for [`Ams2Pro`](Self::Ams2Pro) and [`AmsHt`](Self::AmsHt) only. The original AMS and
    /// both AMS Lite variants have no heater, so a drying command addressed to one cannot do
    /// anything. **False for [`Ams3H`](Self::Ams3H) and [`Ams3P`](Self::Ams3P) because the type
    /// alone doesn't settle it**: they dry only in a zone with exactly two slots, which
    /// [`AmsUnit::supports_drying`] reads from the reported zones. Confirmed by BambuStudio (`Widgets/AMSItem.hpp`,
    /// `support_drying() { return ams_type == N3S || ams_type == N3F; }`) and independently by
    /// bambuddy (`print_scheduler.py`, `if module_type not in ("n3f", "n3s"): skip`).
    #[must_use]
    pub fn supports_drying(self) -> bool {
        match self {
            Self::Ams2Pro | Self::AmsHt => true,
            Self::ExternalSpool
            | Self::Ams
            | Self::AmsLite
            | Self::AmsLiteMixed
            | Self::Ams3H
            | Self::Ams3P => false,
        }
    }

    /// Inclusive `(min, max)` drying duration in whole hours, the same for every unit and material.
    ///
    /// BambuStudio's own input limits (`AMS_DRY_MIN_HOUR` and `AMS_DRY_MAX_HOUR` in
    /// `AMSDryControl.cpp`): it won't start a cycle outside them. The maximum was 24 until
    /// BambuStudio raised it to 72 on 2026-10-31. What the firmware does with a value outside
    /// the range is not known.
    pub const DRY_DURATION_HOURS_RANGE: (u32, u32) = (1, 72);

    /// Inclusive `(min, max)` drying-chamber temperature range in °C, or `None` if this unit
    /// cannot dry.
    ///
    /// `(45, 65)` for the AMS 2 Pro, `(45, 85)` for the AMS-HT and the AMS 3H. **Both bounds are real** —
    /// BambuStudio refuses a temperature below the minimum just as it refuses one above the
    /// maximum (`AMSDryControl.cpp`), so a caller clamping only the ceiling still
    /// publishes values the vendor's own client rejects.
    #[must_use]
    pub fn dry_temp_range(self) -> Option<(u32, u32)> {
        match self {
            Self::Ams2Pro => Some((AMS_DRY_TEMP_MIN, AMS_STANDARD_DRY_TEMP_MAX)),
            Self::AmsHt => Some((AMS_DRY_TEMP_MIN, AMS_HT_DRY_TEMP_MAX)),
            Self::Ams3H => Some((AMS_DRY_TEMP_MIN, AMS_3H_DRY_TEMP_MAX)),
            // The AMS 3P has no drying zone of its own (its one zone holds all seven slots); the
            // P3C's separate `ht` module dries.
            Self::ExternalSpool | Self::Ams | Self::AmsLite | Self::AmsLiteMixed | Self::Ams3P => {
                None
            }
        }
    }

    /// Spool slots this unit type has, or `None` where the type alone doesn't determine it.
    ///
    /// `1` for the AMS-HT, `4` for the original AMS, AMS Lite and AMS 2 Pro, `9` for the
    /// [`Ams3H`](Self::Ams3H) (nine trays in the H3C capture; bambuddy's `tray_ids.py` agrees),
    /// `7` for the [`Ams3P`](Self::Ams3P) (seven trays in bambuddy's P3C capture, firmware
    /// 01.01.00.00; BambuStudio's `DevDryer.cpp` `s_module_profiles` also gives 7 host slots).
    /// `None` for [`ExternalSpool`](Self::ExternalSpool) and
    /// [`AmsLiteMixed`](Self::AmsLiteMixed): upstream has no static answer for those and falls
    /// back to the observed tray count (BambuStudio `DevAms::GetSlotCount`), so count
    /// [`AmsUnit::tray`] rather than trusting a number invented here. BambuStudio has no static
    /// answer for the AMS 3H or AMS 3P either; the 9 and 7 are this crate's, from the captures.
    #[must_use]
    pub fn slot_count(self) -> Option<u8> {
        match self {
            Self::AmsHt => Some(1),
            Self::Ams | Self::AmsLite | Self::Ams2Pro => Some(crate::ams::ids::AMS_SLOTS_PER_UNIT),
            Self::Ams3H => Some(crate::ams::ids::AMS_3H_SLOTS),
            Self::Ams3P => Some(crate::ams::ids::AMS_3P_SLOTS),
            Self::ExternalSpool | Self::AmsLiteMixed => None,
        }
    }
}

const AMS_UNIT_INFO_TYPE_MASK: u64 = 0xF;
/// `info` bit 32: the unit supports the filament-tab auto-read RFID option (`DevAms::SupportsFilamentTabAutoReadRfid`).
const AMS_UNIT_INFO_FILAMENT_TAB_AUTO_READ_RFID_BIT: u32 = 32;
/// `info` bit 33: the unit can read an external spool's RFID (`DevAms::m_support_read_ext_rfid`).
const AMS_UNIT_INFO_EXTERNAL_RFID_READ_BIT: u32 = 33;
const AMS_UNIT_INFO_DRY_STATUS_SHIFT: u32 = 4;
const AMS_UNIT_INFO_DRY_STATUS_MASK: u64 = 0xF;
const AMS_UNIT_INFO_EXTRUDER_SHIFT: u32 = 8;
const AMS_UNIT_INFO_EXTRUDER_MASK: u64 = 0xF;
const AMS_UNIT_INFO_EXTRUDER_UNINITIALIZED: u8 = 0xE;
const AMS_UNIT_INFO_DRY_SUB_STATUS_SHIFT: u32 = 22;
const AMS_UNIT_INFO_DRY_SUB_STATUS_MASK: u64 = 0x3;
const AMS_UNIT_INFO_DRY_FAN1_STATUS_SHIFT: u32 = 18;
const AMS_UNIT_INFO_DRY_FAN2_STATUS_SHIFT: u32 = 20;
const AMS_UNIT_INFO_DRY_FAN_STATUS_MASK: u64 = 0x3;
const AMS_UNIT_INFO_BIND_SWITCH_IN_SHIFT: u32 = 24;
/// Four bits wide, not two — see [`AmsUnit::filament_switch_inlet`] for why that matters.
const AMS_UNIT_INFO_BIND_SWITCH_IN_MASK: u64 = 0xF;
/// `bind_switch_in` value for the Filament Track Switch's In-B inlet.
const AMS_UNIT_INFO_SWITCH_INLET_B: u8 = 0;
/// `bind_switch_in` value for the Filament Track Switch's In-A inlet.
const AMS_UNIT_INFO_SWITCH_INLET_A: u8 = 1;

/// Drying-cycle state from `info` bits 4–7, BambuStudio's `DevAms::DryStatus`
/// (`DevFilaSystem.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmsDryStatus {
    /// `0` — not drying.
    Off,
    /// `1` — checking conditions before starting.
    Checking,
    /// `2` — drying.
    Drying,
    /// `3` — cooling down after a cycle.
    Cooling,
    /// `4` — stopping.
    Stopping,
    /// `5` — the cycle hit an error.
    Error,
    /// `6` — the heater could not be stopped (BambuStudio `CannotStopHeatOutofControl`).
    HeaterOutOfControl,
    /// `7` — factory production test (BambuStudio `PrdTesting`).
    ProductionTest,
    /// A value this crate doesn't know, preserved verbatim.
    Other(u8),
}

impl AmsDryStatus {
    pub(crate) fn from_wire(raw: u8) -> Self {
        match raw {
            0 => Self::Off,
            1 => Self::Checking,
            2 => Self::Drying,
            3 => Self::Cooling,
            4 => Self::Stopping,
            5 => Self::Error,
            6 => Self::HeaterOutOfControl,
            7 => Self::ProductionTest,
            other => Self::Other(other),
        }
    }
}

/// Drying sub-state from `info` bits 22–23, BambuStudio's `DevAms::DrySubStatus`
/// (`DevFilaSystem.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmsDrySubStatus {
    /// `0` — idle.
    Off,
    /// `1` — heating.
    Heating,
    /// `2` — dehumidifying.
    Dehumidifying,
    /// A value this crate doesn't know (`3`), preserved verbatim.
    Other(u8),
}

impl AmsDrySubStatus {
    pub(crate) fn from_wire(raw: u8) -> Self {
        match raw {
            0 => Self::Off,
            1 => Self::Heating,
            2 => Self::Dehumidifying,
            other => Self::Other(other),
        }
    }
}

/// State of one drying fan from `info` bits 18–19 or 20–21, BambuStudio's
/// `DevAms::DryFanStatus` (`DevFilaSystem.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmsDryFanStatus {
    /// `0` — off.
    Off,
    /// `1` — on.
    On,
    /// A value this crate doesn't know (`2` or `3`), preserved verbatim.
    Other(u8),
}

impl AmsDryFanStatus {
    fn from_wire(raw: u8) -> Self {
        match raw {
            0 => Self::Off,
            1 => Self::On,
            other => Self::Other(other),
        }
    }
}

impl AmsUnit {
    /// The unit's bus id parsed from [`id`](Self::id), or `None` if it isn't a number.
    #[must_use]
    pub fn ams_id(&self) -> Option<u8> {
        self.id.trim().parse().ok()
    }

    /// Enclosure temperature in °C, from the `temp` string.
    #[must_use]
    pub fn temperature_c(&self) -> Option<f32> {
        self.temp.as_deref()?.trim().parse().ok()
    }

    /// Relative humidity in percent, from `humidity_raw`.
    #[must_use]
    pub fn humidity_percent(&self) -> Option<u8> {
        self.humidity_raw.as_deref()?.trim().parse().ok()
    }

    /// Coarse humidity level `1..=5` from `humidity`, where **`1` is wettest and `5` driest**
    /// (`reference/05_materials_ams.md`, "Per-Unit Humidity").
    #[must_use]
    pub fn humidity_level(&self) -> Option<u8> {
        self.humidity.as_deref()?.trim().parse().ok()
    }

    /// Parses the hex-encoded `info` bitmask string into an integer.
    #[must_use]
    pub fn parse_info(&self) -> Option<u64> {
        self.info.as_deref().and_then(super::bits::hex_u64)
    }

    /// Whether `info` bit `bit` is set, or `None` when `info` is absent or unparseable.
    fn info_bit(&self, bit: u32) -> Option<bool> {
        self.parse_info().map(|v| (v >> bit) & 1 == 1)
    }

    /// Whether the unit supports the filament-tab auto-read RFID option, from `info` bit 32.
    ///
    /// BambuStudio's `DevAms::SupportsFilamentTabAutoReadRfid` (`DevFilaSystem.cpp`, read as
    /// `get_flag_bits(info, 32)`). Single-source. `None` when `info` is absent, which means
    /// "don't assume support".
    #[must_use]
    pub fn supports_filament_tab_auto_read_rfid(&self) -> Option<bool> {
        self.info_bit(AMS_UNIT_INFO_FILAMENT_TAB_AUTO_READ_RFID_BIT)
    }

    /// Whether the unit can read an external spool's RFID, from `info` bit 33.
    ///
    /// BambuStudio's `support_read_ext_rfid` (`DevFilaSystem.cpp`, `get_flag_bits(info, 33)`).
    /// Single-source. `None` when `info` is absent.
    #[must_use]
    pub fn supports_external_rfid_read(&self) -> Option<bool> {
        self.info_bit(AMS_UNIT_INFO_EXTERNAL_RFID_READ_BIT)
    }

    /// Extracts `(info >> shift) & mask`, every mask here being at most 4 bits wide.
    fn info_field(&self, shift: u32, mask: u64) -> Option<u8> {
        self.parse_info().map(|v| ((v >> shift) & mask) as u8)
    }

    /// Raw AMS unit type from bits 0–3 — e.g. `3` is an AMS 2 Pro, **not** an AMS Lite (`2`).
    ///
    /// Prefer [`unit_model`](Self::unit_model), which decodes this into [`AmsUnitModel`] and
    /// carries the capability accessors. This stays for the one case that cannot serve: reading
    /// a unit type newer than this crate knows about.
    #[must_use]
    pub fn ams_type(&self) -> Option<u8> {
        self.info_field(0, AMS_UNIT_INFO_TYPE_MASK)
    }

    /// Which physical AMS accessory this unit is, decoded from `info` bits 0–3.
    ///
    /// Use this rather than [`ams_type`](Self::ams_type) to ask whether the unit can dry, how
    /// many slots it has, or what temperature range its heater accepts — see [`AmsUnitModel`].
    ///
    /// `None` when `info` is absent from the payload (older firmware omits it entirely) or when
    /// it carries a unit type this crate doesn't know. Both cases mean "don't assume a
    /// capability", which is the safe reading. This accessor is deliberately payload-local: the
    /// `info` module list carries the unit type a second time as a module-name prefix
    /// (`ams_f1/0`, `n3f/0`, `n3s/0`) and BambuStudio falls back to it when the bitmask is
    /// missing, but that lives in a different payload than this one.
    #[must_use]
    pub fn unit_model(&self) -> Option<AmsUnitModel> {
        self.ams_type().and_then(AmsUnitModel::from_wire)
    }

    /// The unit's name as BambuStudio labels it, such as `"AMS 2 Pro(1)"` or `"AMS HT(2)"`.
    ///
    /// Transcribed from BambuStudio's `DevAms::GetDisplayName` (`DeviceCore/DevFilaSystem.cpp`),
    /// the label its drying panel and filament-mapping popup give a unit. The type part comes
    /// from [`unit_model`](Self::unit_model): `AMS`, `AMS Lite` (both AMS Lite variants, since
    /// upstream's `DevAms::GetAmsType` folds `AMS_LITE_MIXED` into `AMS_LITE`), `AMS 2 Pro` or
    /// `AMS HT`. Any other type, or none known, falls back to `AMS`, as upstream does. The
    /// number counts from 1 within the unit's id block: `id + 1` for a standard unit,
    /// `id - 127` for an AMS-HT, and `1` for an A2L's AMS Lite, which upstream numbers from its
    /// physical id 16 rather than the normalized 6.
    ///
    /// `None` only when [`id`](Self::id) isn't a number.
    #[must_use]
    pub fn display_name(&self) -> Option<String> {
        use crate::ams::ids::{AMS_HT_ID_MIN, wire_ams_id};
        #[cfg(not(feature = "std"))]
        use alloc::format;

        let physical_id = wire_ams_id(self.ams_id()?);
        // Upstream's display formats for these two carry no unit number.
        match self.unit_model() {
            Some(AmsUnitModel::Ams3H) => return Some("AMS-3H".into()),
            Some(AmsUnitModel::Ams3P) => return Some("AMS-3P".into()),
            _ => {}
        }
        let number = if physical_id >= AMS_HT_ID_MIN {
            physical_id - AMS_HT_ID_MIN + 1
        } else if (0x10..=0x1F).contains(&physical_id) {
            // Upstream's block for ids 16-31, of which the A2L's AMS Lite (16) is the one known.
            physical_id - 0x10 + 1
        } else {
            physical_id + 1
        };
        let kind = match self.unit_model() {
            Some(AmsUnitModel::AmsLite | AmsUnitModel::AmsLiteMixed) => "AMS Lite",
            Some(AmsUnitModel::Ams2Pro) => "AMS 2 Pro",
            Some(AmsUnitModel::AmsHt) => "AMS HT",
            Some(
                AmsUnitModel::Ams
                | AmsUnitModel::ExternalSpool
                | AmsUnitModel::Ams3H
                | AmsUnitModel::Ams3P,
            )
            | None => "AMS",
        };
        Some(format!("{kind}({number})"))
    }

    /// Drying status from bits 4–7.
    #[must_use]
    pub fn dry_status(&self) -> Option<AmsDryStatus> {
        self.info_field(
            AMS_UNIT_INFO_DRY_STATUS_SHIFT,
            AMS_UNIT_INFO_DRY_STATUS_MASK,
        )
        .map(AmsDryStatus::from_wire)
    }

    /// Whether this unit can dry: `None` when its type is unknown (no `info`, or a type newer
    /// than this crate), which is not the same as "can't dry".
    ///
    /// For an [`Ams3H`](AmsUnitModel::Ams3H) or [`Ams3P`](AmsUnitModel::Ams3P) this is true when
    /// any reported [`zone`](Self::zone_info) can dry, BambuStudio's `DevAms::SupportDrying`;
    /// before any zone has been reported it is `false`.
    #[must_use]
    pub fn supports_drying(&self) -> Option<bool> {
        let model = self.unit_model()?;
        Some(match model {
            AmsUnitModel::Ams3H | AmsUnitModel::Ams3P => self
                .zone_info
                .as_deref()
                .is_some_and(|zones| zones.iter().any(AmsZone::supports_drying)),
            other => other.supports_drying(),
        })
    }

    /// Inclusive drying temperature range in °C, or `None` if the unit can't dry or its type
    /// is unknown — see [`AmsUnitModel::dry_temp_range`].
    #[must_use]
    pub fn dry_temp_range(&self) -> Option<(u32, u32)> {
        self.unit_model().and_then(AmsUnitModel::dry_temp_range)
    }

    /// Extruder assignment from bits 8–11 (0 = right/main, 1 = left/deputy).
    /// Returns `None` when `info` is absent or the value is 0xE (uninitialized).
    #[must_use]
    pub fn extruder_assignment(&self) -> Option<u8> {
        self.info_field(AMS_UNIT_INFO_EXTRUDER_SHIFT, AMS_UNIT_INFO_EXTRUDER_MASK)
            .filter(|&raw| raw != AMS_UNIT_INFO_EXTRUDER_UNINITIALIZED)
    }

    /// Filament Track Switch inlet this unit feeds, decoded from `bind_switch_in` (bits 24–27).
    ///
    /// Returns [`FilamentSwitchInlet::InB`] for `0` and [`FilamentSwitchInlet::InA`] for `1`;
    /// `None` for `info` absent, or any other value, which upstream treats as "not bound".
    ///
    /// **Only meaningful when [`extruder_assignment`](Self::extruder_assignment) returns `None`
    /// because the raw field is `0xE`.** An AMS wired to a fixed extruder reports that extruder
    /// directly and this field carries nothing; `0xE` means "not fixed", and when a Filament
    /// Track Switch is installed, this is the only way to recover which physical nozzle the unit
    /// actually feeds. That matters beyond display: BambuStudio uses the resolved inlet to pick
    /// the K-profile for the feeding nozzle. Note `extruder_assignment` collapses `0xE` into
    /// `None` and cannot distinguish "uninitialized" from "routed through a switch". This method
    /// cannot either: an uninitialized unit's `0` reads as In-B. Check that a switch is installed
    /// ([`PrinterTelemetry::filament_switch_installed`](crate::types::PrinterTelemetry::filament_switch_installed))
    /// before trusting the inlet.
    ///
    /// The field is four bits, not the two this crate documented before BUG-136 — a 2-bit read
    /// aliases values 4–15 into 0–3 and reports a valid inlet for a unit that has none.
    ///
    /// **Unverified against hardware.** No Filament Track Switch has been available; the decode
    /// follows BambuStudio's `DevFilaSystem.cpp`, corroborated by bambuddy (`c5e00558`,
    /// `7a42e0a7`). See issue #137.
    #[must_use]
    pub fn filament_switch_inlet(&self) -> Option<FilamentSwitchInlet> {
        match self.info_field(
            AMS_UNIT_INFO_BIND_SWITCH_IN_SHIFT,
            AMS_UNIT_INFO_BIND_SWITCH_IN_MASK,
        )? {
            AMS_UNIT_INFO_SWITCH_INLET_B => Some(FilamentSwitchInlet::InB),
            AMS_UNIT_INFO_SWITCH_INLET_A => Some(FilamentSwitchInlet::InA),
            _ => None,
        }
    }

    /// True when this unit reports `0xE` ("not wired to a fixed extruder") in bits 8–11.
    ///
    /// It covers both cases that [`extruder_assignment`](Self::extruder_assignment) folds into
    /// `None`: a unit routed through a Filament Track Switch, and one whose assignment the
    /// firmware has not initialized. The unit alone cannot tell them apart, because
    /// `bind_switch_in` `0` decodes as [`FilamentSwitchInlet::InB`]. Whether a switch is
    /// installed is `print.aux` bit 29
    /// ([`PrinterTelemetry::filament_switch_installed`](crate::types::PrinterTelemetry::filament_switch_installed)),
    /// which BambuStudio's `ParseAmsInfo` checks before it reads the inlet.
    #[must_use]
    pub fn has_unfixed_extruder(&self) -> bool {
        self.info_field(AMS_UNIT_INFO_EXTRUDER_SHIFT, AMS_UNIT_INFO_EXTRUDER_MASK)
            == Some(AMS_UNIT_INFO_EXTRUDER_UNINITIALIZED)
    }

    /// Drying sub-status from bits 22–23.
    #[must_use]
    pub fn dry_sub_status(&self) -> Option<AmsDrySubStatus> {
        self.info_field(
            AMS_UNIT_INFO_DRY_SUB_STATUS_SHIFT,
            AMS_UNIT_INFO_DRY_SUB_STATUS_MASK,
        )
        .map(AmsDrySubStatus::from_wire)
    }

    /// Dry-fan 1 status from bits 18–19. Confirmed against BambuStudio's
    /// `DevFilaSystem.cpp` (`get_flag_bits(info, 18, 2)`) and independently by
    /// `bambu-printer-manager`'s `bambutools.py`, an exact match.
    #[must_use]
    pub fn dry_fan1_status(&self) -> Option<AmsDryFanStatus> {
        self.info_field(
            AMS_UNIT_INFO_DRY_FAN1_STATUS_SHIFT,
            AMS_UNIT_INFO_DRY_FAN_STATUS_MASK,
        )
        .map(AmsDryFanStatus::from_wire)
    }

    /// Dry-fan 2 status from bits 20–21. Confirmed against BambuStudio's
    /// `DevFilaSystem.cpp` (`get_flag_bits(info, 20, 2)`) and independently by
    /// `bambu-printer-manager`'s `bambutools.py`, an exact match.
    #[must_use]
    pub fn dry_fan2_status(&self) -> Option<AmsDryFanStatus> {
        self.info_field(
            AMS_UNIT_INFO_DRY_FAN2_STATUS_SHIFT,
            AMS_UNIT_INFO_DRY_FAN_STATUS_MASK,
        )
        .map(AmsDryFanStatus::from_wire)
    }

    /// Decodes [`dry_sf_reason`](Self::dry_sf_reason) into typed reasons, in reported order.
    ///
    /// A layer over the raw `Vec<i32>` rather than a replacement for it — the same relationship
    /// [`parse_info`](Self::parse_info) has with the typed `info` accessors. Unrecognized codes
    /// survive as [`DryBlockReason::Other`].
    #[must_use]
    pub fn dry_block_reasons(&self) -> Option<Vec<DryBlockReason>> {
        self.dry_sf_reason.as_deref().map(decode_dry_block_reasons)
    }

    /// The single reason worth showing a user when the firmware reports several at once.
    ///
    /// Mirrors bambuddy's `primary_reason_code`: a reason the user has to act on outranks one
    /// that clears on its own, because that is the only case where showing a message beats
    /// retrying silently. Ties break on reported order.
    #[must_use]
    pub fn primary_dry_block_reason(&self) -> Option<DryBlockReason> {
        DryBlockReason::primary(&self.dry_block_reasons()?)
    }

    /// What this unit did with a drying start, going by the state it reports now.
    ///
    /// The ack of `ams_filament_drying` proves nothing, so call this on each report that arrives
    /// after it. It keeps no state: a report from before the start describes the time before it,
    /// and how long to wait on [`Pending`](DryingStartResult::Pending) is the caller's choice
    /// (`reference/03_mqtt_telemetry.md`, "Reading the Result of a Drying Start"). For a start
    /// that named a zone, use [`AmsZone::drying_start_result`].
    #[must_use]
    pub fn drying_start_result(&self) -> DryingStartResult {
        DryingStartResult::from_report(self.dry_status(), self.dry_block_reasons())
    }
}

/// What a unit or zone did with a drying start, from [`AmsUnit::drying_start_result`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DryingStartResult {
    /// The start took effect: the status is [`Checking`](AmsDryStatus::Checking) or
    /// [`Drying`](AmsDryStatus::Drying).
    Started,
    /// The unit reports a reason it won't dry, the one most worth showing if there are several.
    ///
    /// Never [`AlreadyStarting`](DryBlockReason::AlreadyStarting) or
    /// [`AlreadyDrying`](DryBlockReason::AlreadyDrying): after a start those mean that it worked,
    /// and that the unit can't take another one. That reading is inferred from the names, not from
    /// a capture.
    Refused(DryBlockReason),
    /// Nothing reported yet shows either.
    ///
    /// [`Cooling`](AmsDryStatus::Cooling) and [`Stopping`](AmsDryStatus::Stopping) are here
    /// because they belong to an earlier cycle that is ending. So is every status that isn't a
    /// start, [`Error`](AmsDryStatus::Error) and
    /// [`HeaterOutOfControl`](AmsDryStatus::HeaterOutOfControl) included: read
    /// [`AmsUnit::dry_status`] for those. P1 firmware reports no reasons at all, so a refused start
    /// stays here.
    Pending,
}

impl DryingStartResult {
    fn from_report(status: Option<AmsDryStatus>, reasons: Option<Vec<DryBlockReason>>) -> Self {
        if matches!(status, Some(AmsDryStatus::Checking | AmsDryStatus::Drying)) {
            return Self::Started;
        }
        let mut reasons = reasons.unwrap_or_default();
        reasons.retain(|r| {
            !matches!(
                r,
                DryBlockReason::AlreadyStarting | DryBlockReason::AlreadyDrying
            )
        });
        DryBlockReason::primary(&reasons).map_or(Self::Pending, Self::Refused)
    }
}

/// Decodes a raw `dry_sf_reason` list, in reported order.
fn decode_dry_block_reasons(codes: &[i32]) -> Vec<DryBlockReason> {
    codes
        .iter()
        .copied()
        .map(DryBlockReason::from_code)
        .collect()
}

/// Why the firmware will not, or did not, start a drying cycle — one entry of `dry_sf_reason`.
///
/// **`dry_sf_reason` is a list of independent codes, not a bitmask.** `reference/05_materials_ams.md`
/// described it as one for a while and listed only `1` and `8`, whose reading as bit positions was
/// a coincidence; the field is an enumerated code list, which is why it deserializes as
/// `Vec<i32>`.
///
/// Codes from BambuStudio's `DevAms::CannotDryReason` (`DevFilaSystem.h`), which has eleven
/// members; bambuddy's `DRY_SF_REASON_MESSAGES` (`backend/app/services/drying_preflight.py`)
/// agrees on `0`-`8` and omits `9` and `10`. The user-action split is bambuddy's — see
/// [`needs_user_action`](Self::needs_user_action).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DryBlockReason {
    /// `0` — the printer is busy.
    PrinterBusy,
    /// `1` — insufficient power: too many AMS units drying at once, or an external PSU is
    /// required. Needs the user to change something.
    InsufficientPower,
    /// `2` — the AMS is busy.
    AmsBusy,
    /// `3` — filament is sitting at the AMS outlet and must be retracted first. Needs the user.
    FilamentAtOutlet,
    /// `4` — a drying cycle on this AMS is already starting.
    AlreadyStarting,
    /// `5` — not supported in 2D mode.
    Unsupported2dMode,
    /// `6` — the AMS is already drying.
    AlreadyDrying,
    /// `7` — the AMS firmware is upgrading.
    FirmwareUpgrading,
    /// `8` — the external AMS power adapter must be plugged in. Needs the user.
    ExternalPowerRequired,
    /// `9` — a drying cycle is being ended.
    ///
    /// BambuStudio's `ClosingAmsDrying`. It has no message of its own there: the dialog falls back
    /// to "System is busy" and asks to wait a few seconds (`AMSDryControl.cpp`).
    StoppingDrying,
    /// `10` — filament is at the AMS outlet and must be unloaded by hand before drying.
    ///
    /// Needs the user. BambuStudio's `FilamentAtAmsOutletManualUnload`, whose message asks for a manual
    /// unload (`AMSDryControl.cpp`), unlike `3`, where Studio offers an unload button.
    FilamentAtOutletManualUnload,
    /// A code this crate doesn't know — newer firmware may add reasons, and folding one onto a
    /// neighbouring variant would report a wrong cause with full confidence.
    Other(i32),
}

/// Wire code of every named [`DryBlockReason`], the single table both conversions read.
const DRY_BLOCK_REASON_CODES: [(i32, DryBlockReason); 11] = [
    (0, DryBlockReason::PrinterBusy),
    (1, DryBlockReason::InsufficientPower),
    (2, DryBlockReason::AmsBusy),
    (3, DryBlockReason::FilamentAtOutlet),
    (4, DryBlockReason::AlreadyStarting),
    (5, DryBlockReason::Unsupported2dMode),
    (6, DryBlockReason::AlreadyDrying),
    (7, DryBlockReason::FirmwareUpgrading),
    (8, DryBlockReason::ExternalPowerRequired),
    (9, DryBlockReason::StoppingDrying),
    (10, DryBlockReason::FilamentAtOutletManualUnload),
];

impl DryBlockReason {
    /// Decodes one raw `dry_sf_reason` entry.
    #[must_use]
    pub fn from_code(code: i32) -> Self {
        DRY_BLOCK_REASON_CODES
            .iter()
            .find(|(c, _)| *c == code)
            .map_or(Self::Other(code), |&(_, reason)| reason)
    }

    /// The raw wire code this reason decodes from.
    #[must_use]
    pub fn code(self) -> i32 {
        match self {
            Self::Other(code) => code,
            named => DRY_BLOCK_REASON_CODES
                .iter()
                .find(|(_, r)| *r == named)
                .map(|&(code, _)| code)
                .expect("every named DryBlockReason is in DRY_BLOCK_REASON_CODES"),
        }
    }

    /// Returns true if clearing this needs the user to physically do something.
    ///
    /// This is the distinction that decides a caller's behavior: retry in a moment, or stop and
    /// surface a message. True for [`InsufficientPower`](Self::InsufficientPower) and
    /// [`ExternalPowerRequired`](Self::ExternalPowerRequired) (bambuddy's
    /// `POWER_REASON_CODES = {1, 8}`), for [`FilamentAtOutlet`](Self::FilamentAtOutlet)
    /// (`RETRACT_REASON_CODE = 3`), and for
    /// [`FilamentAtOutletManualUnload`](Self::FilamentAtOutletManualUnload), which bambuddy doesn't
    /// know; every other known reason clears on its own.
    ///
    /// [`Other`](Self::Other) returns `false` — an unknown reason is reported as transient
    /// because that is the reading that keeps a caller retrying rather than permanently refusing
    /// on a code that may be benign.
    #[must_use]
    pub fn needs_user_action(self) -> bool {
        matches!(
            self,
            Self::InsufficientPower
                | Self::ExternalPowerRequired
                | Self::FilamentAtOutlet
                | Self::FilamentAtOutletManualUnload
        )
    }

    /// The reason worth showing out of several: the first that needs the user, else the first.
    pub(crate) fn primary(reasons: &[Self]) -> Option<Self> {
        reasons
            .iter()
            .find(|r| r.needs_user_action())
            .or_else(|| reasons.first())
            .copied()
    }
}

impl core::fmt::Display for DryBlockReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::PrinterBusy => "the printer is busy",
            Self::InsufficientPower => {
                "insufficient power: too many AMS units are drying, or external power is needed"
            }
            Self::AmsBusy => "the AMS is busy",
            Self::FilamentAtOutlet => "filament is at the AMS outlet; unload it first",
            Self::AlreadyStarting => "the AMS is already starting a drying cycle",
            Self::Unsupported2dMode => "drying isn't supported in 2D mode",
            Self::AlreadyDrying => "the AMS is already drying",
            Self::FirmwareUpgrading => "the AMS firmware is upgrading",
            Self::ExternalPowerRequired => "the external AMS power adapter must be plugged in",
            Self::StoppingDrying => "a drying cycle is still being ended",
            Self::FilamentAtOutletManualUnload => {
                "filament is at the AMS outlet; unload it by hand first"
            }
            Self::Other(code) => return write!(f, "unknown reason {code}"),
        })
    }
}

impl AmsTray {
    /// The slot index parsed from [`id`](Self::id), or `None` if it isn't a number.
    #[must_use]
    pub fn slot(&self) -> Option<u8> {
        self.id.trim().parse().ok()
    }

    /// The material abbreviation (`"PLA"`, `"PETG"`, ...), or `None` when `tray_type` is
    /// absent or explicitly blank (empty or `"Empty"`).
    #[must_use]
    pub fn material(&self) -> Option<&str> {
        self.tray_type.as_deref().filter(|t| !is_blank_type(t))
    }

    /// The `RRGGBBAA` `tray_color` decoded to `[r, g, b, a]`, or `None` if absent or malformed.
    #[must_use]
    pub fn color_rgba(&self) -> Option<[u8; 4]> {
        let hex = self.tray_color.as_deref()?;
        if hex.len() != 8 {
            return None;
        }
        u32::from_str_radix(hex, 16).ok().map(u32::to_be_bytes)
    }

    /// `(min, max)` nozzle temperature in °C for the loaded filament, if both were reported.
    #[must_use]
    pub fn nozzle_temp_range(&self) -> Option<(u16, u16)> {
        let parse = |v: &Option<String>| v.as_deref()?.trim().parse().ok();
        Some((parse(&self.nozzle_temp_min)?, parse(&self.nozzle_temp_max)?))
    }

    /// Remaining filament in percent, or `None` for the firmware's `-1` "not calculated"
    /// sentinel or any other out-of-range value.
    ///
    /// The AMS estimates it only for a spool whose Bambu RFID tag it read, and only while its
    /// `calibrate_remain_flag` setting is on (BambuStudio hides the value otherwise). The
    /// external spool's `0` is not an estimate either: BambuStudio never shows one there.
    ///
    /// `Some(0)` can also mean "not measured yet": a newly inserted RFID spool reads `0` until
    /// the AMS has measured it (bambuddy #4041, single-source).
    #[must_use]
    pub fn remain_percent(&self) -> Option<u8> {
        self.remain
            .and_then(|r| u8::try_from(r).ok())
            .filter(|&r| r <= 100)
    }

    /// Retrieves the raw status code of the spool, defaulting to `9` (Empty) if omitted.
    ///
    /// **Not a loaded/empty answer on its own:** some firmware sends a fully populated tray
    /// with no `state` key, which reads as `9` here. Use [`is_loaded`](Self::is_loaded) to ask
    /// whether a spool is loaded.
    #[must_use]
    pub fn state(&self) -> u32 {
        self.state.unwrap_or(AMS_TRAY_STATE_EMPTY)
    }

    /// True when this tray, in the unit at `ams_id`, holds a loaded spool.
    ///
    /// The same rule [`clean_stale_tray_data`](crate::ams::clean_stale_tray_data) applies before
    /// keeping a tray's material data: a tray with no filament metadata is loaded only in state
    /// `11`, a missing `state` with filament metadata is loaded,
    /// states `9`/`10` mean empty except on AMS-HT units (`ams_id` 128-135, where they don't),
    /// and an explicitly blank `tray_type` means empty.
    #[must_use]
    pub fn is_loaded(&self, ams_id: u8) -> bool {
        // An *absent* `state` is not a report of emptiness. Some firmware sends a complete tray
        // payload (`tray_info_idx`, `tray_type`, `tray_color`, `remain`) with no `state` key at
        // all, and treating that as absent-equivalent scrubbed the spool's material data on every
        // `TelemetryCache::sanitized_ams()` call. Fall back to the filament metadata instead —
        // the same fallback pybambu reaches for in `_has_filament_metadata` /
        // `_resolve_loaded_state` (`models.py`), which gates on a `_state_reported`
        // flag and accepts a non-empty `tray_info_idx`, or a `tray_type` that is neither empty
        // nor `"Empty"`, as proof a spool is loaded.
        let has_filament_metadata = self
            .tray_info_idx
            .as_ref()
            .is_some_and(|idx| !idx.is_empty())
            || self.tray_type.as_ref().is_some_and(|t| !is_blank_type(t));

        // Without metadata, only state 11 vouches for a spool: an unrecognised state (the AMS
        // 3H's bare `{"id":"2","state":160}` empty slots) is not a report of one. bambuddy's
        // `on_ams_change` rule (`main.py`) reads it the same way.
        let is_absent_state = matches!(self.state, Some(AMS_TRAY_STATE_POWER_OFF))
            || (!has_filament_metadata && self.state != Some(AMS_TRAY_STATE_LOADED))
            || (!crate::ams::ids::is_ams_ht_id(ams_id)
                && matches!(
                    self.state,
                    Some(AMS_TRAY_STATE_SPOOL_NOT_FED) | Some(AMS_TRAY_STATE_EMPTY)
                ));

        let is_type_cleared = self.tray_type.as_deref().is_some_and(is_blank_type);

        !(is_absent_state || is_type_cleared)
    }

    /// Accurate remaining weight in grams, translating `remain_g`'s raw wire
    /// sentinel to `None`. Mirrors BambuStudio's `DevAmsTray::get_filament_remain_weight()`
    /// (`DevFilaSystem.cpp`): `remain_g < 0` means "not provided by firmware" and
    /// `remain_g == 0` means "confirmed empty," both `None` here; only a positive value is
    /// returned. Does not replicate BambuStudio's percentage-based fallback (`weight * remain
    /// / 100`) when `remain_g` is absent — callers needing that estimate already have
    /// `tray_weight`/`remain` to compute it themselves.
    pub fn remaining_weight_grams(&self) -> Option<u32> {
        self.remain_g.filter(|g| *g > 0).map(|g| g as u32)
    }
}

impl Mergeable for AmsTray {
    /// Merges a freshly-parsed `AmsTray` into `self` field-by-field, instead of replacing
    /// `self` wholesale.
    ///
    /// Confirmed against BambuStudio's `DevFilaSystem.cpp` (`ParseAmsTrayInfo`, ~L743-848) —
    /// every field is gated behind `DevJsonValParser::ParseVal`'s 3-arg (preserve-on-absence)
    /// overload, **except** `tag_uid`, `tray_uuid` (4-arg `ParseVal` with a `"0"` default) and
    /// `remain` (4-arg with a `-1` default), which BambuStudio resets to a fixed default
    /// whenever a push omits them. This merge deliberately does **not** replicate that
    /// reset-on-absence behavior for those three fields: a real P1S wire capture
    /// (`tests/mocks/P1S_print_sequence.ndjson`) shows minimal `{"id":"N"}`-only tray pushes
    /// are routine in normal incremental telemetry (no `tag_uid`/`remain`/anything else
    /// repeated), and applying BambuStudio's literal reset there would wipe a tray's RFID tag
    /// and remaining-percent on every such push — the exact "wholesale clobber on a partial
    /// push" staleness class already fixed at other levels of this tree.
    /// `tray_info_idx`/`tray_type` are similarly not coupled the way BambuStudio couples them
    /// (both-or-neither, tied to its own `setting_id`-driven `m_fila_type` resolution) — that
    /// coupling is BambuStudio-internal derived-field logic, not a raw preserve/reset merge
    /// rule, so it's out of scope for this intentionally "dumb" field-level merge. `state` has
    /// no BambuStudio counterpart at all (grepped, zero matches in `DevFilaSystem.cpp` for a
    /// tray-level `state` field) — preserved on absence like every field with no confirmed
    /// counterpart elsewhere in this codebase. `remain_g`/
    /// `filament_setting_id` preserve-on-absence like every other field with a
    /// confirmed 3-arg `ParseVal` counterpart (`DevFilaSystem.cpp`).
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            id,
            state,
            tray_type,
            tray_color,
            tray_info_idx,
            tag_uid,
            tray_uuid,
            remain,
            tray_sub_brands,
            nozzle_temp_max,
            nozzle_temp_min,
            tray_diameter,
            tray_weight,
            tray_id_name,
            tray_temp,
            tray_time,
            drying_temp,
            drying_time,
            bed_temp,
            bed_temp_type,
            xcam_info,
            k,
            n,
            cali_idx,
            cols,
            ctype,
            total_len,
            remain_g,
            filament_setting_id,
            print_status,
        } = incoming;
        // A no-op for an AMS tray, which is matched by id before merging; an external holder's
        // cached copy may have been created from a push that omitted it.
        if !id.is_empty() {
            self.id = id.clone();
        }
        keep_new(&mut self.state, state);
        keep_new(&mut self.tray_type, tray_type);
        keep_new(&mut self.tray_color, tray_color);
        keep_new(&mut self.tray_info_idx, tray_info_idx);
        keep_new(&mut self.tag_uid, tag_uid);
        keep_new(&mut self.tray_uuid, tray_uuid);
        keep_new(&mut self.remain, remain);
        keep_new(&mut self.tray_sub_brands, tray_sub_brands);
        keep_new(&mut self.nozzle_temp_max, nozzle_temp_max);
        keep_new(&mut self.nozzle_temp_min, nozzle_temp_min);
        keep_new(&mut self.tray_diameter, tray_diameter);
        keep_new(&mut self.tray_weight, tray_weight);
        keep_new(&mut self.tray_id_name, tray_id_name);
        keep_new(&mut self.tray_temp, tray_temp);
        keep_new(&mut self.tray_time, tray_time);
        keep_new(&mut self.drying_temp, drying_temp);
        keep_new(&mut self.drying_time, drying_time);
        keep_new(&mut self.bed_temp, bed_temp);
        keep_new(&mut self.bed_temp_type, bed_temp_type);
        keep_new(&mut self.xcam_info, xcam_info);
        keep_new(&mut self.k, k);
        keep_new(&mut self.n, n);
        keep_new(&mut self.cali_idx, cali_idx);
        keep_new(&mut self.cols, cols);
        keep_new(&mut self.ctype, ctype);
        keep_new(&mut self.total_len, total_len);
        keep_new(&mut self.remain_g, remain_g);
        keep_new(&mut self.filament_setting_id, filament_setting_id);
        keep_new(&mut self.print_status, print_status);
    }
}
