*[bambino](../../../index.md) / [types](../../index.md) / [telemetry](../index.md) / [refill](index.md)*

---

# Module `refill`

AMS refill groups: the slots that back each other up, as `print.RefillInfo` reports them.

A refill group is a chain of AMS slots holding the same filament; when the head runs out the
printer carries on from the next. Newer firmware reports the chains in `print.RefillInfo` and
takes edits through the `refill` command ([`RefillRequest`](../../../mqtt/commands/index.md)).

**Single-source: BambuStudio's `DevFilaAutoRefillMgr::ParseRefillInfo`
(`DeviceCore/DevFilaAutoRefillMgr.cpp`) is the only reader.** bambuddy and ha-bambulab do not
read the key. The only capture is ha-bambulab's `MOCK-H3C.json` and `MOCK-P3C.json`, which
carry `"RefillInfo": []` next to a `fun2` with bits 25 and 26 set, so the key's name, its
place in `print` and its being an array are observed. The shape of a group is what BambuStudio's
parser accepts, not an observed push.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`RefillColor`](#refillcolor) | struct | The colour a group's filament is reported in (`RefillInfo[].color`). |
| [`RefillGroup`](#refillgroup) | struct | One refill group, an element of `print.RefillInfo`. |
| [`RefillInfo`](#refillinfo) | struct | The printer's refill groups, `print.RefillInfo`. |
| [`RefillNozzle`](#refillnozzle) | struct | The nozzle a group is tied to (`RefillInfo[].nozzle`). |
| [`RefillSlot`](#refillslot) | struct | One AMS slot as the refill protocol addresses it: `pos = (ams_id << 8) \| slot_id`. |
| [`RefillSpool`](#refillspool) | struct | One member of a refill group, as `RefillInfo[].spool[]` carries it. |
| [`RefillOrigin`](#refillorigin) | enum | Whether a refill link was made by the printer or by hand. |

## Types

### `RefillColor`

```rust
struct RefillColor {
    pub col: Vec<String>,
    pub ctype: Option<i32>,
}
```

The colour a group's filament is reported in (`RefillInfo[].color`).

#### Fields

- **`col`**: `Vec<String>`

  Colour strings, as the printer sends them (BambuStudio keeps every string entry).

- **`ctype`**: `Option<i32>`

  The colour type, as the printer sends it; BambuStudio ignores one outside its own `DevFilaColorType` range.

#### Trait Implementations

##### `impl Clone for RefillColor`

- <span id="refillcolor-clone"></span>`fn clone(&self) -> RefillColor` — [`RefillColor`](#refillcolor)

##### `impl Debug for RefillColor`

- <span id="refillcolor-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillColor`

- <span id="refillcolor-default"></span>`fn default() -> RefillColor` — [`RefillColor`](#refillcolor)

##### `impl Deserialize<'de> for RefillColor`

- <span id="refillcolor-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillColor`

##### `impl Eq for RefillColor`

##### `impl PartialEq for RefillColor`

- <span id="refillcolor-partialeq-eq"></span>`fn eq(&self, other: &RefillColor) -> bool` — [`RefillColor`](#refillcolor)

##### `impl Serialize for RefillColor`

- <span id="refillcolor-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillGroup`

```rust
struct RefillGroup {
    pub chain_fila: Option<String>,
    pub tag: Option<String>,
    pub color: Option<RefillColor>,
    pub nozzle: Option<RefillNozzle>,
    pub spool: Vec<RefillSpool>,
}
```

One refill group, an element of `print.RefillInfo`.

Every field degrades to absent when it has the wrong type, as BambuStudio's parser does.

#### Fields

- **`chain_fila`**: `Option<String>`

  The filament id the chain is for (`chain_fila`, e.g. `"GFA00"`).

- **`tag`**: `Option<String>`

  The printer's identity for the chain, the `group_tag` a reset names (e.g. `"GFA00_2_1_C12E1FFF_H_0.4"` in BambuStudio's header comment).

- **`color`**: `Option<RefillColor>`

  The filament colour.

- **`nozzle`**: `Option<RefillNozzle>`

  The nozzle the chain is tied to, reported on printers with a nozzle rack.

- **`spool`**: `Vec<RefillSpool>`

  The slots in the chain, in the order the printer lists them.

#### Implementations

- <span id="refillgroup-slots"></span>`fn slots(&self) -> impl Iterator<Item = RefillSlot> + '_` — [`RefillSlot`](#refillslot)

  The chain's slots in the printer's order, skipping any entry without a `pos`.

- <span id="refillgroup-head"></span>`fn head(&self) -> Option<RefillSlot>` — [`RefillSlot`](#refillslot)

  The slot the printer feeds from first: the first one listed.

  **Inferred.** `RefillInfo` marks no head; BambuStudio creates a group with its first slot
  as `to_pos` and lists the rest after it (`CtrlCreateGroup`), and its group builder
  iterates `spool` in order, but no parser or capture states that the first entry is the head.

- <span id="refillgroup-members"></span>`fn members(&self) -> impl Iterator<Item = RefillSlot> + '_` — [`RefillSlot`](#refillslot)

  Every slot after the [`head`](#refillgroup), in the printer's order.

- <span id="refillgroup-contains"></span>`fn contains(&self, slot: RefillSlot) -> bool` — [`RefillSlot`](#refillslot)

  Whether `slot` is in the chain.

  An A2L-attached AMS Lite is found by either id, `6` or its physical `16`.

#### Trait Implementations

##### `impl Clone for RefillGroup`

- <span id="refillgroup-clone"></span>`fn clone(&self) -> RefillGroup` — [`RefillGroup`](#refillgroup)

##### `impl Debug for RefillGroup`

- <span id="refillgroup-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillGroup`

- <span id="refillgroup-default"></span>`fn default() -> RefillGroup` — [`RefillGroup`](#refillgroup)

##### `impl Deserialize<'de> for RefillGroup`

- <span id="refillgroup-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillGroup`

##### `impl PartialEq for RefillGroup`

- <span id="refillgroup-partialeq-eq"></span>`fn eq(&self, other: &RefillGroup) -> bool` — [`RefillGroup`](#refillgroup)

##### `impl Serialize for RefillGroup`

- <span id="refillgroup-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillInfo`

```rust
struct RefillInfo {
    pub groups: Vec<RefillGroup>,
}
```

The printer's refill groups, `print.RefillInfo`.

A push carrying the key **replaces** the whole list, as BambuStudio's `ParseRefillInfo` does
(an empty or non-array value clears it); a push without the key leaves it alone. The wire
value is a bare array, so this serializes as one.

#### Fields

- **`groups`**: `Vec<RefillGroup>`

  The groups, in the printer's order. An element that is not an object is dropped.

#### Implementations

- <span id="refillinfo-group-of"></span>`fn group_of(&self, slot: RefillSlot) -> Option<&RefillGroup>` — [`RefillSlot`](#refillslot), [`RefillGroup`](#refillgroup)

  The group `slot` belongs to, if any.

- <span id="refillinfo-group-by-tag"></span>`fn group_by_tag(&self, tag: &str) -> Option<&RefillGroup>` — [`RefillGroup`](#refillgroup)

  The group whose `tag` is `tag`, the value a reset takes as its `group_tag`.

#### Trait Implementations

##### `impl Clone for RefillInfo`

- <span id="refillinfo-clone"></span>`fn clone(&self) -> RefillInfo` — [`RefillInfo`](#refillinfo)

##### `impl Debug for RefillInfo`

- <span id="refillinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillInfo`

- <span id="refillinfo-default"></span>`fn default() -> RefillInfo` — [`RefillInfo`](#refillinfo)

##### `impl Deserialize<'de> for RefillInfo`

- <span id="refillinfo-deserialize"></span>`fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, <D as >::Error>`

##### `impl DeserializeOwned for RefillInfo`

##### `impl PartialEq for RefillInfo`

- <span id="refillinfo-partialeq-eq"></span>`fn eq(&self, other: &RefillInfo) -> bool` — [`RefillInfo`](#refillinfo)

##### `impl Serialize for RefillInfo`

- <span id="refillinfo-serialize"></span>`fn serialize<S: Serializer>(&self, serializer: S) -> Result<<S as >::Ok, <S as >::Error>`

### `RefillNozzle`

```rust
struct RefillNozzle {
    pub dia: Option<f64>,
    pub vol: Option<String>,
}
```

The nozzle a group is tied to (`RefillInfo[].nozzle`).

#### Fields

- **`dia`**: `Option<f64>`

  The nozzle diameter in hundredths of a millimetre; read it with [`diameter_mm`](#refillnozzle).

- **`vol`**: `Option<String>`

  The flow type letter: `S`, `H`, `U`, `T` or `E` (BambuStudio's `parse_refill_nozzle_flow_type`); anything else it reads as absent.

#### Implementations

- <span id="refillnozzle-diameter-mm"></span>`fn diameter_mm(&self) -> Option<f64>`

  The nozzle diameter in millimetres.

#### Trait Implementations

##### `impl Clone for RefillNozzle`

- <span id="refillnozzle-clone"></span>`fn clone(&self) -> RefillNozzle` — [`RefillNozzle`](#refillnozzle)

##### `impl Debug for RefillNozzle`

- <span id="refillnozzle-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillNozzle`

- <span id="refillnozzle-default"></span>`fn default() -> RefillNozzle` — [`RefillNozzle`](#refillnozzle)

##### `impl Deserialize<'de> for RefillNozzle`

- <span id="refillnozzle-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillNozzle`

##### `impl PartialEq for RefillNozzle`

- <span id="refillnozzle-partialeq-eq"></span>`fn eq(&self, other: &RefillNozzle) -> bool` — [`RefillNozzle`](#refillnozzle)

##### `impl Serialize for RefillNozzle`

- <span id="refillnozzle-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillSlot`

```rust
struct RefillSlot {
    pub ams_id: u8,
    pub slot_id: u8,
}
```

One AMS slot as the refill protocol addresses it: `pos = (ams_id << 8) | slot_id`.

Both the `refill` command and `RefillInfo.spool[].pos` use this packing (BambuStudio
`encode_slot_pos`, `DevFilaAutoRefillMgrCtrl.cpp`, and `parse_refill_slot`,
`DevFilaAutoRefillMgr.cpp`). An external spool holder is `(ams_id, 0)`: BambuStudio's
`sGetRefillIndexMap` builds `{virtual_tray_id, 0}` for it.

#### Fields

- **`ams_id`**: `u8`

  The AMS unit id, or an external spool holder id.

- **`slot_id`**: `u8`

  The slot within the unit; `0` for an external spool holder.

#### Implementations

- <span id="refillslot-new"></span>`const fn new(ams_id: u8, slot_id: u8) -> Self`

  Builds a slot from its unit id and slot index.

- <span id="refillslot-pos"></span>`const fn pos(self) -> u16`

  The packed `pos` the wire carries, `(ams_id << 8) | slot_id`.

  Packs the ids as given. The A2L-attached AMS Lite's physical `16` is the caller's to
  supply; [`PrinterClient`](../../../client/index.md#printerclient) methods translate it.

- <span id="refillslot-from-pos"></span>`const fn from_pos(pos: u32) -> Self`

  Unpacks a wire `pos`, keeping only its low two bytes as BambuStudio does.

#### Trait Implementations

##### `impl Clone for RefillSlot`

- <span id="refillslot-clone"></span>`fn clone(&self) -> RefillSlot` — [`RefillSlot`](#refillslot)

##### `impl Copy for RefillSlot`

##### `impl Debug for RefillSlot`

- <span id="refillslot-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for RefillSlot`

- <span id="refillslot-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillSlot`

##### `impl Eq for RefillSlot`

##### `impl Hash for RefillSlot`

- <span id="refillslot-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RefillSlot`

- <span id="refillslot-partialeq-eq"></span>`fn eq(&self, other: &RefillSlot) -> bool` — [`RefillSlot`](#refillslot)

##### `impl Serialize for RefillSlot`

- <span id="refillslot-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillSpool`

```rust
struct RefillSpool {
    pub pos: Option<u32>,
    pub ext: Option<i32>,
}
```

One member of a refill group, as `RefillInfo[].spool[]` carries it.

#### Fields

- **`pos`**: `Option<u32>`

  The packed slot, `(ams_id << 8) | slot_id`; decode it with [`slot`](#refillspool).

- **`ext`**: `Option<i32>`

  `0` for a link the printer made, `1` for one a user added; decode it with [`origin`](#refillspool).

#### Implementations

- <span id="refillspool-slot"></span>`fn slot(&self) -> Option<RefillSlot>` — [`RefillSlot`](#refillslot)

  The slot, with the A2L-attached AMS Lite's physical `16` normalized to the crate's `6`.

  `None` when the entry has no `pos`, which BambuStudio skips.

- <span id="refillspool-origin"></span>`fn origin(&self) -> Option<RefillOrigin>` — [`RefillOrigin`](#refillorigin)

  Who made the link, `None` for an absent `ext` or one that is neither `0` nor `1`.

#### Trait Implementations

##### `impl Clone for RefillSpool`

- <span id="refillspool-clone"></span>`fn clone(&self) -> RefillSpool` — [`RefillSpool`](#refillspool)

##### `impl Debug for RefillSpool`

- <span id="refillspool-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillSpool`

- <span id="refillspool-default"></span>`fn default() -> RefillSpool` — [`RefillSpool`](#refillspool)

##### `impl Deserialize<'de> for RefillSpool`

- <span id="refillspool-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillSpool`

##### `impl Eq for RefillSpool`

##### `impl PartialEq for RefillSpool`

- <span id="refillspool-partialeq-eq"></span>`fn eq(&self, other: &RefillSpool) -> bool` — [`RefillSpool`](#refillspool)

##### `impl Serialize for RefillSpool`

- <span id="refillspool-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillOrigin`

```rust
enum RefillOrigin {
    Auto,
    Manual,
}
```

Whether a refill link was made by the printer or by hand.

#### Variants

- **`Auto`**

  The printer linked the slot itself (`ext` `0`).

- **`Manual`**

  A user added the slot (`ext` `1`).

#### Trait Implementations

##### `impl Clone for RefillOrigin`

- <span id="refillorigin-clone"></span>`fn clone(&self) -> RefillOrigin` — [`RefillOrigin`](#refillorigin)

##### `impl Copy for RefillOrigin`

##### `impl Debug for RefillOrigin`

- <span id="refillorigin-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillOrigin`

##### `impl PartialEq for RefillOrigin`

- <span id="refillorigin-partialeq-eq"></span>`fn eq(&self, other: &RefillOrigin) -> bool` — [`RefillOrigin`](#refillorigin)

