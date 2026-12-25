//! # Automatic mapping on a direct-connected hotend rack (H3C, P3C)
//!
//! A port of BambuStudio's hotend-rack path of `DevMappingUtil::ams_filament_mapping`
//! (`DeviceCore/DevMapping.cpp`), which it takes when `DevNozzleRack::IsDirectConnectedRack()`
//! holds: `_collect_mapping_hotend_item_candidates` gathers the slots, and
//! `_run_hotend_rack_color_mapping` picks. **Single-source (BambuStudio only) and unverified on
//! hardware**: no capture of an H3C or P3C print with this mapping exists, and the printers'
//! `bind_ams` has only been seen empty.
//!
//! # Candidates
//!
//! A slot is a candidate when a rack hotend reaches it. For each dock (position `0x10 + dock`)
//! the hotend is found by its `addr_id`, which survives the hotend being picked up (it then
//! reports `id: 0`), else by its position. A hotend that doesn't exist (its bit in
//! `nozzle.exist`) contributes nothing. Each hotend then contributes:
//!
//! - **its bound slot**, the first of three that applies (`DevNozzleSystemParser::sTraverseBindAmsSlot`,
//!   `DevNozzleSystem.cpp`): the slot its `snow` names, when that tray exists and the entry is a
//!   hotend (and, if the slot's unit is listed in `bind_ams`, filament is at the inlet); else the
//!   rack AMS slot equal to its `addr_id` (skipped for a TPU285 hotend on rack A, the AMS 3H);
//!   else the external input `255 - addr_id`;
//! - **every tray of each `bind_ams` unit** that is an AMS, AMS 2 Pro or AMS-HT, flagged as a
//!   sub-AMS. A sub-AMS is not checked against `ams_exist_bits`: the unit is in the report or it
//!   isn't.
//!
//! A tray must name a material and a colour, and be loaded. A slot reachable from several hotends
//! belongs to the first one that reaches it, in position order, and that hotend alone decides its
//! feed block and nozzle match. The rack AMS is the unit that is a rack unit with as many slots
//! as the rack has docks: `32` on the H3C, `33` on the P3C.
//!
//! # Feed block
//!
//! A slot that needs a manual step is a candidate only with [`RackMapping::allow_manual_feed`],
//! and loses an equal match to one that doesn't (`QuerySlotFeedBlock`, `DevMapping.cpp`). The
//! external inputs and the AMS 3P have no feeder. Filament already at a hotend's inlet also
//! blocks every slot but the one feeding it, unless that slot belongs to a sub-AMS, which pulls
//! its own filament back.
//!
//! # Selection
//!
//! Not greedy. Each filament independently takes its lowest-distance eligible slot, so two
//! filaments can share one. Slots are walked in `(ams_id, slot)` order, not the flat order the
//! single- and dual-nozzle paths use. The distance is [`pair_distance`], and a hotend whose
//! diameter or flow differs from the filament's is not eligible (BambuStudio's `Require`). On an
//! exact tie the order of preference is: a slot that needs no manual step, then a class match
//! on the filament, then a slot outside a sub-AMS, then less filament left.
//!
//! The class and remain tie-breaks use the same class test as the other paths, where an empty
//! id matches nothing; BambuStudio compares `filament_id` with plain equality there, so an empty
//! id matches an empty one. This is the same divergence the module doc of `auto_map` notes.
//!
//! Three BambuStudio behaviours are ported literally: the hotend check gates only the first
//! step of the bound slot, the first hotend to reach a slot fixes its feed block, and the first
//! step matches an external tray by its id whatever its slot.

#[cfg(not(feature = "std"))]
use alloc::collections::BTreeMap;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
#[cfg(feature = "std")]
use std::collections::BTreeMap;

use super::{
    Candidate, RackMapping, Wanted, candidate, pair_distance, prefer_by_remain, same_class,
};
use crate::ams::ids::{
    AMS_EXTERNAL_INPUT_ID_MIN, AMS_EXTERNAL_SPOOL_MAIN_ID, is_ams_3h_id, is_ams_3p_id,
    is_ams_ht_id, is_rack_unit_id, is_standard_id, is_unit_slot, unit_slot_count,
};
use crate::ams::mapping::MaterialSource;
use crate::quirks::RACK_NOZZLE_ID_BASE;
use crate::types::telemetry::{
    AmsStatusReport, AmsTray, AmsUnit, AmsUnitModel, NozzleCollection, NozzleFlow, NozzleInfo,
    NozzleTool, VirtualTray,
};

/// A filament's and a hotend's diameters match when they differ by less than this, in mm.
const DIAMETER_TOLERANCE: f32 = 1e-3;
/// The bits of `nozzle.exist` are indexed by the entry's raw `id`, so only this many exist.
const EXIST_BITS: u8 = 32;
/// Shift that packs a unit id above a slot in a candidate's key, BambuStudio's `DevAmsSlotId` order.
const KEY_UNIT_SHIFT: u32 = 8;
/// An entry's `id` carries its dock position in the low nibble, as `NozzleInfo::is_rack_stored` reads it.
const NOZZLE_ID_POSITION_MASK: u8 = 0xF;

/// A slot a rack hotend reaches, with what the selection needs beyond a plain candidate.
struct RackCandidate {
    /// The tray's fields; `order` holds the candidate's `(ams_id, slot)` key.
    base: Candidate,
    /// Whether the printer feeds this slot's filament to the hotend without a manual step.
    auto_feed: bool,
    /// Whether the slot is on an attached sub-AMS.
    sub_ams: bool,
    /// The diameter of the hotend that reached it first, in mm.
    nozzle_diameter: f32,
    /// The flow of that hotend, `None` when it has none.
    nozzle_flow: Option<NozzleFlow>,
}

impl RackCandidate {
    /// Whether the hotend that reached this slot suits the nozzle `wanted` was sliced for.
    ///
    /// BambuStudio's `Require` check: only when the filament names a diameter. An unknown
    /// `volume_type` is a flow of its own, so it equals a hotend with no flow.
    fn nozzle_matches(&self, wanted: &Wanted<'_>) -> bool {
        let Some(diameter) = wanted.nozzle_diameter.filter(|d| *d > 0.0) else {
            return true;
        };
        if (diameter - self.nozzle_diameter).abs() >= DIAMETER_TOLERANCE {
            return false;
        }
        match wanted.nozzle_volume {
            None | Some("") | Some(NozzleFlow::HYBRID_VOLUME_TYPE) => true,
            Some(volume) => NozzleFlow::from_volume_type(volume) == self.nozzle_flow,
        }
    }
}

/// The hotends of a push, keyed as BambuStudio's `DevNozzleSystem` keeps them.
struct HotendTable<'a> {
    /// Hotends in the carriage, keyed by `id & 0xF`; the last entry for a key wins.
    ext: BTreeMap<u8, &'a NozzleInfo>,
    /// Hotends on the rack, keyed the same way.
    rack: BTreeMap<u8, &'a NozzleInfo>,
    /// `nozzle.exist`, the bitmask of hotends that exist.
    exist: Option<u32>,
}

impl<'a> HotendTable<'a> {
    fn new(collection: &'a NozzleCollection) -> Self {
        let mut ext = BTreeMap::new();
        let mut rack = BTreeMap::new();
        for info in collection.info.as_deref().unwrap_or_default() {
            let table = if info.is_rack_stored() {
                &mut rack
            } else {
                &mut ext
            };
            table.insert(info.id & NOZZLE_ID_POSITION_MASK, info);
        }
        Self {
            ext,
            rack,
            exist: collection.exist_bits(),
        }
    }

    /// `GetNozzleOptByAddrId`: the first entry with this `addr_id`, carriage entries first.
    fn by_addr(&self, addr: u8) -> Option<&'a NozzleInfo> {
        self.ext
            .values()
            .chain(self.rack.values())
            .find(|info| info.addr_id == Some(u32::from(addr)))
            .copied()
    }

    /// `GetNozzleOptByPosId` for a rack position.
    fn by_position(&self, position: u8) -> Option<&'a NozzleInfo> {
        self.rack
            .get(&position.checked_sub(RACK_NOZZLE_ID_BASE)?)
            .copied()
    }

    /// `DevNozzle::IsExist`: the entry's raw `id` is a set bit of `exist`, or `exist` is absent.
    fn exists(&self, info: &NozzleInfo) -> bool {
        self.exist
            .is_none_or(|bits| info.id < EXIST_BITS && (bits >> info.id) & 1 == 1)
    }
}

/// What the telemetry has, for resolving trays and the slots hotends point at.
struct Slots<'a> {
    ams: Option<&'a AmsStatusReport>,
    external: &'a [VirtualTray],
    /// The rack AMS, `None` when the printer reports none.
    rack_unit: Option<u8>,
}

impl<'a> Slots<'a> {
    fn new(ams: Option<&'a AmsStatusReport>, external: &'a [VirtualTray], docks: u8) -> Self {
        let rack_unit = ams.and_then(|report| {
            report
                .units()
                .iter()
                .filter_map(AmsUnit::ams_id)
                .find(|&id| is_rack_unit_id(id) && unit_slot_count(id) == Some(docks))
        });
        Self {
            ams,
            external,
            rack_unit,
        }
    }

    /// The external tray whose id is `id`, `GetVirtualTray`.
    fn external_tray(&self, id: u8) -> Option<&'a VirtualTray> {
        self.external
            .iter()
            .find(|tray| tray.id.trim().parse::<u8>() == Ok(id))
    }

    /// The tray `slot` of unit `ams_id`, `GetAmsTray`.
    fn unit_tray(&self, ams_id: u8, slot: u8) -> Option<&'a AmsTray> {
        self.ams?.tray(ams_id, slot)
    }

    /// `MachineObject::get_tray`: a unit's tray, else an external tray with that id whatever the slot.
    fn tray_resolves(&self, ams_id: u8, slot: u8) -> bool {
        self.unit_tray(ams_id, slot).is_some() || self.external_tray(ams_id).is_some()
    }
}

/// The slot `hotend` is bound to, `DevNozzleSystemParser::sTraverseBindAmsSlot`.
///
/// `bound_units` is the hotend's `bind_ams` filtered to units the report holds.
fn bound_slot(
    hotend: &NozzleInfo,
    bound_units: &[u8],
    slots: &Slots<'_>,
    docks_on_rack_a: bool,
) -> Option<(u8, u8)> {
    if let Some((ams_id, slot)) = hotend.current_ams_slot()
        && hotend.tool() == Some(NozzleTool::Hotend)
        && slots.tray_resolves(ams_id, slot)
        && (!bound_units.contains(&ams_id) || hotend.has_filament_at_inlet())
    {
        return Some((ams_id, slot));
    }
    let addr = u8::try_from(hotend.addr_id?).ok()?;
    let skip_rack_ams = docks_on_rack_a && hotend.flow() == Some(NozzleFlow::Tpu285);
    if !skip_rack_ams
        && let Some(unit) = slots.rack_unit
        && slots.unit_tray(unit, addr).is_some()
    {
        return Some((unit, addr));
    }
    let external = AMS_EXTERNAL_SPOOL_MAIN_ID.checked_sub(addr)?;
    slots.external_tray(external).map(|_| (external, 0))
}

/// Whether a slot is reachable with no manual step, `QuerySlotFeedBlock` being `None`.
///
/// `ams_id` and `slot` address the slot (an external tray's slot is `0`), `external` says it is
/// an external tray, and `hotend` is the one that reached it.
fn can_auto_feed(
    hotend: &NozzleInfo,
    slots: &Slots<'_>,
    ams_id: u8,
    slot: u8,
    external: bool,
) -> bool {
    let inlet = hotend.has_filament_at_inlet();
    let occupant = hotend.current_ams_slot();
    if inlet
        && let Some((occupant_id, occupant_slot)) = occupant
        && if external {
            occupant_id == ams_id
        } else {
            (occupant_id, occupant_slot) == (ams_id, slot)
        }
    {
        return true;
    }
    // Filament already in the hotend must leave first, and neither an external spool nor a rack
    // AMS retracts its own. An occupant that doesn't resolve blocks nothing.
    if inlet
        && let Some((occupant_id, occupant_slot)) = occupant
        && slots.tray_resolves(occupant_id, occupant_slot)
        && (slots.unit_tray(occupant_id, occupant_slot).is_none() || is_rack_unit_id(occupant_id))
    {
        return false;
    }
    !external && !is_ams_3p_id(ams_id)
}

/// The material source a rack candidate on unit `ams_id` slot `slot` is sent as, `None` for one with no encoding.
fn source_of(ams_id: u8, slot: u8, external: bool) -> Option<MaterialSource> {
    if external {
        (ams_id >= AMS_EXTERNAL_INPUT_ID_MIN).then_some(MaterialSource::ExternalInput { ams_id })
    } else if is_ams_3h_id(ams_id) {
        Some(MaterialSource::Ams3H { slot_id: slot })
    } else if is_ams_3p_id(ams_id) {
        Some(MaterialSource::Ams3P { slot_id: slot })
    } else if is_standard_id(ams_id) {
        Some(MaterialSource::StandardAms {
            ams_id,
            slot_id: slot,
        })
    } else if is_ams_ht_id(ams_id) {
        Some(MaterialSource::AmsHt { ams_id })
    } else {
        None
    }
}

/// A candidate's key, BambuStudio's `std::map<DevAmsSlotId, _>` order.
fn key_of(ams_id: u8, slot: u8) -> u16 {
    (u16::from(ams_id) << KEY_UNIT_SHIFT) | u16::from(slot)
}

/// Collects the slots the rack's hotends reach, `_collect_mapping_hotend_item_candidates`.
fn rack_candidates(rack: &RackMapping<'_>, slots: &Slots<'_>) -> BTreeMap<u16, RackCandidate> {
    let mut out = BTreeMap::new();
    let Some(collection) = rack.nozzles else {
        return out;
    };
    let table = HotendTable::new(collection);
    let rack_a = slots.rack_unit.is_some_and(is_ams_3h_id);
    for dock in 0..rack.docks {
        let Some(hotend) = table
            .by_addr(dock)
            .or_else(|| table.by_position(RACK_NOZZLE_ID_BASE.saturating_add(dock)))
        else {
            continue;
        };
        if !table.exists(hotend) {
            continue;
        }
        let bound_units: Vec<u8> = hotend
            .bind_ams
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|&id| u8::try_from(id).ok())
            .filter(|&id| slots.ams.is_some_and(|report| report.unit(id).is_some()))
            .collect();
        let mut try_add = |ams_id: u8, slot: u8, external: bool| {
            let (tray, slot, is_loaded) = if external {
                let Some(tray) = slots.external_tray(ams_id) else {
                    return;
                };
                (tray, 0, true)
            } else {
                let Some(tray) = slots.unit_tray(ams_id, slot) else {
                    return;
                };
                (
                    tray,
                    slot,
                    is_unit_slot(ams_id, slot) && tray.is_loaded(ams_id),
                )
            };
            let ready = tray.tray_color.as_deref().is_some_and(|c| !c.is_empty());
            let Some(material) = tray.material().filter(|_| is_loaded && ready) else {
                return;
            };
            let key = key_of(ams_id, slot);
            if out.contains_key(&key) {
                return;
            }
            let Some(source) = source_of(ams_id, slot, external) else {
                log::debug!(
                    "derive_ams_mapping: rack slot ({ams_id}, {slot}) has no ams_mapping2 encoding, skipped"
                );
                return;
            };
            let sub_ams = !external
                && slots.ams.and_then(|r| r.unit(ams_id)).is_some_and(|unit| {
                    matches!(
                        unit.unit_model(),
                        Some(AmsUnitModel::Ams | AmsUnitModel::Ams2Pro | AmsUnitModel::AmsHt)
                    )
                });
            out.insert(
                key,
                RackCandidate {
                    base: candidate(key, source, tray, material),
                    auto_feed: can_auto_feed(hotend, slots, ams_id, slot, external),
                    sub_ams,
                    nozzle_diameter: hotend.effective_diameter(),
                    nozzle_flow: hotend.flow(),
                },
            );
        };
        if let Some((ams_id, slot)) = bound_slot(hotend, &bound_units, slots, rack_a) {
            let external = slots.external_tray(ams_id).is_some();
            try_add(ams_id, slot, external);
        }
        for &unit_id in &bound_units {
            let Some(unit) = slots.ams.and_then(|r| r.unit(unit_id)) else {
                continue;
            };
            if !matches!(
                unit.unit_model(),
                Some(AmsUnitModel::Ams | AmsUnitModel::Ams2Pro | AmsUnitModel::AmsHt)
            ) {
                continue;
            }
            let mut unit_slots: Vec<u8> = unit
                .tray
                .as_deref()
                .unwrap_or_default()
                .iter()
                .filter_map(AmsTray::slot)
                .collect();
            unit_slots.sort_unstable();
            for slot in unit_slots {
                try_add(unit_id, slot, false);
            }
        }
    }
    out
}

/// Maps each of `wanted` independently to the best slot a rack hotend reaches, `_run_hotend_rack_color_mapping`.
///
/// Returns each filament's source and distance, `None` when nothing eligible matched.
pub(super) fn match_rack(
    wanted: &[&Wanted<'_>],
    rack: &RackMapping<'_>,
    ams: Option<&AmsStatusReport>,
    external_spools: &[VirtualTray],
) -> Vec<Option<(MaterialSource, f32)>> {
    let slots = Slots::new(ams, external_spools, rack.docks);
    let candidates = rack_candidates(rack, &slots);
    wanted
        .iter()
        .map(|w| pick(w, &candidates, rack.allow_manual_feed))
        .collect()
}

/// One filament's pick among `candidates`, walked in key order.
fn pick(
    wanted: &Wanted<'_>,
    candidates: &BTreeMap<u16, RackCandidate>,
    allow_manual_feed: bool,
) -> Option<(MaterialSource, f32)> {
    let mut best: Option<(&RackCandidate, f32)> = None;
    for c in candidates.values() {
        let Some(distance) = pair_distance(wanted, &c.base) else {
            continue;
        };
        if !c.nozzle_matches(wanted) || (!c.auto_feed && !allow_manual_feed) {
            continue;
        }
        let Some((current, min)) = best else {
            best = Some((c, distance));
            continue;
        };
        if distance < min {
            best = Some((c, distance));
        } else if distance == min {
            if current.auto_feed != c.auto_feed {
                if c.auto_feed {
                    best = Some((c, distance));
                }
                continue;
            }
            let prefer = (!same_class(wanted.filament_id, &current.base.filament_id)
                && same_class(wanted.filament_id, &c.base.filament_id))
                || (current.sub_ams && !c.sub_ams)
                || (current.sub_ams == c.sub_ams
                    && prefer_by_remain(wanted, &c.base, &current.base));
            if prefer {
                best = Some((c, distance));
            }
        }
    }
    best.map(|(c, distance)| (c.base.source, distance))
}

#[cfg(test)]
mod tests;
