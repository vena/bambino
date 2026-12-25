//! Device-level hardware telemetry (extruders, nozzles, bed, fans, airduct, CTC, cameras).

#[cfg(not(feature = "std"))]
use alloc::boxed::Box;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::merge::{Mergeable, keep_new, merge_opt};
use serde::{Deserialize, Serialize};

use super::ams::{AmsDryStatus, AmsDrySubStatus, DryBlockReason};
use super::diagnostics::CtcTelemetry;
use super::loose::WireWord;
use super::temps::{HeaterTemps, unpack_temperature};
use crate::mqtt::commands::PurifierGear;

/// Device hardware state properties containing physical tooling descriptions.
///
/// Appears at two locations on the wire:
/// - Top-level `{"device": {...}}` for incremental updates (e.g., `push_alt_nozzle_info`)
/// - Nested inside `{"print": {"device": {...}}}` for pushall on H2/P2/X2 models
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceTelemetry {
    /// Structured descriptions representing the active extruder assembly properties.
    pub nozzle: Option<NozzleCollection>,

    /// Per-extruder thermal and routing state for IDEX platforms [REF-THER-DECODE §Dual-Extruder].
    pub extruder: Option<ExtruderCollection>,

    /// Nested structures tracking cooling components and climate routing [REF-CLIM-FANS].
    pub airduct: Option<AirductCollection>,

    /// Chamber Temperature Controller telemetry [REF-THER-DECODE].
    pub ctc: Option<CtcTelemetry>,

    /// Composite-packed bed temperature on H2/P2/X2 models.
    #[serde(default)]
    pub bed: Option<BedTelemetry>,

    /// Laser/cutter tool mount state.
    #[serde(default)]
    pub ext_tool: Option<ExtToolTelemetry>,

    /// Fire alarm/extinguisher status (H2D Pro, H2S).
    #[serde(default)]
    pub fire_ext: Option<serde_json::Value>,

    /// Composite-packed bed temperature mirroring `bed.info.temp`; confirmed redundant, not a fallback.
    ///
    /// A fixture payload carries the identical value in both fields, and both
    /// pybambu (`models.py`, reads only `device.bed.info.temp`) and bambuddy independently
    /// never consult this field either. Parsed for wire-format completeness only —
    /// The bed-temperature decode deliberately does not read it.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub bed_temp: Option<u32>,

    /// Air purifier (APS) state; present only while the accessory reports.
    ///
    /// Whether the accessory is fitted is `print.aux` bit 37, not this object's presence.
    #[serde(default)]
    pub aps: Option<AirPurifierTelemetry>,

    /// Optional `ht` drying module (P3C) state; present only while the module reports.
    ///
    /// BambuStudio treats the object's presence as the module being online
    /// (`DevDryerMgr::ParseV1_0`). Boxed for stack size, see this directory's `CLAUDE.md`.
    #[serde(default)]
    pub ht: Option<Box<HtDryerTelemetry>>,

    /// Hotend rack status (H3C, P3C); absent on printers without a rack.
    ///
    /// Boxed for stack size, see this directory's `CLAUDE.md`.
    #[serde(default)]
    pub holder: Option<Box<HolderTelemetry>>,

    /// Timelapse storage counters (`device.cam`).
    ///
    /// Boxed for stack size, see this directory's `CLAUDE.md`.
    #[serde(default)]
    pub cam: Option<Box<CamTelemetry>>,
}

/// Free space below which BambuStudio warns that a timelapse may not save (`DevStorage::is_timelapse_storage_low`).
const TIMELAPSE_STORAGE_LOW_KB: i64 = 20480;

/// Timelapse storage counters from `device.cam`, per BambuStudio's `DevStorage::ParseV1_0`.
///
/// Captured on the X2D, H3C and P3C (ha-bambulab's mocks). Other printers send `device.cam`
/// without the counters, or no `device.cam`, so every field is `None` there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CamTelemetry {
    /// Free internal storage for timelapses, in KB (`tl_internal_free_kb`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub tl_internal_free_kb: Option<i64>,
    /// Total internal storage for timelapses, in KB (`tl_internal_total_kb`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub tl_internal_total_kb: Option<i64>,
    /// Free external storage for timelapses, in KB (`tl_external_free_kb`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub tl_external_free_kb: Option<i64>,
    /// Total external storage for timelapses, in KB (`tl_external_total_kb`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub tl_external_total_kb: Option<i64>,
}

impl CamTelemetry {
    /// Whether internal storage has too little room for a timelapse (under 20480 KB free).
    ///
    /// `None` when the counter is absent or negative.
    #[must_use]
    pub fn is_internal_timelapse_storage_low(&self) -> Option<bool> {
        timelapse_storage_low(self.tl_internal_free_kb)
    }

    /// Whether external storage has too little room for a timelapse (under 20480 KB free).
    ///
    /// `None` when the counter is absent or negative. A printer reporting 0 KB free of 0 KB total
    /// (captured on an X2D) reads `Some(true)`, as in BambuStudio.
    #[must_use]
    pub fn is_external_timelapse_storage_low(&self) -> Option<bool> {
        timelapse_storage_low(self.tl_external_free_kb)
    }
}

/// Compares a free-space counter with BambuStudio's threshold; a negative one is its "not reported".
fn timelapse_storage_low(free_kb: Option<i64>) -> Option<bool> {
    free_kb
        .filter(|&kb| kb >= 0)
        .map(|kb| kb < TIMELAPSE_STORAGE_LOW_KB)
}

impl Mergeable for CamTelemetry {
    /// Merges a freshly-parsed `CamTelemetry` into `self`, each field keeping its cached value when absent.
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            tl_internal_free_kb,
            tl_internal_total_kb,
            tl_external_free_kb,
            tl_external_total_kb,
        } = incoming;
        keep_new(&mut self.tl_internal_free_kb, tl_internal_free_kb);
        keep_new(&mut self.tl_internal_total_kb, tl_internal_total_kb);
        keep_new(&mut self.tl_external_free_kb, tl_external_free_kb);
        keep_new(&mut self.tl_external_total_kb, tl_external_total_kb);
    }
}

/// Bits 0-1 of `ht.state`: `1` means the power adapter is connected.
const HT_STATE_POWER_ADAPTER_SHIFT: u32 = 0;
const HT_STATE_POWER_ADAPTER_MASK: u32 = 0x3;
/// `ht.state` power-adapter field value for a connected adapter.
const HT_STATE_POWER_ADAPTER_CONNECTED: u32 = 1;
/// Bits 2-5 of `ht.state`: the drying status, the same codes as [`AmsDryStatus`].
const HT_STATE_DRY_STATUS_SHIFT: u32 = 2;
const HT_STATE_DRY_STATUS_MASK: u32 = 0xF;
/// Bit 6 of `ht.state`: the damper is open.
const HT_STATE_DAMPER_SHIFT: u32 = 6;
const HT_STATE_DAMPER_MASK: u32 = 0x1;
/// Bits 7-8 of `ht.state`: the drying sub-status, the same codes as [`AmsDrySubStatus`].
const HT_STATE_DRY_SUB_STATUS_SHIFT: u32 = 7;
const HT_STATE_DRY_SUB_STATUS_MASK: u32 = 0x3;

/// Optional `ht` drying module state from `device.ht`, per BambuStudio's
/// `DevHtDryerModule::ParseV1_0` (`DevDryer.cpp`).
///
/// BambuStudio reads each number as a JSON number or a decimal string, so every numeric field
/// here does too. `total_time` and `remain_time` are minutes: Studio derives the drying hours
/// as `(total_time + 30) / 60`. Only the P3C (`N11`) is known to carry the module.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HtDryerTelemetry {
    /// Current module temperature in °C (`temp_cur`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_f32"
    )]
    pub temp_cur: Option<f32>,
    /// Target temperature in °C (`temp_tar`); below `1` means no target.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_f32"
    )]
    pub temp_tar: Option<f32>,
    /// Humidity level (`humidity_level`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub humidity_level: Option<i32>,
    /// Relative humidity in percent (`humidity_raw`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub humidity_raw: Option<i32>,
    /// Total cycle length in minutes (`total_time`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub total_time: Option<i32>,
    /// Remaining cycle time in minutes (`remain_time`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub remain_time: Option<i32>,
    /// Packed state word; decode with the accessors on this type.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub state: Option<u32>,
    /// Why the module will not dry (`forbid_reason`), as [`DryBlockReason`] codes; see
    /// [`HtDryerTelemetry::forbid_reasons`].
    #[serde(
        default,
        deserialize_with = "super::refill::deserialize_lenient_nullable_vec"
    )]
    pub forbid_reason: Option<Vec<i32>>,
    /// Filament type being dried (`filament`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_string"
    )]
    pub filament: Option<String>,
}

impl HtDryerTelemetry {
    fn state_field(&self, shift: u32, mask: u32) -> Option<u32> {
        Some((self.state? >> shift) & mask)
    }

    /// Whether the module's power adapter is connected (`state` bits 0-1 equal `1`).
    #[must_use]
    pub fn power_adapter_connected(&self) -> Option<bool> {
        self.state_field(HT_STATE_POWER_ADAPTER_SHIFT, HT_STATE_POWER_ADAPTER_MASK)
            .map(|v| v == HT_STATE_POWER_ADAPTER_CONNECTED)
    }

    /// Drying status from `state` bits 2-5.
    #[must_use]
    pub fn dry_status(&self) -> Option<AmsDryStatus> {
        self.state_field(HT_STATE_DRY_STATUS_SHIFT, HT_STATE_DRY_STATUS_MASK)
            .map(|v| AmsDryStatus::from_wire(v as u8))
    }

    /// Whether the damper is open (`state` bit 6).
    #[must_use]
    pub fn damper_open(&self) -> Option<bool> {
        self.state_field(HT_STATE_DAMPER_SHIFT, HT_STATE_DAMPER_MASK)
            .map(|v| v == 1)
    }

    /// Drying sub-status from `state` bits 7-8.
    #[must_use]
    pub fn dry_sub_status(&self) -> Option<AmsDrySubStatus> {
        self.state_field(HT_STATE_DRY_SUB_STATUS_SHIFT, HT_STATE_DRY_SUB_STATUS_MASK)
            .map(|v| AmsDrySubStatus::from_wire(v as u8))
    }

    /// Decodes [`forbid_reason`](Self::forbid_reason) into typed reasons, in reported order.
    #[must_use]
    pub fn forbid_reasons(&self) -> Option<Vec<DryBlockReason>> {
        self.forbid_reason.as_ref().map(|codes| {
            codes
                .iter()
                .copied()
                .map(DryBlockReason::from_code)
                .collect()
        })
    }
}

impl Mergeable for HtDryerTelemetry {
    /// Merges a freshly-parsed `HtDryerTelemetry` into `self`, each field keeping its cached value when absent.
    ///
    /// BambuStudio's `ParseV1_0` writes a field only when its key is present, and the generic
    /// `json_diff::restore_objects` layer carries the rest forward.
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            temp_cur,
            temp_tar,
            humidity_level,
            humidity_raw,
            total_time,
            remain_time,
            state,
            forbid_reason,
            filament,
        } = incoming;
        keep_new(&mut self.temp_cur, temp_cur);
        keep_new(&mut self.temp_tar, temp_tar);
        keep_new(&mut self.humidity_level, humidity_level);
        keep_new(&mut self.humidity_raw, humidity_raw);
        keep_new(&mut self.total_time, total_time);
        keep_new(&mut self.remain_time, remain_time);
        keep_new(&mut self.state, state);
        keep_new(&mut self.forbid_reason, forbid_reason);
        keep_new(&mut self.filament, filament);
    }
}

impl<T: Mergeable> Mergeable for Box<T> {
    /// Merges through the box, so a boxed sub-object recurses like an inline one.
    fn merge_from(&mut self, incoming: &Self) {
        (**self).merge_from(incoming);
    }
}

/// Air purifier (APS) state from `device.aps`, per BambuStudio's `DevAirPurifier.cpp`.
///
/// Leaves out the filter fields (`f_type`, `f_use`, `f_to`) only ha-bambulab reports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirPurifierTelemetry {
    /// Accessory type code (`type` on the wire); meaning unrecorded.
    #[serde(
        default,
        rename = "type",
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub kind: Option<i32>,
    /// Particulate reading (`pm`); unit unrecorded.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub pm: Option<i32>,
    /// Gear code (`gear`); decode with [`AirPurifierTelemetry::purifier_gear`].
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub gear: Option<i32>,
    /// Fan speed (`rpm`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub rpm: Option<i32>,
}

impl AirPurifierTelemetry {
    /// The reported gear as a [`PurifierGear`]; `None` when absent or not a code BambuStudio defines.
    #[must_use]
    pub fn purifier_gear(&self) -> Option<PurifierGear> {
        PurifierGear::from_code(self.gear?)
    }
}

impl Mergeable for AirPurifierTelemetry {
    /// Merges a freshly-parsed `AirPurifierTelemetry` into `self`, each field keeping its cached value when absent.
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            kind,
            pm,
            gear,
            rpm,
        } = incoming;
        keep_new(&mut self.kind, kind);
        keep_new(&mut self.pm, pm);
        keep_new(&mut self.gear, gear);
        keep_new(&mut self.rpm, rpm);
    }
}

impl Mergeable for DeviceTelemetry {
    /// Merges a freshly-parsed `DeviceTelemetry` into `self` field-by-field, instead of
    /// replacing `self` wholesale.
    ///
    /// Same shape as `AmsStatusReport::merge_from` one struct up — a
    /// `device` push touching only one sub-object (e.g. `ctc`) has every other field simply
    /// absent from that message, not explicitly cleared. Replacing `self` wholesale on any
    /// `Some(_)` push wiped the other cached sub-objects (`nozzle`, `extruder`, `airduct`,
    /// `bed`, `ext_tool`) back to `None`.
    ///
    /// Recurses into `nozzle`/`extruder`/`airduct` rather than replacing them
    /// wholesale when both sides have `Some(_)` — confirmed via `pybambu` and `bambuddy`
    /// (see each collection's own `merge_from`) that `device.nozzle.info`,
    /// `device.extruder.info`, and `device.airduct.modeCur`/`modeList`/`parts` can each be
    /// absent independent of their parent sub-object arriving.
    ///
    /// Recurses into `ctc` too — confirmed via BambuStudio's own
    /// `DevChamber::ParseChamberV2_0` (see `CtcTelemetry::merge_from`).
    ///
    /// Recurses into `ext_tool` too — confirmed via BambuStudio's own
    /// `DevExtensionToolParser::ParseV2_0` (see `ExtToolTelemetry::merge_from`).
    ///
    /// Recurses into `bed` too — confirmed via BambuStudio's
    /// `json_diff::restore_objects` generic reconstruction layer (see `BedTelemetry::merge_from`
    /// for the full trace).
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            nozzle,
            extruder,
            airduct,
            ctc,
            bed,
            ext_tool,
            fire_ext,
            bed_temp,
            aps,
            ht,
            holder,
            cam,
        } = incoming;
        merge_opt(&mut self.nozzle, nozzle.as_ref());
        merge_opt(&mut self.extruder, extruder.as_ref());
        merge_opt(&mut self.airduct, airduct.as_ref());
        merge_opt(&mut self.ctc, ctc.as_ref());
        merge_opt(&mut self.bed, bed.as_ref());
        merge_opt(&mut self.ext_tool, ext_tool.as_ref());
        keep_new(&mut self.fire_ext, fire_ext);
        keep_new(&mut self.bed_temp, bed_temp);
        merge_opt(&mut self.aps, aps.as_ref());
        merge_opt(&mut self.ht, ht.as_ref());
        merge_opt(&mut self.holder, holder.as_ref());
        merge_opt(&mut self.cam, cam.as_ref());
    }
}

/// Shift of the rack type in `holder.info2`.
const HOLDER_INFO2_TYPE_SHIFT: u32 = 1;
/// Mask of the rack type, four bits.
const HOLDER_INFO2_TYPE_MASK: u32 = 0xF;

/// A hotend rack's operation, from `device.holder.stat`.
///
/// BambuStudio's `DevNozzleRack::RackStatus` (`RACK_STATUS_*`, `DevNozzleRack.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RackStatus {
    /// Absent, `-1`, or out of range.
    Unknown,
    /// Idle (`0`).
    Idle,
    /// Hotend rack moving to centre (`1`).
    HotendCentre,
    /// Toolhead moving to centre (`2`).
    ToolheadCentre,
    /// Calibrating the hotend rack (`3`).
    CalibrateHotendRack,
    /// Waiting for a hotend to heat (`4`).
    WaitHotendHeating,
    /// Cutting material (`5`).
    CutMaterial,
    /// Unlocking a hotend (`6`).
    UnlockHotend,
    /// Lifting the hotend rack (`7`).
    LiftHotendRack,
    /// Placing a hotend (`8`).
    PlaceHotend,
    /// Picking a hotend (`9`).
    PickHotend,
    /// Locking a hotend (`10`).
    LockHotend,
    /// Moving (`11`).
    Move,
    /// Refreshing hotend information (`12`).
    HotendInfoRefresh,
}

impl RackStatus {
    /// Decodes `holder.stat`; `-1` and every value outside `0..=12` are [`RackStatus::Unknown`].
    #[must_use]
    pub const fn from_wire(code: i32) -> Self {
        match code {
            0 => Self::Idle,
            1 => Self::HotendCentre,
            2 => Self::ToolheadCentre,
            3 => Self::CalibrateHotendRack,
            4 => Self::WaitHotendHeating,
            5 => Self::CutMaterial,
            6 => Self::UnlockHotend,
            7 => Self::LiftHotendRack,
            8 => Self::PlaceHotend,
            9 => Self::PickHotend,
            10 => Self::LockHotend,
            11 => Self::Move,
            12 => Self::HotendInfoRefresh,
            _ => Self::Unknown,
        }
    }
}

/// A hotend rack's type, from `device.holder`.
///
/// BambuStudio's `DevNozzleRack::RackType`. `A` and `B` are the racks that are directly
/// connected, paired with the `ZMULTI_A` (AMS 3H) and `ZMULTI_B` AMS types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RackType {
    /// The AB rack (`0`), which also reads as this when only `info` is present.
    Ab,
    /// Rack type A (`1`).
    A,
    /// Rack type B (`2`).
    B,
    /// Rack type C (`3`).
    C,
}

/// Hotend rack state from `device.holder`, per BambuStudio's `DevNozzleRack::ParseRackInfoV1_0`.
///
/// Present on the H3C, P3C and H2C (ha-bambulab's captures). Decode the packed fields through the accessors.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HolderTelemetry {
    /// Rack status code (`stat`): `-1` unknown, else `0..=12`; read it through [`status`](Self::status).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub stat: Option<i32>,
    /// Calibration status (`info`): `-1` unknown, `0` not calibrated, `1` calibrated.
    ///
    /// Its presence alone marks the rack as type AB when `info2` is absent.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub info: Option<i32>,
    /// Packed rack info (`info2`): bit 0 calibrated, bits 1-4 the rack type; the rest are unmodelled.
    ///
    /// BambuStudio reads it as an int. A decimal string is accepted here too; a negative or
    /// non-numeric value reads `None`.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub info2: Option<u32>,
    /// Current rack job code (`job`); `0` means none. Meanings are unrecorded here.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub job: Option<i32>,
    /// Job step codes (`step`); BambuStudio keeps only the integer entries.
    ///
    /// A string, float or `null` entry is dropped, as BambuStudio's `ParseRackInfoV1_0` does
    /// with its `is_number_integer()` filter.
    #[serde(
        default,
        deserialize_with = "super::refill::deserialize_lenient_nullable_vec"
    )]
    pub step: Option<Vec<i32>>,
    /// Rack position (`pos`), which BambuStudio reads only when the rack is not directly connected.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub pos: Option<i32>,
}

impl HolderTelemetry {
    /// The rack's operation; [`RackStatus::Unknown`] when `stat` is absent or out of range.
    #[must_use]
    pub fn status(&self) -> RackStatus {
        self.stat.map_or(RackStatus::Unknown, RackStatus::from_wire)
    }

    /// The rack type: `info2` bits 1-4 when `info2` is present, else AB when `info` is.
    ///
    /// `None` when neither is present, or when `info2` carries a type BambuStudio does not define.
    #[must_use]
    pub fn rack_type(&self) -> Option<RackType> {
        match self.info2 {
            Some(info2) => match (info2 >> HOLDER_INFO2_TYPE_SHIFT) & HOLDER_INFO2_TYPE_MASK {
                0 => Some(RackType::Ab),
                1 => Some(RackType::A),
                2 => Some(RackType::B),
                3 => Some(RackType::C),
                _ => None,
            },
            None => self.info.map(|_| RackType::Ab),
        }
    }

    /// Whether the rack's hotend docking is calibrated: `info2` bit 0 when present, else `info`.
    ///
    /// `None` when unknown (`info` of `-1`, or neither field present).
    #[must_use]
    pub fn is_calibrated(&self) -> Option<bool> {
        match (self.info2, self.info) {
            (Some(info2), _) => Some(info2 & 1 != 0),
            (None, Some(0)) => Some(false),
            (None, Some(1)) => Some(true),
            _ => None,
        }
    }

    /// Whether the rack is directly connected (type A, B or C), as BambuStudio's `IsDirectConnectedRack`.
    ///
    /// Only a directly connected rack reports hotend temperature state and engagement, and only
    /// a rack that is not reports `pos`.
    #[must_use]
    pub fn is_direct_connected(&self) -> bool {
        matches!(
            self.rack_type(),
            Some(RackType::A | RackType::B | RackType::C)
        )
    }
}

impl Mergeable for HolderTelemetry {
    /// Merges a freshly-parsed `HolderTelemetry` into `self`, each field keeping its cached value when absent.
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            stat,
            info,
            info2,
            job,
            step,
            pos,
        } = incoming;
        keep_new(&mut self.stat, stat);
        keep_new(&mut self.info, info);
        keep_new(&mut self.info2, info2);
        keep_new(&mut self.job, job);
        keep_new(&mut self.step, step);
        keep_new(&mut self.pos, pos);
    }
}

/// Bed telemetry sub-object from `device.bed` on new-protocol printers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BedTelemetry {
    /// Bed info containing composite-packed temperature.
    #[serde(default)]
    pub info: Option<BedInfo>,
    /// Bed heating state (2 = heating).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub state: Option<u32>,
}

impl Mergeable for BedTelemetry {
    /// Merges a freshly-parsed `BedTelemetry` into `self` field-by-field.
    ///
    /// Confirmed against BambuStudio's `json_diff::restore_objects`
    /// (`src/slic3r/Utils/json_diff.cpp`), wired into `MachineObject::parse_json` for any
    /// message tagged `print.msg == 1` ("diff message" — confirmed live in real P1S traffic
    /// via `tests/mocks/P1S_print_sequence.ndjson`'s `print.msg` values `0`/`1`). Before any
    /// field-specific parser runs, `restore_objects` recursively reconstructs the entire
    /// payload against the last-known full state: for every nested object at every depth,
    /// each leaf field independently takes the incoming value if present, otherwise the
    /// cached one. Traced end-to-end in both BambuStudio and OrcaSlicer (identical, not
    /// diverged): `parse_json` → `diff2all` → `jj = j["print"]` → `parse_new_info(jj)` →
    /// `device = print["device"]` → `DevBed::ParseV2_0(device, m_bed)` all operate on the
    /// already-reconstructed tree — so `device.bed.info`/`device.bed.state` each survive a
    /// partial push independently of each other, the same as `ctc`'s `info`/`state`,
    /// even though no field-specific parser (`DevBed.cpp`) ever reads the nested object at
    /// all — the reconstruction layer preserves it regardless of whether anything downstream
    /// consumes it.
    fn merge_from(&mut self, incoming: &Self) {
        let Self { info, state } = incoming;
        merge_opt(&mut self.info, info.as_ref());
        keep_new(&mut self.state, state);
    }
}

/// Bed info segment with composite-packed temperature.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BedInfo {
    /// Composite-packed bed temperature [REF-THER-DECODE].
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub temp: Option<u32>,
}

impl Mergeable for BedInfo {
    /// Keeps the cached `temp` when `incoming` carries none that can be read.
    fn merge_from(&mut self, incoming: &Self) {
        let Self { temp } = incoming;
        keep_new(&mut self.temp, temp);
    }
}

impl BedInfo {
    /// The bed's temperatures unpacked from `temp`; `None` when it is absent.
    #[must_use]
    pub fn temperatures(&self) -> Option<HeaterTemps> {
        Some(unpack_temperature(f64::from(self.temp?)))
    }
}

/// Laser/cutter external tool telemetry from `device.ext_tool`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtToolTelemetry {
    /// Mount state (0 = not mounted, 1 = mounted).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub mount: Option<i32>,
    /// Tool type code (e.g. `"LB00"` = 10W laser, `"LB01"` = 40W laser, `"CP00"` = cutter).
    #[serde(
        default,
        rename = "type",
        deserialize_with = "super::refill::deserialize_string_only"
    )]
    pub tool_type: Option<String>,
    /// Calibration state.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub calib: Option<i32>,
    /// Low-precision mode flag.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_bool"
    )]
    pub low_prec: Option<bool>,
    /// Thermal head temperature.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub th_temp: Option<i32>,
    /// 3D mount state.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub mount_3d: Option<i32>,
}

impl Mergeable for ExtToolTelemetry {
    /// Merges a freshly-parsed `ExtToolTelemetry` into `self` field-by-field.
    ///
    /// Confirmed against BambuStudio's own `DevExtensionToolParser::ParseV2_0`
    /// (`src/slic3r/GUI/DeviceCore/DevExtensionTool.cpp`) for `mount_3d`/`calib` (both parsed
    /// via `DevJsonValParser::ParseVal`'s current-value-as-default overload — absent leaves
    /// the previous value untouched) and `type`/`tool_type` (absent/unrecognized falls
    /// through the type-map lookup without writing `m_tool_type` at all). `mount`/`low_prec`/
    /// `th_temp` aren't modeled by BambuStudio at all — extended uniformly here for
    /// consistency with every other `merge_from` in this file, same as `DeviceTelemetry::merge_from` extending
    /// nozzle/extruder/airduct together once the pattern was established for one.
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            mount,
            tool_type,
            calib,
            low_prec,
            th_temp,
            mount_3d,
        } = incoming;
        keep_new(&mut self.mount, mount);
        keep_new(&mut self.tool_type, tool_type);
        keep_new(&mut self.calib, calib);
        keep_new(&mut self.low_prec, low_prec);
        keep_new(&mut self.th_temp, th_temp);
        keep_new(&mut self.mount_3d, mount_3d);
    }
}

/// Wrap block holding nozzle characteristics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NozzleCollection {
    /// Polymorphic array representing active carriages and tool configurations.
    ///
    /// `None` means this push's `info` key was absent from the wire — leave previously cached
    /// entries untouched. `Some(vec![])` means the key was present but empty, which (per
    /// `NozzleCollection::merge_from`) replaces the cached entries with an empty list.
    /// Confirmed against BambuStudio's `json_diff::restore_objects` (`src/slic3r/Utils/
    /// json_diff.cpp`) — its generic recursive JSON-delta merge treats a present array
    /// differing from the last-known value as the new authoritative value (including an empty
    /// array replacing a non-empty one), and only an absent key as "carry the old value
    /// forward." `#[serde(default)]` on `Option<Vec<_>>` gives this distinction for free
    /// (absent key -> `None`, present key -> `Some(_)` however short) — previously both
    /// collapsed to the same empty `Vec` (same shape as the `AmsTray` fix).
    ///
    /// Anything but a list of entries is `None` too. X1C firmware `01.08.02.00` sends an integer
    /// here (#887, `reference/03_mqtt_telemetry.md` [REF-NOZZLE-KEYS]). A list with a bad entry
    /// is dropped whole, so that a partial one never replaces the cache.
    #[serde(default, deserialize_with = "super::refill::deserialize_lenient_opt")]
    pub info: Option<Vec<NozzleInfo>>,

    /// Bitmask of physically present nozzle IDs (HotendRack).
    #[serde(default, deserialize_with = "super::loose::deserialize_opt_wire_word")]
    pub exist: Option<WireWord>,

    /// Nozzle state bitmask.
    #[serde(default, deserialize_with = "super::loose::deserialize_opt_wire_word")]
    pub state: Option<WireWord>,

    /// Tool-change source nozzle ID.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub src_id: Option<u32>,

    /// Tool-change target nozzle ID.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub tar_id: Option<u32>,

    /// Bitmask of hotends whose tool is connected, indexed by [`NozzleInfo::addr_id`] (`hc`).
    ///
    /// BambuStudio reads it into `DevNozzle::m_hc_state` (`DevNozzleSystemParser::ParseV2_0`).
    /// Read it through [`is_tool_lost_in_holder`](Self::is_tool_lost_in_holder).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub hc: Option<u32>,
}

impl NozzleCollection {
    /// Whether `nozzle` is physically present, from `exist` indexed by [`NozzleInfo::id`].
    ///
    /// `None` when `exist` is absent or unreadable. BambuStudio's `DevNozzle::m_is_exist` then keeps its
    /// default of present; this accessor leaves that choice to the caller.
    ///
    /// Don't infer presence from the entry itself. A serial of `"N/A"` with no temperature
    /// rating also describes a fitted hotend without a chip, such as the H2C's fixed left one
    /// (id 1), and [`NozzleInfo::diameter`] and [`NozzleInfo::stat`] don't state it either.
    #[must_use]
    pub fn is_present(&self, nozzle: &NozzleInfo) -> Option<bool> {
        Some(bit_set(self.exist?.value()?, u32::from(nozzle.id)))
    }

    /// `exist` for code that acts on it: `None` when absent, and no bit set when unreadable.
    pub(crate) fn exist_bits(&self) -> Option<u32> {
        self.exist.map(|word| word.value().unwrap_or(0))
    }

    /// Whether a guard may act on `nozzle`: `exist` is absent or has its bit.
    pub(crate) fn may_be_present(&self, nozzle: &NozzleInfo) -> bool {
        self.exist_bits()
            .is_none_or(|bits| bit_set(bits, u32::from(nozzle.id)))
    }

    /// Whether `nozzle`'s tool is connected but its hotend is gone (`hc` bit set, `exist` bit clear).
    ///
    /// BambuStudio's `DevNozzle::IsToolLostInHolder` is `m_hc_state && !m_is_exist`, and both
    /// default to `true` when the push omits `hc`, `addr_id` or `exist`. This returns `false` in
    /// those cases instead, so a push that never carried the rack fields cannot report a lost tool.
    #[must_use]
    pub fn is_tool_lost_in_holder(&self, nozzle: &NozzleInfo) -> bool {
        let (Some(hc), Some(addr_id)) = (self.hc, nozzle.addr_id) else {
            return false;
        };
        bit_set(hc, addr_id) && self.is_present(nozzle) == Some(false)
    }

    /// `nozzle`'s filament engagement, `None` for a hotend that is not present.
    ///
    /// Applies BambuStudio's `DevNozzle::GetFilamentEngagementStatus` rule that an empty
    /// position reads [`FilamentEngagement::None`]. With `exist` absent the hotend counts as
    /// present, as in BambuStudio.
    #[must_use]
    pub fn filament_engagement_of(&self, nozzle: &NozzleInfo) -> FilamentEngagement {
        if self.is_present(nozzle) == Some(false) {
            return FilamentEngagement::None;
        }
        nozzle.filament_engagement()
    }

    /// Number of hotends the rack is reading, `state` bits 4-7; `0` when idle.
    ///
    /// BambuStudio's `DevNozzleSystem::m_reading_count`. Non-zero means a read is in progress.
    #[must_use]
    pub fn rack_reading_count(&self) -> Option<u8> {
        self.state_field(
            NOZZLE_STATE_READING_COUNT_SHIFT,
            NOZZLE_STATE_READING_COUNT_MASK,
        )
    }

    /// Index of the hotend being read, `state` bits 8-11 (`m_reading_idx`).
    #[must_use]
    pub fn reading_index(&self) -> Option<u8> {
        self.state_field(
            NOZZLE_STATE_READING_INDEX_SHIFT,
            NOZZLE_STATE_READING_INDEX_MASK,
        )
    }

    /// Raw reading-target byte, `state` bits 13-20 (`m_reading_nozzle_id_flag`).
    ///
    /// `0` means no read, `0xFF` means every hotend, and any other value is the
    /// position id (`0x10 + addr_id`) of the one hotend being read. It is a position id, not a
    /// bitmask. See [`is_being_read`](Self::is_being_read).
    #[must_use]
    pub fn reading_nozzle_flag(&self) -> Option<u8> {
        self.state_field(
            NOZZLE_STATE_READING_TARGET_SHIFT,
            NOZZLE_STATE_READING_TARGET_MASK,
        )
    }

    /// Whether `nozzle` is being read: the target byte is `0xFF` or its position id.
    ///
    /// BambuStudio's `DevicePageHotendSlotStateResolver::ResolveOpState`.
    #[must_use]
    pub fn is_being_read(&self, nozzle: &NozzleInfo) -> bool {
        self.reading_nozzle_flag().is_some_and(|flag| {
            flag != 0 && (flag == NOZZLE_READING_ALL || nozzle.position_id() == Some(flag))
        })
    }

    fn state_field(&self, shift: u32, mask: u32) -> Option<u8> {
        Some(((self.state?.value()? >> shift) & mask) as u8)
    }
}

/// Whether bit `index` of `bits` is set; an index past the word is clear.
fn bit_set(bits: u32, index: u32) -> bool {
    bits.checked_shr(index)
        .is_some_and(|shifted| shifted & 1 != 0)
}

impl Mergeable for NozzleCollection {
    /// Merges a freshly-parsed `NozzleCollection` into `self` field-by-field.
    ///
    /// Confirmed via `pybambu` and `bambuddy` (see `DeviceTelemetry::merge_from`) —
    /// `device.nozzle.info` can be absent from a push while sibling `device.nozzle` fields
    /// change, and must not be treated as "nozzle info cleared." `info` is now
    /// `Option<Vec<_>>` (see its doc comment) so a present-but-empty push actually clears —
    /// wholesale replace, not a keyed per-entry merge, matching BambuStudio's own
    /// `DevNozzleSystemParser::ParseV2_0` (`system->ClearNozzles()` + full rebuild whenever
    /// `nozzle.info` is present in the already-reconstructed snapshot).
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            info,
            exist,
            state,
            src_id,
            tar_id,
            hc,
        } = incoming;
        keep_new(&mut self.hc, hc);
        keep_new(&mut self.info, info);
        keep_new(&mut self.exist, exist);
        keep_new(&mut self.state, state);
        keep_new(&mut self.src_id, src_id);
        keep_new(&mut self.tar_id, tar_id);
    }
}

/// Dynamic extruder nozzle details.
///
/// Integrates both legacy abbreviated keys (standard platforms) and descriptive keys
/// (IDEX platforms) to provide unified schema matching.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NozzleInfo {
    /// Extruder carriage index (0 = Right/Main, 1 = Left/Deputy), or on H2C, a packed rack
    /// slot: high nibble (bits 4–7) `1` flags a rack-stored spare nozzle, low nibble (bits
    /// 0–3) is the slot index within the rack — see [`NozzleInfo::is_rack_stored()`].
    pub id: u8,

    /// Nozzle orifice diameter in millimeters (e.g. 0.4).
    ///
    /// **Can be stale.** An empty hotend is still reported in `nozzle_info`, carrying the
    /// diameter of the nozzle it last held — measured on an idle H2C, where an unoccupied
    /// position read `diameter: 0.4` alongside `max_temp: 0` and serial `"N/A"`. Establish
    /// presence with [`NozzleCollection::is_present()`] before trusting this.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_f32"
    )]
    pub diameter: Option<f32>,

    /// Target maximum temperature (Standard Platform abbreviated representation). Each of the
    /// four values below has two wire spellings; read them through [`max_temp_c`](Self::max_temp_c),
    /// [`serial`](Self::serial), [`filament_colour`](Self::filament_colour) and
    /// [`filament_id`](Self::filament_id), which fall back from one to the other.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub tm: Option<u32>,

    /// Target maximum temperature (IDEX Platform verbose representation).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub max_temp: Option<u32>,

    /// Core physical nozzle composition or tool type designation.
    ///
    /// **Two vocabularies by generation.** Legacy printers report the nozzle *material* here
    /// (e.g. `"hardened_steel"`, `"stainless_steel"`); H2-generation printers report a packed
    /// tool code instead: tool (`H` hotend), flow (`"HH"` = high flow, `"HS"` = standard), then
    /// a material digit pair (`00` stainless, `01` hardened, `05` tungsten carbide), e.g.
    /// `"HH01"`. Do not assume one and parse the other. The related but distinct
    /// `nozzle_id` on a K-profile entry uses the flow-code vocabulary only — see
    /// [`crate::diagnostics::KProfileEntry::nozzle_id`].
    #[serde(
        default,
        rename = "type",
        deserialize_with = "super::refill::deserialize_string_only"
    )]
    pub nozzle_type: Option<String>,

    /// Normalized physical wear tracker value.
    ///
    /// A float: H2C, P2S and X2D send `0.0`, and BambuStudio stores it as `float m_wear`
    /// (`DevNozzleSystem.h`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_f32"
    )]
    pub wear: Option<f32>,

    /// Hotend manufacturer serial number (verbose IDEX platform representation).
    #[serde(default, deserialize_with = "super::refill::deserialize_string_only")]
    pub serial_number: Option<String>,

    /// Hotend manufacturer serial number (standard platform abbreviated representation).
    #[serde(default, deserialize_with = "super::refill::deserialize_string_only")]
    pub sn: Option<String>,

    /// Physical filament color hex code loaded into the extruder.
    #[serde(default, deserialize_with = "super::refill::deserialize_string_only")]
    pub filament_colour: Option<String>,

    /// Abbreviated filament color hex code.
    #[serde(default, deserialize_with = "super::refill::deserialize_string_only")]
    pub color_m: Option<String>,

    /// Filament preset calibration index.
    #[serde(default, deserialize_with = "super::refill::deserialize_string_only")]
    pub filament_id: Option<String>,

    /// Abbreviated filament preset calibration index.
    #[serde(default, deserialize_with = "super::refill::deserialize_string_only")]
    pub fila_id: Option<String>,

    /// Nozzle status bitmask.
    ///
    /// **Not a presence indicator.** It read `0` on every entry of an H2C's `nozzle_info`,
    /// occupied and empty alike — use [`NozzleCollection::is_present()`] instead.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub stat: Option<u32>,

    /// Cumulative print time for this individual hotend.
    ///
    /// A wear/usage counter tied to the physical hotend rather than the position it sits in,
    /// which is what makes it meaningful on a rack machine where hotends are swapped between
    /// slots. Reported by H2C Vortek rack hotends; absent elsewhere — BambuStudio guards it with
    /// `if (njon.contains("p_t"))` and a `/*maybe not contains*/` note
    /// (`DevNozzleSystem.cpp`, parsing the same `device.nozzle` push this field comes
    /// from).
    ///
    /// **Units are seconds.** BambuStudio's nozzle-rack panel names the value `usedSeconds` and
    /// formats it as `usedSeconds / 3600` hours, falling back to `usedSeconds / 60` minutes
    /// under an hour and displaying `"0 h"` below a minute
    /// (`wgtDeviceNozzleRackUpdate.cpp`). ha-bambulab agrees independently, dividing by
    /// 3600 for an hours sensor (`definitions.py`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub p_t: Option<u64>,

    /// Packed AMS routing for this nozzle: low byte = slot, next byte = `ams_id`, low byte `0xFF`
    /// = no slot. Read it through [`current_ams_slot`](Self::current_ams_slot).
    ///
    /// Sent on every `nozzle.info[]` entry of an H3C (ha-bambulab's `MOCK-H3C.json`, e.g.
    /// `{"id":16,"addr_id":0,"bind_ams":[],"snow":8192}`, which is unit 32 slot 0). BambuStudio
    /// reads it in `DevNozzleSystemParser::ParseV2_0` (`DevNozzleSystem.cpp`). It is the only
    /// signal that an AMS 3P slot's filament is in a hotend: bambuddy's `rack_slot_in_hotend`
    /// (`utils/tray_ids.py`, P3C issue #3737, tested on a P3C) compares it with
    /// `(33 << 8) | slot`, because the AMS 3P's tray `state` does not change with loading.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub snow: Option<u32>,

    /// The rack dock address of this hotend (`0..=8` on the H3C's `MOCK-H3C.json`).
    ///
    /// The dock's position is `0x10 + addr_id`. It survives a pick-up: a mounted hotend reports
    /// `id: 0` and keeps its `addr_id`, which is how BambuStudio finds it again
    /// (`DevNozzleSystem::GetNozzleOptByAddrId`, `DevNozzleSystem.cpp`). It also names the hotend's
    /// own rack AMS slot and external input (`255 - addr_id`), which the rack's automatic mapping
    /// follows: see [`crate::ams::MappingNozzles`]. BambuStudio reads it as an integer
    /// (`DevNozzleSystemParser::ParseV2_0`).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub addr_id: Option<u32>,

    /// AMS ids bound to this nozzle (raw list).
    ///
    /// Sub-AMS units (an AMS, AMS 2 Pro or AMS-HT attached to the hotend) whose every tray the
    /// hotend can reach. `null` on some entries and `[]` on others in `MOCK-H3C.json`, which
    /// means no sub-AMS; BambuStudio reads an int list (`DevNozzleSystemParser::ParseV2_0`,
    /// `DevNozzleSystem.cpp`). The rack's automatic mapping reads it
    /// (`_collect_mapping_hotend_item_candidates`, `DevMapping.cpp`); no capture with a non-empty
    /// one exists, so that part of the port is untested against hardware.
    #[serde(
        default,
        deserialize_with = "super::refill::deserialize_lenient_nullable_vec"
    )]
    pub bind_ams: Option<Vec<u32>>,

    /// Packed hotend temperature: bits 0-15 current, bits 16-31 target, in °C.
    ///
    /// Rack hotends send it always packed, never as a plain actual. Read it through
    /// [`temperatures`](Self::temperatures).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub temp: Option<u32>,

    /// Hotend switch count (`c_t`): how many times this hotend has been swapped in.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub c_t: Option<u32>,
}

impl NozzleInfo {
    /// The hotend's current and target temperature, unpacked from [`temp`](Self::temp).
    ///
    /// BambuStudio's `DevNozzleSystemParser::ParseV2_0` splits it into 16-bit halves with no
    /// threshold, unlike [`unpack_temperature`], which treats a value up to 500 as an actual
    /// reading only. The two agree for any real reading, since a non-zero target puts the raw
    /// value above 65535.
    #[must_use]
    pub fn temperatures(&self) -> Option<HeaterTemps> {
        let raw = self.temp?;
        Some(HeaterTemps {
            actual: (raw & NOZZLE_TEMP_HALF_MASK) as u16,
            target: (raw >> NOZZLE_TEMP_TARGET_SHIFT) as u16,
        })
    }

    /// How many times this hotend has been swapped in, from [`c_t`](Self::c_t).
    #[must_use]
    pub fn switch_count(&self) -> Option<u32> {
        self.c_t
    }

    /// The rack hotend's temperature state, `stat` bits 3-4; `None` when `stat` is absent.
    ///
    /// BambuStudio reads it only when the rack is directly connected
    /// ([`HolderTelemetry::is_direct_connected`]) and ignores it otherwise, so gate on that.
    #[must_use]
    pub fn rack_temperature_state(&self) -> Option<RackHotendTempState> {
        let field = (self.stat? >> NOZZLE_STAT_TEMP_STATE_SHIFT) & NOZZLE_STAT_TEMP_STATE_MASK;
        Some(match field {
            1 => RackHotendTempState::Heating,
            2 => RackHotendTempState::Keeping,
            3 => RackHotendTempState::Cooling,
            _ => RackHotendTempState::Idle,
        })
    }

    /// Filament engagement at the inlet, `stat` bits 6-8; [`FilamentEngagement::None`] when `stat` is absent.
    ///
    /// BambuStudio's `DevNozzle::GetFilamentEngagementStatus` also reports none for a hotend that
    /// is not present; use [`NozzleCollection::filament_engagement_of`] for that.
    #[must_use]
    pub fn filament_engagement(&self) -> FilamentEngagement {
        let field = self.stat.map_or(0, |stat| {
            (stat >> NOZZLE_STAT_INLET_FIELD_SHIFT) & NOZZLE_STAT_INLET_FIELD_MASK
        });
        match field {
            1 => FilamentEngagement::Suspect,
            2 => FilamentEngagement::Engaged,
            _ => FilamentEngagement::None,
        }
    }

    /// The hotend's position id: `0x10 + addr_id` when it has a dock address, else [`id`](Self::id).
    ///
    /// BambuStudio's `DevNozzle::GetNozzlePosId`.
    fn position_id(&self) -> Option<u8> {
        match self.addr_id {
            Some(addr) => addr
                .checked_add(NOZZLE_POSITION_BASE)
                .and_then(|pos| u8::try_from(pos).ok()),
            None => Some(self.id),
        }
    }

    /// Currently routed `(ams_id, slot_id)`, decoded from [`snow`](Self::snow).
    ///
    /// Same layout and `0xFF` rule as [`ExtruderInfo::current_ams_slot`]; BambuStudio's
    /// `DevNozzleSystemParser::ParseV2_0` (`DevNozzleSystem.cpp`) documents the nozzle field the
    /// same way (low byte slot, `0xff` = none, next byte `ams_id`).
    #[must_use]
    pub fn current_ams_slot(&self) -> Option<(u8, u8)> {
        decode_ams_slot_field(self.snow)
    }

    /// Maximum rated temperature in °C, from `max_temp` (IDEX spelling) or else `tm`.
    #[must_use]
    pub fn max_temp_c(&self) -> Option<u32> {
        self.max_temp.or(self.tm)
    }

    /// Hotend serial number, from `serial_number` (IDEX spelling) or else `sn`.
    #[must_use]
    pub fn serial(&self) -> Option<&str> {
        self.serial_number.as_deref().or(self.sn.as_deref())
    }

    /// Loaded filament colour hex code, from `filament_colour` or else `color_m`.
    #[must_use]
    pub fn filament_colour(&self) -> Option<&str> {
        self.filament_colour.as_deref().or(self.color_m.as_deref())
    }

    /// Filament preset id, from `filament_id` or else `fila_id`.
    #[must_use]
    pub fn filament_id(&self) -> Option<&str> {
        self.filament_id.as_deref().or(self.fila_id.as_deref())
    }

    /// Returns whether this entry is a rack-stored spare nozzle rather than an installed one.
    ///
    /// Confirmed directly against BambuStudio's source
    /// (`DevNozzleSystem.cpp`, `DevNozzleSystemParser::ParseV2_0`) — rack-stored spare
    /// nozzles are appended to the *same* `nozzle.info` array as installed ones, distinguished
    /// by `DevUtil::get_hex_bits(id, 1) == 1`. `get_hex_bits(num, pos, base=10)` extracts the
    /// 4-bit **nibble** at `pos*4` (`(num >> (pos*4)) & 0xF`), not a single bit — so this
    /// checks the *high* nibble (bits 4–7) of `id`, matching `reference/04_toolhead_thermal_
    /// motion.md`'s independently-documented H2C rack range of ids `16`-`21` (all of which
    /// have high nibble `1`; the low nibble `id & 0xF` is the rack slot index). Reachable on
    /// real hardware: H2C ("2 Slots, up to 7 active nozzles" per `MODEL_MATRIX.csv`) is a
    /// currently-modeled printer with existing rack-aware code elsewhere
    /// (`src/client/thermal.rs`'s H2C nozzle-ID validation, `src/quirks/mod.rs`).
    pub fn is_rack_stored(&self) -> bool {
        (self.id >> 4) & 0xF == 1
    }

    /// What kind of tool this entry is, decoded from [`nozzle_type`](Self::nozzle_type), or `None`
    /// when the type is absent or not recognised as a tool.
    ///
    /// BambuStudio's `s_parse_nozzle_type` (`DevNozzleSystem.cpp`): a legacy material name or
    /// `"N/A"` is a hotend; a code of four or more characters is a hotend for `H`, a cutter for
    /// `C`, a laser for `L` and a fan for `F`, and no tool for any other letter. A shorter
    /// unrecognised string is no tool.
    #[must_use]
    pub fn tool(&self) -> Option<NozzleTool> {
        parse_nozzle_type(self.nozzle_type.as_deref()).0
    }

    /// The flow type, decoded from [`nozzle_type`](Self::nozzle_type), or `None` when it has none.
    ///
    /// BambuStudio's `s_parse_nozzle_type` never resets its flow, which starts as standard, so a
    /// legacy material name, an `H` code with an unknown flow letter and a short unrecognised
    /// string are all [`NozzleFlow::Standard`]. Only `"N/A"`, a code of four or more characters
    /// that doesn't start with `H`, and an absent type have none.
    #[must_use]
    pub fn flow(&self) -> Option<NozzleFlow> {
        parse_nozzle_type(self.nozzle_type.as_deref()).1
    }

    /// The orifice diameter in mm that BambuStudio uses: a `-<diameter>` suffix of an `H` code
    /// (`"HS01-0.6"`, rounded to 0.1), else [`diameter`](Self::diameter), else `0.0`.
    #[must_use]
    pub fn effective_diameter(&self) -> f32 {
        let from_type = self
            .nozzle_type
            .as_deref()
            .filter(|t| is_hotend_code(t))
            .and_then(|t| t.split_once(NOZZLE_DIAMETER_SEPARATOR))
            .and_then(|(_, d)| d.trim().parse::<f32>().ok())
            .filter(|d| *d > 0.0)
            .map(|d| libm::roundf(d * NOZZLE_DIAMETER_ROUND) / NOZZLE_DIAMETER_ROUND);
        from_type.or(self.diameter).unwrap_or(0.0)
    }

    /// Whether filament is engaged at this hotend's inlet, decoded from [`stat`](Self::stat).
    ///
    /// BambuStudio sets `HasFilamentAtNozzleInlet` on a directly connected rack when `stat` is
    /// present and bit 5 is set or bits 6 to 8 are not zero (`DevNozzleSystemParser::ParseV2_0`).
    /// With no `stat` it is `false`.
    #[must_use]
    pub fn has_filament_at_inlet(&self) -> bool {
        self.stat.is_some_and(|stat| {
            stat & NOZZLE_STAT_INLET_BIT != 0
                || (stat >> NOZZLE_STAT_INLET_FIELD_SHIFT) & NOZZLE_STAT_INLET_FIELD_MASK != 0
        })
    }
}

/// A rack hotend's temperature state, from `device.nozzle.info[].stat` bits 3-4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RackHotendTempState {
    /// Not heating (`0`).
    Idle,
    /// Heating up (`1`).
    Heating,
    /// Holding its target (`2`).
    Keeping,
    /// Cooling down (`3`).
    Cooling,
}

/// Whether filament is engaged at a hotend's inlet, from `device.nozzle.info[].stat` bits 6-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FilamentEngagement {
    /// No filament, or a value BambuStudio does not name.
    None,
    /// Filament may be engaged (`1`).
    Suspect,
    /// Filament is engaged (`2`).
    Engaged,
}

/// What a `device.nozzle.info[]` entry is, from its `type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NozzleTool {
    /// A hotend.
    Hotend,
    /// A cutter.
    Cutter,
    /// A laser.
    Laser,
    /// A fan.
    Fan,
}

/// A hotend's flow type, as BambuStudio's `NozzleFlowType` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NozzleFlow {
    /// Standard flow (`S_FLOW`).
    Standard,
    /// High flow (`H_FLOW`).
    HighFlow,
    /// TPU high flow (`U_FLOW`).
    TpuHighFlow,
    /// TPU285 (`T_FLOW`).
    Tpu285,
    /// E3D high flow (`E_FLOW`).
    E3dHighFlow,
}

impl NozzleFlow {
    /// The `volume_type` a slice file writes for a filament sliced over several flows.
    pub const HYBRID_VOLUME_TYPE: &'static str = "Hybrid";

    /// The `volume_type` string a slice file writes for this flow.
    #[must_use]
    pub const fn volume_type(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::HighFlow => "High Flow",
            Self::TpuHighFlow => "TPU High Flow",
            Self::Tpu285 => "TPU285",
            Self::E3dHighFlow => "E3D High Flow",
        }
    }

    /// Decodes a slice file's `volume_type` string, or `None` for one it doesn't know.
    ///
    /// BambuStudio's `DevNozzle::ToNozzleFlowType(const std::string&)`: `Standard`, `High Flow`,
    /// `TPU High Flow`, `TPU285` and `E3D High Flow`. `Hybrid` and anything else are `None`.
    #[must_use]
    pub fn from_volume_type(volume_type: &str) -> Option<Self> {
        [
            Self::Standard,
            Self::HighFlow,
            Self::TpuHighFlow,
            Self::Tpu285,
            Self::E3dHighFlow,
        ]
        .into_iter()
        .find(|flow| flow.volume_type() == volume_type)
    }
}

/// Legacy material names BambuStudio's `NozzleTypeStrToEumn` accepts as a hotend `type`.
const LEGACY_NOZZLE_TYPES: [&str; 6] = [
    "undefine",
    "hardened_steel",
    "stainless_steel",
    "tungsten_carbide",
    "brass",
    "E3D",
];
/// The `type` the firmware reports for a hotend it cannot identify.
const NOZZLE_TYPE_UNKNOWN: &str = "N/A";
/// Shortest packed tool code (`"HS01"`) BambuStudio's `s_parse_nozzle_type` reads.
const NOZZLE_TYPE_CODE_MIN_LEN: usize = 4;
/// The tool letter of a hotend code.
const NOZZLE_TYPE_HOTEND: u8 = b'H';
/// The tool letter of a cutter code.
const NOZZLE_TYPE_CUTTER: u8 = b'C';
/// The tool letter of a laser code.
const NOZZLE_TYPE_LASER: u8 = b'L';
/// The tool letter of a fan code.
const NOZZLE_TYPE_FAN: u8 = b'F';
/// The flow letters (a hotend code's second character) BambuStudio's `_str2_nozzle_flow_type` reads as high flow.
const NOZZLE_FLOW_HIGH: [u8; 2] = *b"HE";
/// The flow letter of a TPU high-flow hotend.
const NOZZLE_FLOW_TPU_HIGH: u8 = b'U';
/// The flow letter of a TPU285 hotend.
const NOZZLE_FLOW_TPU_285: u8 = b'T';
/// The flow letter of an E3D high-flow hotend.
const NOZZLE_FLOW_E3D_HIGH: u8 = b'B';
/// Separates a hotend code from its diameter suffix (`"HS01-0.6"`).
const NOZZLE_DIAMETER_SEPARATOR: char = '-';
/// Scale of the diameter rounding, one decimal place.
const NOZZLE_DIAMETER_ROUND: f32 = 10.0;
/// `stat` bit that reports filament at the inlet.
const NOZZLE_STAT_INLET_BIT: u32 = 1 << 5;
/// Shift of the `stat` field whose non-zero value reports filament at the inlet.
const NOZZLE_STAT_INLET_FIELD_SHIFT: u32 = 6;
/// Mask of that field, three bits.
const NOZZLE_STAT_INLET_FIELD_MASK: u32 = 0x7;
/// Shift of the `stat` field holding a rack hotend's temperature state.
const NOZZLE_STAT_TEMP_STATE_SHIFT: u32 = 3;
/// Mask of that field, two bits.
const NOZZLE_STAT_TEMP_STATE_MASK: u32 = 0x3;
/// Mask of one 16-bit half of a packed rack hotend `temp`.
const NOZZLE_TEMP_HALF_MASK: u32 = 0xFFFF;
/// Shift of the target half of a packed rack hotend `temp`.
const NOZZLE_TEMP_TARGET_SHIFT: u32 = 16;
/// Added to a rack dock's `addr_id` to give its position id.
const NOZZLE_POSITION_BASE: u32 = 0x10;
/// Shift of the rack reading count in `nozzle.state`.
const NOZZLE_STATE_READING_COUNT_SHIFT: u32 = 4;
/// Mask of the rack reading count, four bits.
const NOZZLE_STATE_READING_COUNT_MASK: u32 = 0xF;
/// Shift of the rack reading index in `nozzle.state`.
const NOZZLE_STATE_READING_INDEX_SHIFT: u32 = 8;
/// Mask of the rack reading index, four bits.
const NOZZLE_STATE_READING_INDEX_MASK: u32 = 0xF;
/// Shift of the reading-target byte in `nozzle.state`.
const NOZZLE_STATE_READING_TARGET_SHIFT: u32 = 13;
/// Mask of the reading-target byte, eight bits.
const NOZZLE_STATE_READING_TARGET_MASK: u32 = 0xFF;
/// Reading-target byte meaning every hotend is being read.
const NOZZLE_READING_ALL: u8 = 0xFF;

/// Whether `nozzle_type` is a hotend code that carries a flow letter: `H` and four or more characters.
fn is_hotend_code(nozzle_type: &str) -> bool {
    nozzle_type.len() >= NOZZLE_TYPE_CODE_MIN_LEN && nozzle_type.as_bytes()[0] == NOZZLE_TYPE_HOTEND
}

/// Decodes a nozzle `type` into its tool and flow, as BambuStudio's `s_parse_nozzle_type` does.
fn parse_nozzle_type(nozzle_type: Option<&str>) -> (Option<NozzleTool>, Option<NozzleFlow>) {
    let Some(nozzle_type) = nozzle_type else {
        return (None, None);
    };
    if LEGACY_NOZZLE_TYPES.contains(&nozzle_type) {
        return (Some(NozzleTool::Hotend), Some(NozzleFlow::Standard));
    }
    if nozzle_type == NOZZLE_TYPE_UNKNOWN {
        return (Some(NozzleTool::Hotend), None);
    }
    if nozzle_type.len() < NOZZLE_TYPE_CODE_MIN_LEN {
        return (None, Some(NozzleFlow::Standard));
    }
    let bytes = nozzle_type.as_bytes();
    match bytes[0] {
        NOZZLE_TYPE_HOTEND => {
            let flow = match bytes[1] {
                letter if NOZZLE_FLOW_HIGH.contains(&letter) => NozzleFlow::HighFlow,
                NOZZLE_FLOW_TPU_HIGH => NozzleFlow::TpuHighFlow,
                NOZZLE_FLOW_TPU_285 => NozzleFlow::Tpu285,
                NOZZLE_FLOW_E3D_HIGH => NozzleFlow::E3dHighFlow,
                // `S`, `A`, `X` and every unknown letter keep the standard default.
                _ => NozzleFlow::Standard,
            };
            (Some(NozzleTool::Hotend), Some(flow))
        }
        NOZZLE_TYPE_CUTTER => (Some(NozzleTool::Cutter), None),
        NOZZLE_TYPE_LASER => (Some(NozzleTool::Laser), None),
        NOZZLE_TYPE_FAN => (Some(NozzleTool::Fan), None),
        _ => (None, None),
    }
}

/// Active-extruder index in `extruder.state` meaning the printer is switching extruders.
const EXTRUDER_INDEX_SWITCHING: u8 = 0xF;

/// IDEX extruder collection from `device.extruder` [REF-THER-DECODE §Dual-Extruder].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtruderCollection {
    /// Per-extruder thermal and routing entries (id 0 = right/main, id 1 = left/deputy).
    ///
    /// `Option<Vec<_>>` for the same absent-vs-present-empty reason as `NozzleCollection.info`
    /// — see its doc comment.
    #[serde(default)]
    pub info: Option<Vec<ExtruderInfo>>,

    /// Bitmask: low 4 bits = extruder count, bits 4–7 = active extruder index (`0xF` while switching).
    #[serde(default, deserialize_with = "super::loose::deserialize_opt_wire_word")]
    pub state: Option<WireWord>,
}

impl ExtruderCollection {
    /// The active extruder's index from the `state` bitmask, matching [`ExtruderInfo::id`].
    ///
    /// `None` when `state` is absent, or while the printer is switching extruders.
    /// [`is_switching_extruders`](Self::is_switching_extruders) tells the two apart. For an
    /// absent `state`, BambuStudio keeps its default of extruder 0 (`m_current_extder_id`).
    #[must_use]
    pub fn active_extruder_index(&self) -> Option<u8> {
        self.raw_active_index()
            .filter(|&index| index != EXTRUDER_INDEX_SWITCHING)
    }

    /// Whether the printer is switching extruders, so that none is active.
    ///
    /// The active index then reads `0xF`. BambuStudio's `DevExtderSystem::GetExtderById`
    /// returns no extruder for it and logs "the extruder maybe changing".
    #[must_use]
    pub fn is_switching_extruders(&self) -> bool {
        self.raw_active_index() == Some(EXTRUDER_INDEX_SWITCHING)
    }

    /// Bits 4–7 of `state`, undecoded.
    fn raw_active_index(&self) -> Option<u8> {
        Some(((self.state?.value()? >> 4) & 0xF) as u8)
    }

    /// Returns the extruder count extracted from the `state` bitmask.
    pub fn extruder_count(&self) -> u8 {
        self.state
            .and_then(WireWord::value)
            .map_or(0, |s| (s & 0xF) as u8)
    }
}

impl Mergeable for ExtruderCollection {
    /// Merges a freshly-parsed `ExtruderCollection` into `self` field-by-field.
    ///
    /// Confirmed via `pybambu` and `bambuddy` (see `DeviceTelemetry::merge_from`) —
    /// `device.extruder.info` can be absent from a push while sibling `device.extruder`
    /// fields change, and must not be treated as "extruder info cleared." `info` is
    /// now `Option<Vec<_>>` (see its doc comment) so a present-but-empty push actually clears
    /// — wholesale replace, matching BambuStudio's own `ExtderSystemParser::ParseV2_0`
    /// (`system->m_extders.clear()` + full rebuild).
    fn merge_from(&mut self, incoming: &Self) {
        let Self { info, state } = incoming;
        if let Some(info) = info {
            let mut info = info.clone();
            // The array replaces the cache, but a reading it lacks is not a reading gone: the
            // cold-extrusion check must not turn to another extruder's temperature.
            for entry in &mut info {
                if let Some(cached) = self.info.iter().flatten().find(|e| e.id == entry.id) {
                    entry.temp = entry.temp.or(cached.temp);
                    entry.hnow = entry.hnow.or(cached.hnow);
                }
            }
            self.info = Some(info);
        }
        keep_new(&mut self.state, state);
    }
}

/// Per-extruder thermal and routing state for IDEX platforms.
///
/// The `temp` field uses the same composite packing as `chamber_temper`:
/// values > 500 encode `(target << 16) | actual`, values <= 500 are direct actual temps.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtruderInfo {
    /// Extruder carriage index (0 = right/main, 1 = left/deputy).
    pub id: u8,

    /// Composite-packed temperature; decode with [`temperatures()`](Self::temperatures).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub temp: Option<u32>,

    /// Current AMS slot routing (confirmed against BambuStudio's `ExtderSystemParser::ParseV2_0`, `DevExtruderSystem.cpp`): low 8 bits (0–7) = slot_id, next 8 bits (8–15) = ams_id. A slot byte of `0xff` (including `0xFFFF`) means unmapped — see [`current_ams_slot()`](Self::current_ams_slot).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub snow: Option<u32>,

    /// Previous AMS slot routing. Same 8/8 (slot_id/ams_id) bit split as `snow`.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub spre: Option<u32>,

    /// Target AMS slot routing. Same 8/8 (slot_id/ams_id) bit split as `snow`.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub star: Option<u32>,

    /// Current head routing index.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub hnow: Option<u8>,

    /// Previous head routing index.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub hpre: Option<u8>,

    /// Target head routing index.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub htar: Option<u8>,

    /// Status bitmask.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub stat: Option<u32>,

    /// Info bitmask.
    ///
    /// Three bits are known, decoded by BambuStudio's `DevExtruderSystem.cpp` via
    /// `DevUtil::get_flag_bits(info, N)` (which reads a single bit at position `N`, its `count`
    /// defaulting to 1):
    ///
    /// | Bit | Mask | Meaning |
    /// |---|---|---|
    /// | 1 | `0b0010` | The extruder holds filament |
    /// | 2 | `0b0100` | The buffer holds filament |
    /// | 3 | `0b1000` | A nozzle is fitted |
    ///
    /// Read out of BambuStudio's parser rather than from a wire capture; bit 1 is independently
    /// corroborated by bambuddy's `ExtruderSlot`, which computes `has_filament` as
    /// `bool(flags & 0b10)`. Bits 0 and 4+ have no recorded meaning.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub info: Option<u32>,

    /// Filament backup groups, one bitmask per group — not slot indices.
    ///
    /// Each set bit is a member tray in the `tray_exist_bits` layout (bits 0-15 standard AMS
    /// `ams_id*4 + slot`, 16-23 AMS-HT 128-135, 24-27 an A2L's AMS Lite); a slot's backups are
    /// the other members of its group. See `reference/05_materials_ams.md`.
    #[serde(default, deserialize_with = "super::refill::deserialize_lenient_vec")]
    pub filam_bak: Vec<u32>,

    /// Z-axis offset compensation (X2D).
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_f64"
    )]
    pub z_bias: Option<f64>,
}

/// Shift of the extrusion direction in `extruder.info[].info`.
const EXTRUDER_INFO_DIRECTION_SHIFT: u32 = 11;
/// Mask of the extrusion direction, two bits.
const EXTRUDER_INFO_DIRECTION_MASK: u32 = 0x3;

/// An extruder's feed direction, from `device.extruder.info[].info` bits 11-12.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExtrusionDirection {
    /// Not feeding (`0`).
    Idle,
    /// Feeding forward (`1`).
    Extruding,
    /// Feeding backward (`2`).
    Retracting,
    /// Any other value (`3`).
    Unknown,
}

/// Decodes an AMS-routing field (`snow`/`spre`/`star`) into `(ams_id, slot_id)`.
/// Confirmed against BambuStudio's `ExtderSystemParser::ParseV2_0`
/// (`DevExtruderSystem.cpp`): low 8 bits = slot_id, next 8 bits = ams_id.
///
/// Any value whose slot byte (low 8 bits) is `0xFF` decodes to `None`, on every extruder
/// count — deliberately, not an oversight. This covers `0xFFFF` and values such as
/// `0x01FF`. BambuStudio's `ExtderSystemParser::ParseV2_0` (`DevExtruderSystem.cpp`) now
/// treats any value whose slot byte is `0xff` as empty, but only on single-extruder
/// printers; an older revision special-cased only `0xffff`, and only when
/// `m_total_extder_count == 1`. bambino applies the rule everywhere because slot 255 is
/// not a real slot on any machine. bambuddy diverges from the literal gating the same way,
/// with a stated rationale
/// (`bambu_mqtt.py`): "0xFFFF decodes to AMS 255 slot 255 and slot 255 is not a
/// real slot on any machine, so treating it as empty everywhere is strictly safer than
/// reading it as the external spool." Re-litigated without new evidence in the
/// 2026-09-08 telemetry review sweep, same conclusion — don't reopen without a wire
/// capture showing a genuine `ams_id=255, slot_id=255` combo in the wild.
///
/// The decoded `ams_id` goes through
/// [`normalize_ams_unit_id`](crate::ams::normalize_ams_unit_id) before it is returned, so
/// an AMS Lite **attached to an A2L** — which reports physical id 16 rather than the 0 the
/// same unit uses as an A1's only AMS, since on an A2L it coexists with up to four
/// shared-pool units already holding ids 0-3 — arrives as the 6 the rest of the crate
/// addresses it by. Without it `resolve_global_tray_id(16, slot)` — which accepts only
/// 0-3, 6, 128-135 and 254/255 — fell through to `None`, and `printing_tray_global_id()`
/// reported "no active tray" on an A2L printing from that unit.
///
/// That the `snow`/`spre`/`star` byte shares an id space with the AMS unit's own `id`
/// field is confirmed by both upstreams: BambuStudio compares the two directly and
/// unnormalized (`DevAms::GetCurrentExtruderId`, `DevFilaSystem.cpp`, testing
/// `extruder.GetSlotNow().ams_id == m_ams_id`, where `m_ams_id` is the raw reported `id`
/// from `DevFilaSystem.cpp`), and bambuddy records that id as 16 for this combination
/// (`_normalize_a2l_am_units`, `services/bambu_mqtt.py`).
///
/// Neither upstream normalizes this decode path. BambuStudio does not need to: it gives
/// this combination its own unit type — `AMS_LITE_MIXED = 5`, commented "AMS-Lite for N9",
/// N9 being the A2L's dev token, read straight from the unit's own `info` type nibble —
/// and computes `24 + slot_id` for it, ignoring `ams_id` entirely
/// (`DevFilaSystem.cpp`). That is the same global tray id this crate reaches through
/// `6 * 4 + slot`, so the two agree on the answer while disagreeing on the route.
///
/// Normalizing here rather than widening `resolve_global_tray_id` keeps the promise
/// [`normalize_ams_unit_id`](crate::ams::normalize_ams_unit_id) already makes — that the
/// inbound telemetry boundary owns this remap — instead of adding a fourth site that
/// re-derives the id ranges by hand.
fn decode_ams_slot_field(raw: Option<u32>) -> Option<(u8, u8)> {
    let raw = raw?;
    if raw & 0xFF == 0xFF {
        return None;
    }
    let slot_id = (raw & 0xFF) as u8;
    let ams_id = crate::ams::ids::normalize_ams_unit_id(((raw >> 8) & 0xFF) as u8);
    Some((ams_id, slot_id))
}

impl ExtruderInfo {
    /// Which way the extruder is feeding, from `info` bits 11-12; `None` when `info` is absent.
    ///
    /// BambuStudio's `decode_extrusion_direction` (`DeviceCore/DevExtruderSystem.cpp`).
    #[must_use]
    pub fn extrusion_direction(&self) -> Option<ExtrusionDirection> {
        let field = (self.info? >> EXTRUDER_INFO_DIRECTION_SHIFT) & EXTRUDER_INFO_DIRECTION_MASK;
        Some(match field {
            0 => ExtrusionDirection::Idle,
            1 => ExtrusionDirection::Extruding,
            2 => ExtrusionDirection::Retracting,
            _ => ExtrusionDirection::Unknown,
        })
    }

    /// Unpacks the composite `temp`; `None` when it is absent.
    #[must_use]
    pub fn temperatures(&self) -> Option<HeaterTemps> {
        Some(unpack_temperature(f64::from(self.temp?)))
    }

    /// Currently routed `(ams_id, slot_id)`, decoded from `snow` — the preferred source for
    /// resolving which physical tray is feeding this extruder right now, confirmed
    /// against BambuStudio's `ExtderSystemParser::ParseV2_0` (`DevExtruderSystem.cpp`), which
    /// decodes `snow` directly with no extruder-map inversion needed.
    pub fn current_ams_slot(&self) -> Option<(u8, u8)> {
        decode_ams_slot_field(self.snow)
    }

    /// Previously routed `(ams_id, slot_id)`, decoded from `spre`. See
    /// [`ExtruderInfo::current_ams_slot`]'s doc comment for the shared bit layout.
    pub fn previous_ams_slot(&self) -> Option<(u8, u8)> {
        decode_ams_slot_field(self.spre)
    }

    /// Target `(ams_id, slot_id)` for an in-progress filament change, decoded from `star`. See
    /// [`ExtruderInfo::current_ams_slot`]'s doc comment for the shared bit layout.
    pub fn target_ams_slot(&self) -> Option<(u8, u8)> {
        decode_ams_slot_field(self.star)
    }
}

/// Climate parts collection nested within `device` parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirductCollection {
    /// Array of active climate routing nodes (heaters, dampers, supplementary fans) [REF-CLIM-FANS].
    ///
    /// `Option<Vec<_>>` for the same absent-vs-present-empty reason as `NozzleCollection.info`
    /// — see its doc comment.
    #[serde(default)]
    pub parts: Option<Vec<AirductPart>>,

    /// Currently active airduct mode (0 cooling, 1 heating, 2 exhaust, 3 full cooling; see `AirductMode`).
    #[serde(
        default,
        rename = "modeCur",
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub mode_cur: Option<i32>,

    /// List of airduct modes available on this model.
    ///
    /// `Option<Vec<_>>` for the same absent-vs-present-empty reason as `NozzleCollection.info`
    /// — see its doc comment.
    #[serde(rename = "modeList", default)]
    pub mode_list: Option<Vec<AirductModeListEntry>>,
}

impl AirductCollection {
    /// The speed of the fan reported as part `id`, as a percentage (0-100).
    ///
    /// Two wire shapes, both real, and the fix for each broke the other once (#31, then #184),
    /// so order matters:
    ///
    /// 1. A negative state is a firmware sentinel for "off/unknown" and reads `None`. It must be
    ///    rejected *before* the mask, since `-1 & 0xFF == 255`, which would clamp to a bogus 100%.
    /// 2. A non-negative state may be bit-packed, with the percentage in the low byte and flags
    ///    above it. BambuStudio's `DevFan::ParseV3_0` applies `get_flag_bits(state, 0, 8)`
    ///    unconditionally to every airduct part, and bambuddy independently does the same
    ///    `int(part["state"]) & 0xFF`. Without the mask a packed `306` clamps to 100 instead of
    ///    decoding to its real 50.
    #[must_use]
    pub fn part_percent(&self, id: u32) -> Option<u8> {
        let state = self.parts.as_deref()?.iter().find(|p| p.id == id)?.state?;
        if state < 0 {
            return None;
        }
        Some((state & 0xFF).clamp(0, 100) as u8)
    }

    /// Who controls the fan reported as part `id` in the current `modeCur`.
    ///
    /// Follows BambuStudio's `FanControlNew::update_mode` (`Widgets/FanControl.cpp`): a fan in
    /// the current mode's `off` list is [`Off`](AirductFanControl::Off), one absent from its
    /// `ctrl` list is [`Auto`](AirductFanControl::Auto), any other is
    /// [`Controllable`](AirductFanControl::Controllable), and a negative `modeCur` leaves every
    /// fan controllable. An absent list counts as empty, as in Studio. Ids are compared by fan
    /// port (`id >> 4`), the shift `DevFan::ParseV3_0` applies to both `parts[].id` and the lists.
    ///
    /// `None` when `modeCur` is unknown or no `modeList` entry matches it: this crate does not
    /// guess there, where Studio would default the fan to Auto.
    ///
    /// `PrinterClient::set_fan_speed` does not check this; an `M106` to an `Off` or `Auto` fan
    /// is ignored by the firmware.
    #[must_use]
    pub fn fan_control(&self, id: u32) -> Option<AirductFanControl> {
        let mode_cur = self.mode_cur?;
        if mode_cur < 0 {
            return Some(AirductFanControl::Controllable);
        }
        let mode = self
            .mode_list
            .as_deref()?
            .iter()
            .find(|m| m.mode_id == mode_cur)?;
        let port = id >> AIRDUCT_PART_PORT_SHIFT;
        let lists = |list: &Option<Vec<u32>>| {
            list.as_deref()
                .unwrap_or_default()
                .iter()
                .any(|&p| p >> AIRDUCT_PART_PORT_SHIFT == port)
        };
        Some(if lists(&mode.off) {
            AirductFanControl::Off
        } else if !lists(&mode.ctrl) {
            AirductFanControl::Auto
        } else {
            AirductFanControl::Controllable
        })
    }
}

/// Right shift from an airduct part id to its fan port (BambuStudio `DevFan::ParseV3_0`).
pub(crate) const AIRDUCT_PART_PORT_SHIFT: u32 = 4;

impl Mergeable for AirductCollection {
    /// Merges a freshly-parsed `AirductCollection` into `self` field-by-field.
    ///
    /// Confirmed via `pybambu` and `bambuddy` (see `DeviceTelemetry::merge_from`) —
    /// `device.airduct.parts`/`modeCur`/`modeList` can each independently be absent from a
    /// push, and must not be treated as "cleared." `parts`/`mode_list` are now
    /// `Option<Vec<_>>` (see their doc comments) so a present-but-empty push actually clears.
    ///
    /// `parts` is merged per-id (upsert into the existing `Vec` by id) rather than replaced
    /// wholesale — unlike BambuStudio, this crate doesn't perform a full JSON-diff
    /// reconstruction upstream of this call, so a present-but-*partial* frame (a subset of
    /// part ids, not the same as present-but-empty) must not wipe previously-known parts the
    /// incoming frame simply didn't repeat. A present-but-empty `parts` array is still treated
    /// as an explicit clear, matching BambuStudio's `json_diff::restore_objects` (which fully
    /// reconstructs `device.airduct` before `DevFan.cpp`'s own parser unconditionally clears
    /// and rebuilds `parts`/`modeList` from that already-correct snapshot) for that one case.
    fn merge_from(&mut self, incoming: &Self) {
        let Self {
            parts,
            mode_cur,
            mode_list,
        } = incoming;
        if let Some(parts) = parts {
            if parts.is_empty() {
                self.parts = Some(Vec::new());
            } else {
                let existing = self.parts.get_or_insert_with(Vec::new);
                for incoming_part in parts {
                    match existing.iter_mut().find(|p| p.id == incoming_part.id) {
                        Some(existing_part) => {
                            let state = incoming_part.state.or(existing_part.state);
                            *existing_part = incoming_part.clone();
                            existing_part.state = state;
                        }
                        None => existing.push(incoming_part.clone()),
                    }
                }
            }
        }
        keep_new(&mut self.mode_cur, mode_cur);
        keep_new(&mut self.mode_list, mode_list);
    }
}

/// Entry in the airduct mode availability list reported by the printer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AirductModeListEntry {
    /// Mode identifier (0 cooling, 1 heating, 2 exhaust, 3 full cooling; see `AirductMode`).
    #[serde(rename = "modeId")]
    pub mode_id: i32,

    /// Raw part ids (as in [`AirductPart::id`]) whose fan the user controls in this mode.
    ///
    /// A fan in neither this list nor [`off`](Self::off) runs under firmware control. Read
    /// through [`AirductCollection::fan_control`].
    #[serde(
        default,
        deserialize_with = "super::refill::deserialize_lenient_nullable_vec"
    )]
    pub ctrl: Option<Vec<u32>>,

    /// Raw part ids whose fan this mode holds off. Read through [`AirductCollection::fan_control`].
    #[serde(
        default,
        deserialize_with = "super::refill::deserialize_lenient_nullable_vec"
    )]
    pub off: Option<Vec<u32>>,
}

/// Who controls an airduct fan in the current mode, from [`AirductCollection::fan_control`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AirductFanControl {
    /// The mode holds the fan off; an `M106` to it is ignored.
    Off,
    /// The firmware drives the fan in this mode; an `M106` to it is ignored.
    Auto,
    /// The user sets the fan's speed.
    Controllable,
}

/// Represents an individual auxiliary routing component.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirductPart {
    /// Part index matching hardware configurations (e.g., `160` for the second
    /// auxiliary fan on X2D/P2S, port 10).
    pub id: u32,

    /// The active operating speed percentage (`0` to `100`) or damper direction flag.
    #[serde(
        default,
        deserialize_with = "super::loose::deserialize_permissive_opt_int"
    )]
    pub state: Option<i32>,
}
