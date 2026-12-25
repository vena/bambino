//! AMS refill groups: the slots that back each other up, as `print.RefillInfo` reports them.
//!
//! A refill group is a chain of AMS slots holding the same filament; when the head runs out the
//! printer carries on from the next. Newer firmware reports the chains in `print.RefillInfo` and
//! takes edits through the `refill` command ([`RefillRequest`](crate::mqtt::commands::RefillRequest)).
//!
//! **Single-source: BambuStudio's `DevFilaAutoRefillMgr::ParseRefillInfo`
//! (`DeviceCore/DevFilaAutoRefillMgr.cpp`) is the only reader.** bambuddy and ha-bambulab do not
//! read the key. The only capture is ha-bambulab's `MOCK-H3C.json` and `MOCK-P3C.json`, which
//! carry `"RefillInfo": []` next to a `fun2` with bits 25 and 26 set, so the key's name, its
//! place in `print` and its being an array are observed. The shape of a group is what BambuStudio's
//! parser accepts, not an observed push.

#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::loose::{
    deserialize_permissive_opt_f64, deserialize_permissive_opt_int,
    deserialize_permissive_opt_string,
};
use super::merge::Mergeable;
use crate::ams::ids::normalize_ams_unit_id;

/// `RefillInfo.nozzle.dia` is in hundredths of a millimetre (BambuStudio divides it by `100`).
const NOZZLE_DIA_UNITS_PER_MM: f64 = 100.0;

/// One AMS slot as the refill protocol addresses it: `pos = (ams_id << 8) | slot_id`.
///
/// Both the `refill` command and `RefillInfo.spool[].pos` use this packing (BambuStudio
/// `encode_slot_pos`, `DevFilaAutoRefillMgrCtrl.cpp`, and `parse_refill_slot`,
/// `DevFilaAutoRefillMgr.cpp`). An external spool holder is `(ams_id, 0)`: BambuStudio's
/// `sGetRefillIndexMap` builds `{virtual_tray_id, 0}` for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RefillSlot {
    /// The AMS unit id, or an external spool holder id.
    pub ams_id: u8,
    /// The slot within the unit; `0` for an external spool holder.
    pub slot_id: u8,
}

impl RefillSlot {
    /// Builds a slot from its unit id and slot index.
    #[must_use]
    pub const fn new(ams_id: u8, slot_id: u8) -> Self {
        Self { ams_id, slot_id }
    }

    /// The packed `pos` the wire carries, `(ams_id << 8) | slot_id`.
    ///
    /// Packs the ids as given. The A2L-attached AMS Lite's physical `16` is the caller's to
    /// supply; [`PrinterClient`](crate::client::PrinterClient) methods translate it.
    #[must_use]
    pub const fn pos(self) -> u16 {
        ((self.ams_id as u16) << 8) | self.slot_id as u16
    }

    /// The same slot with the A2L-attached AMS Lite's physical `16` as the crate's `6`, the
    /// spelling decoded slots are held in.
    pub(crate) fn normalized(self) -> Self {
        Self::new(normalize_ams_unit_id(self.ams_id), self.slot_id)
    }

    /// Unpacks a wire `pos`, keeping only its low two bytes as BambuStudio does.
    #[must_use]
    pub const fn from_pos(pos: u32) -> Self {
        Self {
            ams_id: ((pos >> 8) & 0xff) as u8,
            slot_id: (pos & 0xff) as u8,
        }
    }
}

/// Whether a refill link was made by the printer or by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefillOrigin {
    /// The printer linked the slot itself (`ext` `0`).
    Auto,
    /// A user added the slot (`ext` `1`).
    Manual,
}

/// One member of a refill group, as `RefillInfo[].spool[]` carries it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefillSpool {
    /// The packed slot, `(ams_id << 8) | slot_id`; decode it with [`slot`](Self::slot).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub pos: Option<u32>,
    /// `0` for a link the printer made, `1` for one a user added; decode it with [`origin`](Self::origin).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub ext: Option<i32>,
}

impl RefillSpool {
    /// The slot, with the A2L-attached AMS Lite's physical `16` normalized to the crate's `6`.
    ///
    /// `None` when the entry has no `pos`, which BambuStudio skips.
    #[must_use]
    pub fn slot(&self) -> Option<RefillSlot> {
        Some(RefillSlot::from_pos(self.pos?).normalized())
    }

    /// Who made the link, `None` for an absent `ext` or one that is neither `0` nor `1`.
    #[must_use]
    pub fn origin(&self) -> Option<RefillOrigin> {
        match self.ext? {
            0 => Some(RefillOrigin::Auto),
            1 => Some(RefillOrigin::Manual),
            _ => None,
        }
    }
}

/// The colour a group's filament is reported in (`RefillInfo[].color`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefillColor {
    /// Colour strings, as the printer sends them (BambuStudio keeps every string entry).
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    pub col: Vec<String>,
    /// The colour type, as the printer sends it; BambuStudio ignores one outside its own `DevFilaColorType` range.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_int")]
    pub ctype: Option<i32>,
}

/// The nozzle a group is tied to (`RefillInfo[].nozzle`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RefillNozzle {
    /// The nozzle diameter in hundredths of a millimetre; read it with [`diameter_mm`](Self::diameter_mm).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_f64")]
    pub dia: Option<f64>,
    /// The flow type letter: `S`, `H`, `U`, `T` or `E` (BambuStudio's `parse_refill_nozzle_flow_type`); anything else it reads as absent.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub vol: Option<String>,
}

impl RefillNozzle {
    /// The nozzle diameter in millimetres.
    #[must_use]
    pub fn diameter_mm(&self) -> Option<f64> {
        self.dia.map(|dia| dia / NOZZLE_DIA_UNITS_PER_MM)
    }
}

/// One refill group, an element of `print.RefillInfo`.
///
/// Every field degrades to absent when it has the wrong type, as BambuStudio's parser does.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RefillGroup {
    /// The filament id the chain is for (`chain_fila`, e.g. `"GFA00"`).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub chain_fila: Option<String>,
    /// The printer's identity for the chain, the `group_tag` a reset names (e.g. `"GFA00_2_1_C12E1FFF_H_0.4"` in BambuStudio's header comment).
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub tag: Option<String>,
    /// The filament colour.
    #[serde(default, deserialize_with = "deserialize_lenient_opt")]
    pub color: Option<RefillColor>,
    /// The nozzle the chain is tied to, reported on printers with a nozzle rack.
    #[serde(default, deserialize_with = "deserialize_lenient_opt")]
    pub nozzle: Option<RefillNozzle>,
    /// The slots in the chain, in the order the printer lists them.
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    pub spool: Vec<RefillSpool>,
}

impl RefillGroup {
    /// The chain's slots in the printer's order, skipping any entry without a `pos`.
    pub fn slots(&self) -> impl Iterator<Item = RefillSlot> + '_ {
        self.spool.iter().filter_map(RefillSpool::slot)
    }

    /// The slot the printer feeds from first: the first one listed.
    ///
    /// **Inferred.** `RefillInfo` marks no head; BambuStudio creates a group with its first slot
    /// as `to_pos` and lists the rest after it (`CtrlCreateGroup`), and its group builder
    /// iterates `spool` in order, but no parser or capture states that the first entry is the head.
    #[must_use]
    pub fn head(&self) -> Option<RefillSlot> {
        self.slots().next()
    }

    /// Every slot after the [`head`](Self::head), in the printer's order.
    pub fn members(&self) -> impl Iterator<Item = RefillSlot> + '_ {
        self.slots().skip(1)
    }

    /// Whether `slot` is in the chain.
    ///
    /// An A2L-attached AMS Lite is found by either id, `6` or its physical `16`.
    #[must_use]
    pub fn contains(&self, slot: RefillSlot) -> bool {
        let slot = slot.normalized();
        self.slots().any(|s| s == slot)
    }
}

/// The printer's refill groups, `print.RefillInfo`.
///
/// A push carrying the key **replaces** the whole list, as BambuStudio's `ParseRefillInfo` does
/// (an empty or non-array value clears it); a push without the key leaves it alone. The wire
/// value is a bare array, so this serializes as one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RefillInfo {
    /// The groups, in the printer's order. An element that is not an object is dropped.
    pub groups: Vec<RefillGroup>,
}

impl RefillInfo {
    /// The group `slot` belongs to, if any.
    #[must_use]
    pub fn group_of(&self, slot: RefillSlot) -> Option<&RefillGroup> {
        self.groups.iter().find(|group| group.contains(slot))
    }

    /// The group whose `tag` is `tag`, the value a reset takes as its `group_tag`.
    #[must_use]
    pub fn group_by_tag(&self, tag: &str) -> Option<&RefillGroup> {
        self.groups
            .iter()
            .find(|group| group.tag.as_deref() == Some(tag))
    }
}

impl Serialize for RefillInfo {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.groups.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RefillInfo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self {
            groups: deserialize_lenient_vec(deserializer)?,
        })
    }
}

impl Mergeable for RefillInfo {
    /// Replaces the list: a push that carries `RefillInfo` carries all of it.
    fn merge_from(&mut self, incoming: &Self) {
        self.clone_from(incoming);
    }
}

/// An element that is `T` or, failing that, anything.
#[derive(Deserialize)]
#[serde(untagged)]
enum Lenient<T> {
    Item(T),
    Skip(IgnoredAny),
}

/// A sequence of `T`, or anything else.
#[derive(Deserialize)]
#[serde(untagged)]
enum LenientSeq<T> {
    Items(Vec<Lenient<T>>),
    Skip(IgnoredAny),
}

/// Reads a JSON array, dropping the elements that aren't a `T`; anything but an array reads as empty.
///
/// BambuStudio's parsers `continue` past an element of the wrong type and treat a non-array as
/// empty; failing the frame for either would cost the whole push.
pub(crate) fn deserialize_lenient_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(match LenientSeq::<T>::deserialize(deserializer)? {
        LenientSeq::Items(items) => items
            .into_iter()
            .filter_map(|item| match item {
                Lenient::Item(item) => Some(item),
                Lenient::Skip(_) => None,
            })
            .collect(),
        LenientSeq::Skip(_) => Vec::new(),
    })
}

/// Reads a JSON array into an `Option<Vec<T>>`, dropping the elements that aren't a `T`.
///
/// An explicit `null` or a non-array reads `None`, as an absent key does; only an array reads `Some`.
pub(crate) fn deserialize_lenient_nullable_vec<'de, D, T>(
    deserializer: D,
) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(match Option::<LenientSeq<T>>::deserialize(deserializer)? {
        Some(LenientSeq::Items(items)) => Some(
            items
                .into_iter()
                .filter_map(|item| match item {
                    Lenient::Item(item) => Some(item),
                    Lenient::Skip(_) => None,
                })
                .collect(),
        ),
        Some(LenientSeq::Skip(_)) | None => None,
    })
}

/// Reads a JSON string, or `None` for any other shape, a bare number included.
///
/// For a string that is parsed as hex or is an encoded id (a bitmask, a colour, a tag UID): the
/// decimal text of a number would read as different bits, which is worse than no value.
pub(crate) fn deserialize_string_only<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_lenient_opt(deserializer)
}

/// Reads a `T`, or its default for any other shape.
///
/// For a list whose positions carry meaning, where dropping one bad element would shift the rest.
pub(crate) fn deserialize_lenient_or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(deserialize_lenient_opt::<D, T>(deserializer)?.unwrap_or_default())
}

/// Reads a `T`, or `None` for any other shape.
pub(crate) fn deserialize_lenient_opt<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(match Lenient::<T>::deserialize(deserializer)? {
        Lenient::Item(item) => Some(item),
        Lenient::Skip(_) => None,
    })
}
