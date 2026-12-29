*[bambino](../index.md) / [ams](index.md)*

---

# Module `ams`

# AMS Filament System

Helpers for working with Bambu Lab's Automatic Material System.

Handles the mapping between slicer material slots and physical AMS tray positions,
including multi-AMS index resolution, spool presence detection, and stale tray data
cleanup. Supports standard AMS units, AMS-HT dry chambers, and virtual external spools.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`auto_map`](auto_map/index.md) | mod | # Deriving an AMS mapping from a plate's filaments and the loaded trays |
| [`mapping`](mapping/index.md) | mod | # AMS Slicer Mapping & Filament Change Builders |
| [`parser`](parser/index.md) | mod | # AMS Telemetry & Bitmask Parser |

## Modules

- [`auto_map`](auto_map/index.md) — # Deriving an AMS mapping from a plate's filaments and the loaded trays
- [`mapping`](mapping/index.md) — # AMS Slicer Mapping & Filament Change Builders
- [`parser`](parser/index.md) — # AMS Telemetry & Bitmask Parser


---

## Types

### `AmsMappingResult`

```rust
struct AmsMappingResult {
    pub matches: Vec<FilamentMatch>,
    // [REDACTED: Private Fields]
}
```

The mapping [`derive_ams_mapping`](auto_map/index.md#derive-ams-mapping) found and what each filament matched.

#### Fields

- **`matches`**: `Vec<FilamentMatch>`

  One record per filament given, in the order given.

#### Implementations

- <span id="amsmappingresult-mapping2"></span>`fn mapping2(&self) -> &[AmsMapping2Entry]` — [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry)

  The `ams_mapping2` array, for display or serialising.

  To send it, pass the whole result to
  [`PrintJobConfig::with_ams_mapping_result`](../mqtt/index.md).

- <span id="amsmappingresult-unmatched"></span>`fn unmatched(&self) -> impl Iterator<Item = &FilamentMatch>` — [`FilamentMatch`](auto_map/index.md#filamentmatch)

  The filaments nothing loaded matched.

  [`start_print`](../client/index.md#printerclient) refuses a job built with
  [`with_ams_mapping_result`](../mqtt/index.md) while
  this is non-empty, with no override: see the module doc's "Using the result". Report
  them, or ask the user for a mapping of their own.

- <span id="amsmappingresult-is-complete"></span>`fn is_complete(&self) -> bool`

  Whether every filament matched a tray.

#### Trait Implementations

##### `impl Clone for AmsMappingResult`

- <span id="amsmappingresult-clone"></span>`fn clone(&self) -> AmsMappingResult` — [`AmsMappingResult`](auto_map/index.md#amsmappingresult)

##### `impl Debug for AmsMappingResult`

- <span id="amsmappingresult-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for AmsMappingResult`

- <span id="amsmappingresult-partialeq-eq"></span>`fn eq(&self, other: &AmsMappingResult) -> bool` — [`AmsMappingResult`](auto_map/index.md#amsmappingresult)

### `FilamentMatch`

```rust
struct FilamentMatch {
    pub filament_id: u32,
    pub source: Option<super::mapping::MaterialSource>,
    pub distance: Option<f32>,
}
```

Where one filament landed.

#### Fields

- **`filament_id`**: `u32`

  The project filament index, 1-based, as [`PlateFilament::id`](../ftps/project/slice_info/index.md#platefilament).

- **`source`**: `Option<super::mapping::MaterialSource>`

  The tray it matched, or `None` when nothing loaded matched.

- **`distance`**: `Option<f32>`

  BambuStudio's distance for the pair, `None` when unmatched.
  
  It is the colour distance (0 to 1000), plus 2000 for a tray that reports a colour list or
  a colour type, plus 0 for a preset match, 10000 for a class match or 20000 for a
  same-material tray of another class. So a preset match is at most 3000, a class match
  10000 to 13000, and another class 20000 and above. Read it to decide whether a match is
  close enough to print.

#### Trait Implementations

##### `impl Clone for FilamentMatch`

- <span id="filamentmatch-clone"></span>`fn clone(&self) -> FilamentMatch` — [`FilamentMatch`](auto_map/index.md#filamentmatch)

##### `impl Copy for FilamentMatch`

##### `impl Debug for FilamentMatch`

- <span id="filamentmatch-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for FilamentMatch`

- <span id="filamentmatch-partialeq-eq"></span>`fn eq(&self, other: &FilamentMatch) -> bool` — [`FilamentMatch`](auto_map/index.md#filamentmatch)

### `RackMapping<'a>`

```rust
struct RackMapping<'a> {
    pub docks: u8,
    pub nozzles: Option<&'a crate::types::telemetry::NozzleCollection>,
    pub allow_manual_feed: bool,
}
```

What the rack path of the mapping reads: the rack's size and the hotends' telemetry.

#### Fields

- **`docks`**: `u8`

  The rack's docks, [`NozzleLayout::Rack::docks`]: `9` on the H3C, `7` on the P3C.

- **`nozzles`**: `Option<&'a crate::types::telemetry::NozzleCollection>`

  The printer's `device.nozzle` telemetry. `None` leaves every filament unmatched, since no
  hotend is known to reach any slot.

- **`allow_manual_feed`**: `bool`

  Whether a slot that needs a manual step (the AMS 3P, an external input, or any slot behind
  a hotend already holding filament from a rack AMS or an external spool) may be picked.
  
  BambuStudio's `SelectMachineDialog::do_ams_mapping` leaves it `false`, and so does
  [`MappingNozzles::for_model`](auto_map/index.md#mappingnozzles).

#### Trait Implementations

##### `impl Clone for RackMapping<'a>`

- <span id="rackmapping-clone"></span>`fn clone(&self) -> RackMapping<'a>` — [`RackMapping`](auto_map/index.md#rackmapping)

##### `impl Copy for RackMapping<'a>`

##### `impl Debug for RackMapping<'a>`

- <span id="rackmapping-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `AmsMapping2Entry`

```rust
struct AmsMapping2Entry {
    pub ams_id: u8,
    pub slot_id: u8,
}
```

Structured object detailing unit and slot coordinates within `ams_mapping2` arrays.

#### Fields

- **`ams_id`**: `u8`

  AMS unit index (0-3 for standard, 16 for an A2L-attached AMS Lite, 32 for the AMS 3H,
  33 for the AMS 3P, 128-135 for AMS-HT, 254/255 for external/unmapped).
  
  Id 16 is a real physical unit, not a sentinel — omitting it here is the exact footgun
  [`AmsEntryKind`](mapping/index.md#amsentrykind) warns about, since a caller reading this field in isolation could add
  defensive rejection that breaks A2L support (issue #221). Classify with
  [`classify_mapping2_entry`](mapping/index.md#classify-mapping2-entry) rather than re-deriving the ranges.

- **`slot_id`**: `u8`

  Tray slot index within the unit (0-3 for standard AMS, 0-8 for the AMS 3H, 0-6 for
  the AMS 3P, 0 for single-slot units).

#### Implementations

- <span id="amsmapping2entry-const-unmapped"></span>`const UNMAPPED: Self`

#### Trait Implementations

##### `impl Clone for AmsMapping2Entry`

- <span id="amsmapping2entry-clone"></span>`fn clone(&self) -> AmsMapping2Entry` — [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry)

##### `impl Debug for AmsMapping2Entry`

- <span id="amsmapping2entry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for AmsMapping2Entry`

- <span id="amsmapping2entry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsMapping2Entry`

##### `impl Eq for AmsMapping2Entry`

##### `impl PartialEq for AmsMapping2Entry`

- <span id="amsmapping2entry-partialeq-eq"></span>`fn eq(&self, other: &AmsMapping2Entry) -> bool` — [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry)

##### `impl Serialize for AmsMapping2Entry`

- <span id="amsmapping2entry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `MappingFinding`

```rust
struct MappingFinding {
    pub filament_id: u32,
    pub issue: MappingIssue,
}
```

One problem a mapping has with one filament of the plate.

#### Fields

- **`filament_id`**: `u32`

  The filament, 1-based, as [`PlateFilament::id`](../ftps/project/slice_info/index.md#platefilament) numbers it.

- **`issue`**: `MappingIssue`

  What is wrong with its mapping.

#### Trait Implementations

##### `impl Clone for MappingFinding`

- <span id="mappingfinding-clone"></span>`fn clone(&self) -> MappingFinding` — [`MappingFinding`](#mappingfinding)

##### `impl Debug for MappingFinding`

- <span id="mappingfinding-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for MappingFinding`

- <span id="mappingfinding-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for MappingFinding`

##### `impl PartialEq for MappingFinding`

- <span id="mappingfinding-partialeq-eq"></span>`fn eq(&self, other: &MappingFinding) -> bool` — [`MappingFinding`](#mappingfinding)

##### `impl ToString for MappingFinding`

- <span id="mappingfinding-tostring-to-string"></span>`fn to_string(&self) -> String`

### `MappingNozzles<'a>`

```rust
enum MappingNozzles<'a> {
    Single,
    Dual {
        filament_switch: Option<bool>,
    },
    DirectRack(RackMapping<'a>),
}
```

How a printer's hotends are arranged, as the automatic mapping needs to know it.

Build it with [`MappingNozzles::for_model`](auto_map/index.md#mappingnozzles).

#### Variants

- **`Single`**

  One nozzle: every unit is a candidate and the external spool never is.

- **`Dual`**

  Two extruders: filaments are split by `filament_maps` and units by their extruder binding.

- **`DirectRack`**

  A directly connected hotend rack (H3C, P3C): each hotend reaches its own slots.

#### Implementations

- <span id="mappingnozzles-for-model"></span>`fn for_model(layout: NozzleLayout, nozzles: Option<&'a NozzleCollection>, filament_switch: Option<bool>) -> Self` — [`NozzleLayout`](../quirks/index.md#nozzlelayout), [`NozzleCollection`](../types/telemetry/device/index.md#nozzlecollection)

  The arrangement for a model's `layout` and its cached `device.nozzle` and Filament Track Switch telemetry.

  A rack with no fixed hotend is [`DirectRack`](auto_map/index.md#mappingnozzles), BambuStudio's
  `DevNozzleRack::IsDirectConnectedRack`; the H2C's rack keeps its fixed hotend and maps as
  [`Dual`](auto_map/index.md#mappingnozzles). `nozzles` is read only for a direct rack, and `filament_switch`
  only for [`Dual`](auto_map/index.md#mappingnozzles).

#### Trait Implementations

##### `impl Clone for MappingNozzles<'a>`

- <span id="mappingnozzles-clone"></span>`fn clone(&self) -> MappingNozzles<'a>` — [`MappingNozzles`](auto_map/index.md#mappingnozzles)

##### `impl Copy for MappingNozzles<'a>`

##### `impl Debug for MappingNozzles<'a>`

- <span id="mappingnozzles-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `LoadExtruderRequirement`

```rust
enum LoadExtruderRequirement {
    Derived,
    Required,
    SwitchNotSetUp,
    Unknown,
}
```

What a filament load needs as its `extruder_id`, from the Filament Track Switch's state.

Returned by
`Telemetry::load_extruder_requirement`.
It applies to every load address, external spools included, and never to an unload.

#### Variants

- **`Derived`**

  No Filament Track Switch is installed. The firmware derives the hotend from the AMS's
  own extruder binding, so pass `extruder_id: None`.

- **`Required`**

  A switch is installed and set up, and any AMS can reach either hotend through it.
  The firmware discards a load that does not name the hotend, so pass `Some(0)`
  (right/main) or `Some(1)` (left/deputy).

- **`SwitchNotSetUp`**

  A switch is installed, but at least one AMS is not bound to one of its inlets.
  
  The firmware cannot route a load until the switch is set up on the printer, so every
  load is refused. This mirrors BambuStudio, which refuses with "The Filament Track
  Switch has not been setup. Please setup on printer."

- **`Unknown`**

  Not known yet. No `print.aux` has been seen, or a switch is reported but no AMS
  report has arrived. Poll telemetry and ask again.

#### Trait Implementations

##### `impl Clone for LoadExtruderRequirement`

- <span id="loadextruderrequirement-clone"></span>`fn clone(&self) -> LoadExtruderRequirement` — [`LoadExtruderRequirement`](#loadextruderrequirement)

##### `impl Copy for LoadExtruderRequirement`

##### `impl Debug for LoadExtruderRequirement`

- <span id="loadextruderrequirement-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for LoadExtruderRequirement`

##### `impl PartialEq for LoadExtruderRequirement`

- <span id="loadextruderrequirement-partialeq-eq"></span>`fn eq(&self, other: &LoadExtruderRequirement) -> bool` — [`LoadExtruderRequirement`](#loadextruderrequirement)

### `AmsEntryKind`

```rust
enum AmsEntryKind {
    Standard,
    Ht,
    AmsLite,
    Ams3H,
    Ams3P,
    External,
    Invalid,
}
```

What kind of feed location a raw [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry)'s `ams_id`/`slot_id` pair names.

Single place the "which `ams_id`s are real physical units" rule lives. `MaterialSource`'s
own methods can rely on the enum variant to tell them, but every function that instead
re-derives physical-ness from a hand-built `AmsMapping2Entry` has to reproduce the same
range checks — and each one independently missed an A2L-attached AMS Lite's physical id 16 when
it was added (issue #221). Route those through [`classify_mapping2_entry`](mapping/index.md#classify-mapping2-entry) so a new one
cannot omit a unit type by hand.

#### Variants

- **`Standard`**

  Standard 4-slot AMS unit, `ams_id` 0-3 with an in-range `slot_id`.

- **`Ht`**

  Single-slot AMS-HT unit, `ams_id` 128-135.

- **`AmsLite`**

  The A2L's 4-slot AMS Lite, carried on the wire as physical unit id 16.

- **`Ams3H`**

  The H3C's nine-slot AMS 3H, carried on the wire as unit id 32 with a local slot `0..=8`.

- **`Ams3P`**

  The P3C's seven-slot AMS 3P, carried on the wire as unit id 33 with a local slot `0..=6`.

- **`External`**

  One of the two external-spool sentinel ids (254/255), including the
  `{255, 255}` unmapped sentinel, or a rack external input `247..=253` with slot `0`.
  
  Model-free: a caller that knows the model narrows the range itself.

- **`Invalid`**

  Neither a validly-ranged physical unit nor a recognized sentinel.

#### Trait Implementations

##### `impl Clone for AmsEntryKind`

- <span id="amsentrykind-clone"></span>`fn clone(&self) -> AmsEntryKind` — [`AmsEntryKind`](mapping/index.md#amsentrykind)

##### `impl Copy for AmsEntryKind`

##### `impl Debug for AmsEntryKind`

- <span id="amsentrykind-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsEntryKind`

##### `impl PartialEq for AmsEntryKind`

- <span id="amsentrykind-partialeq-eq"></span>`fn eq(&self, other: &AmsEntryKind) -> bool` — [`AmsEntryKind`](mapping/index.md#amsentrykind)

### `AmsLiteSlot`

```rust
enum AmsLiteSlot {
    NotSupported,
    Additive,
    Exclusive,
}
```

How a model accepts an AMS Lite alongside its shared AMS pool.

Confirmed against `MODEL_MATRIX.csv`'s "AMS Unit Limits" row.

#### Variants

- **`NotSupported`**

  No AMS Lite attaches (X1C, X1E, P1P, P1S).

- **`Additive`**

  One AMS Lite attaches *in addition to* the full shared pool (A2L).
  
  It reports physical unit id 16 ([`AmsEntryKind::AmsLite`](mapping/index.md#amsentrykind)), so it is counted on its own
  and never against the shared pool.

- **`Exclusive`**

  One AMS Lite attaches *instead of* the shared pool, never combined with it (A1, A1 Mini).
  
  On these models the AMS Lite shares ids `0..=3` with standard AMS units, so an
  `ams_mapping2` cannot say which unit is the Lite and [`is_ams_pool_composition_valid`](mapping/index.md#is-ams-pool-composition-valid)
  cannot enforce the exclusivity; the unit's type is in telemetry
  ([`AmsUnitModel`](../types/telemetry/index.md)).

#### Trait Implementations

##### `impl Clone for AmsLiteSlot`

- <span id="amsliteslot-clone"></span>`fn clone(&self) -> AmsLiteSlot` — [`AmsLiteSlot`](mapping/index.md#amsliteslot)

##### `impl Copy for AmsLiteSlot`

##### `impl Debug for AmsLiteSlot`

- <span id="amsliteslot-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsLiteSlot`

##### `impl PartialEq for AmsLiteSlot`

- <span id="amsliteslot-partialeq-eq"></span>`fn eq(&self, other: &AmsLiteSlot) -> bool` — [`AmsLiteSlot`](mapping/index.md#amsliteslot)

### `AmsPoolComposition`

```rust
enum AmsPoolComposition {
    Shared {
        max_units: u8,
        ams_lite: AmsLiteSlot,
    },
    Independent {
        max_standard: u8,
        max_ht: u8,
    },
}
```

Per-model AMS unit pool structure, confirmed against `MODEL_MATRIX.csv`'s
"AMS Unit Limits" row (user-supplied official Bambu documentation).

An A2L-attached AMS Lite reports physical unit id 16, which
[`normalize_ams_unit_id`](#normalize-ams-unit-id) maps to 6 on ingest, and
[`MaterialSource::AmsLite`](mapping/index.md#materialsource) addresses its slots with their own wire encodings.

#### Variants

- **`Shared`**

  Standard AMS and AMS-HT units draw from one combined pool of `max_units` total
  (X1, X1C, X1E, P1P, P1S, A1, A1 Mini, A2L, H3C, P3C).

- **`Independent`**

  Standard AMS and AMS-HT units draw from independent pools, each with its own cap
  (H2C, H2D, H2D Pro, H2S, X2D, P2S).

#### Implementations

- <span id="amspoolcomposition-max-units"></span>`fn max_units(self) -> u8`

  Returns the most external AMS units the model can have attached at once, of every kind together.

  Size a per-unit UI to this, plus one on an H3C or P3C: their built-in AMS 3H or AMS 3P is
  outside the pool and not counted.

  An A2L's additive AMS Lite counts, so it answers 5. An A1's exclusive AMS Lite does not
  raise the total, since it replaces the pool rather than joining it.

#### Trait Implementations

##### `impl Clone for AmsPoolComposition`

- <span id="amspoolcomposition-clone"></span>`fn clone(&self) -> AmsPoolComposition` — [`AmsPoolComposition`](mapping/index.md#amspoolcomposition)

##### `impl Copy for AmsPoolComposition`

##### `impl Debug for AmsPoolComposition`

- <span id="amspoolcomposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsPoolComposition`

##### `impl PartialEq for AmsPoolComposition`

- <span id="amspoolcomposition-partialeq-eq"></span>`fn eq(&self, other: &AmsPoolComposition) -> bool` — [`AmsPoolComposition`](mapping/index.md#amspoolcomposition)

### `MaterialSource`

```rust
enum MaterialSource {
    StandardAms {
        ams_id: u8,
        slot_id: u8,
    },
    AmsHt {
        ams_id: u8,
    },
    AmsLite {
        slot_id: u8,
    },
    Ams3H {
        slot_id: u8,
    },
    Ams3P {
        slot_id: u8,
    },
    ExternalSpool,
    ExternalSpoolLeft,
    ExternalSpoolRight,
    ExternalInput {
        ams_id: u8,
    },
    Unmapped,
}
```

Enumeration of possible physical feed locations for loaded spools.

#### Variants

- **`StandardAms`**

  Spool loaded inside a standard 4-slot AMS unit.

- **`AmsHt`**

  Spool loaded inside a single-slot High-Temperature (AMS-HT) dry-chamber.

- **`AmsLite`**

  Spool loaded inside the A2L's 4-slot AMS Lite.
  
  Kept separate from [`MaterialSource::StandardAms`](mapping/index.md#materialsource) because this unit's two wire
  encodings do not follow the standard unit's: the flat `ams_mapping` array carries the
  bare **local** slot rather than a global `ams_id * 4 + slot` channel, and `ams_mapping2`
  carries the **physical** unit id 16 rather than the normalized 6 the rest of the crate
  addresses it by. A `StandardAms { ams_id: 6, .. }` would get both wrong.

- **`Ams3H`**

  Spool loaded inside the H3C's built-in nine-slot AMS 3H (unit id 32).
  
  Kept separate from [`MaterialSource::StandardAms`](mapping/index.md#materialsource) because its flat `ams_mapping` channel
  is the global tray id `28 + slot`, not `ams_id * 4 + slot`, and `ams_mapping2` carries
  `{ams_id: 32, slot_id: k}` with the local slot (bambuddy, tested).

- **`Ams3P`**

  Spool loaded inside the P3C's seven-slot AMS 3P (unit id 33).
  
  Kept separate from [`MaterialSource::StandardAms`](mapping/index.md#materialsource) because its flat `ams_mapping` channel
  is the global tray id `37 + slot`, not `ams_id * 4 + slot`, and `ams_mapping2` carries
  `{ams_id: 33, slot_id: k}` with the local slot (BambuStudio `_parse_tray_info`,
  `DeviceCore/DevMapping.cpp`).

- **`ExternalSpool`**

  Default virtual external spool holder (used for standard single-nozzle models).
  
  Same wire address as [`ExternalSpoolRight`](mapping/index.md#materialsource): `ams_id` 255,
  BambuStudio's `VIRTUAL_TRAY_MAIN_ID`. Either name produces an identical entry.

- **`ExternalSpoolLeft`**

  Left external spool holder (specifically used on dual-nozzle IDEX systems).
  
  `ams_id` 254, BambuStudio's `VIRTUAL_TRAY_DEPUTY_ID`, which feeds extruder 1
  (`DEPUTY_EXTRUDER_ID`), the left nozzle on the H2D and the X2D alike. The X2D's own
  screen calls that nozzle "Main" (`resources/printers/N6.json`, `tool_head_display_names`).

- **`ExternalSpoolRight`**

  Right external spool holder (specifically used on dual-nozzle IDEX systems).
  
  Same wire address as [`ExternalSpool`](mapping/index.md#materialsource): `ams_id` 255, BambuStudio's
  `VIRTUAL_TRAY_MAIN_ID`, which feeds extruder 0 (`MAIN_EXTRUDER_ID`), the right nozzle on
  the H2D and the X2D alike. "Main" is BambuStudio's name for extruder 0, not the
  printer's: the X2D's own screen calls the right nozzle "Auxiliary". Only
  [`ExternalSpoolLeft`](mapping/index.md#materialsource) (254) differs.

- **`ExternalInput`**

  One of the per-hotend external inputs of a rack with no fixed hotend (`vir_slot` ids).
  
  The `ams_mapping2` entry is `{ams_id, slot_id: 0}`, the shape BambuStudio builds for an
  external tray (`DevMapping.cpp`, `try_add` with `slot_id` 0). Build it through
  [`ModelQuirks::external_input_source`](../quirks/index.md#modelquirks),
  which checks the id against the model; this enum has no model, so an id below `247`, the
  lowest any model reports, becomes the unmapped entry.
  
  In the flat `ams_mapping`, `254`/`255` carry `-1` like every external spool. A rack input
  `247..=253` carries its own id when the job is built for a model that has it (#698,
  BambuStudio `get_ams_mapping_result`). [`flat_channel_id`](mapping/index.md#materialsource) has no
  model, so it answers `-1`.
  `start_print` applies the model's rule when it builds the request.

- **`Unmapped`**

  Virtual unmapped placeholder slot (indicates an unused project filament).

#### Implementations

- <span id="materialsource-flat-channel-id"></span>`fn flat_channel_id(&self) -> i32`

  Computes the flat channel integer value used in standard `ams_mapping` arrays.

  **External Spool Flat-Mapping Restrictions [REF-AMS-MAP]:**
  The printer's motion controller rejects absolute external virtual spool IDs (such as
  254 or 255) if passed inside the flat `ams_mapping` array, throwing a `0700_8012`
  "Failed to get AMS mapping table" error. Virtual external spools and unused slots
  must strictly be mapped to the `-1` (unmapped) sentinel in the flat array.

  Derived from [`to_mapping2_entry`](mapping/index.md#materialsource) through
  [`flat_channel_id_for_entry`](mapping/index.md#flat-channel-id-for-entry), so the two encodings can't disagree. An out-of-range
  hand-built `StandardAms`/`AmsHt`/`AmsLite` becomes the unmapped entry there and `-1` here.

- <span id="materialsource-to-mapping2-entry"></span>`fn to_mapping2_entry(&self) -> AmsMapping2Entry` — [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry)

  Converts this source location into a structured `ams_mapping2` JSON entry.

#### Trait Implementations

##### `impl Clone for MaterialSource`

- <span id="materialsource-clone"></span>`fn clone(&self) -> MaterialSource` — [`MaterialSource`](mapping/index.md#materialsource)

##### `impl Copy for MaterialSource`

##### `impl Debug for MaterialSource`

- <span id="materialsource-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for MaterialSource`

##### `impl PartialEq for MaterialSource`

- <span id="materialsource-partialeq-eq"></span>`fn eq(&self, other: &MaterialSource) -> bool` — [`MaterialSource`](mapping/index.md#materialsource)

### `MappingIssue`

```rust
enum MappingIssue {
    Unmapped,
    TrayNotReported {
        entry: super::mapping::AmsMapping2Entry,
    },
    EmptyTray {
        entry: super::mapping::AmsMapping2Entry,
    },
    MaterialDiffers {
        entry: super::mapping::AmsMapping2Entry,
        file: String,
        tray: String,
    },
    ExternalSpoolMaterialDiffers {
        entry: super::mapping::AmsMapping2Entry,
        file: String,
        spool: String,
    },
    ExternalSpoolShared {
        entry: super::mapping::AmsMapping2Entry,
    },
    FlatChannelUnresolved {
        channel: i32,
    },
}
```

What is wrong with a filament's mapping.

[`is_blocking`](mapping_check/index.md#mappingissue) separates what BambuStudio refuses from what it asks the
user to confirm.

#### Variants

- **`Unmapped`**

  The filament is mapped to nothing. Blocking.

- **`TrayNotReported`**

  The mapping names a unit and slot (or external spool) the last report doesn't have. Blocking.

- **`EmptyTray`**

  The mapped AMS tray holds no filament. Blocking.

- **`MaterialDiffers`**

  The mapped AMS tray holds another material than the file's. Blocking.

- **`ExternalSpoolMaterialDiffers`**

  The mapped external spool's type differs from the file's. A warning.

- **`ExternalSpoolShared`**

  Filaments of more than one `tray_info_idx` are mapped to this external spool. A warning.

- **`FlatChannelUnresolved`**

  A flat `ams_mapping` channel that can't be resolved to one tray, so it wasn't checked. A warning.

#### Implementations

- <span id="mappingissue-is-blocking"></span>`fn is_blocking(&self) -> bool`

  Returns true when BambuStudio would refuse the send over this, false when it only asks the user to confirm or the check couldn't tell.

#### Trait Implementations

##### `impl Clone for MappingIssue`

- <span id="mappingissue-clone"></span>`fn clone(&self) -> MappingIssue` — [`MappingIssue`](#mappingissue)

##### `impl Debug for MappingIssue`

- <span id="mappingissue-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for MappingIssue`

##### `impl PartialEq for MappingIssue`

- <span id="mappingissue-partialeq-eq"></span>`fn eq(&self, other: &MappingIssue) -> bool` — [`MappingIssue`](#mappingissue)


---

## Functions

### `color_distance`

```rust
fn color_distance(a: [u8; 4], b: [u8; 4]) -> f32
```

BambuStudio's `GUI::calc_color_distance`: CIELAB ΔE76 combined with the alpha difference, clamped to `0..=1000`.

Each colour is `[r, g, b, a]`. The distance is
`sqrt(ΔE76(Lab1, Lab2)^2 + ((a1 - a2) * 100)^2)` with alpha in `0.0..=1.0`, and `Lab` comes
from `RGB2Lab` (`RGB2XYZ` with the D65 matrix of `ColorSpaceConvert.cpp`, then `XYZ2Lab`
against its `95.047 / 100 / 108.883` white).

### `derive_ams_mapping`

```rust
fn derive_ams_mapping(filaments: &crate::ftps::project::PlateFilaments, ams: Option<&crate::types::telemetry::AmsStatusReport>, external_spools: &[crate::types::telemetry::VirtualTray], nozzles: MappingNozzles<'_>) -> AmsMappingResult
```

**Types:** [`PlateFilaments`](../ftps/project/index.md#platefilaments), [`AmsStatusReport`](../types/telemetry/ams/index.md#amsstatusreport), [`VirtualTray`](../types/telemetry/ams/index.md#virtualtray), [`MappingNozzles`](auto_map/index.md#mappingnozzles), [`AmsMappingResult`](auto_map/index.md#amsmappingresult)

Derives an `ams_mapping2` for `filaments` from the AMS telemetry in `ams` and the external spools in `external_spools`.

`ams` is `Telemetry::ams` and `external_spools` is
`vir_slot` (empty on a single-nozzle printer, which
never maps to its external spool). `nozzles` is the printer's arrangement, from
[`MappingNozzles::for_model`](auto_map/index.md#mappingnozzles). `None` for `ams`, or no loaded tray, leaves every filament
unmatched; it is not an error.

Prefer [`PrinterClient::derive_ams_mapping`](../client/index.md#printerclient),
which supplies all four. See the module doc for the match and where it differs from
BambuStudio. A filament whose `id` is 0 or above 32 (BambuStudio's project limit) is left
unmatched and out of the array.

### `is_ams_ht_id`

```rust
const fn is_ams_ht_id(ams_id: u8) -> bool
```

Returns true for an AMS-HT unit id (`128..=135`), a single-slot unit.

### `normalize_ams_unit_id`

```rust
fn normalize_ams_unit_id(ams_id: u8) -> u8
```

Normalizes an AMS unit id reported on the wire into the id this crate addresses it by.

Only an A2L-attached AMS Lite's physical id 16 is remapped (to 6); every other id passes through
untouched, and no other Bambu unit reports id 16, so the remap is self-scoping. Applied on
the inbound telemetry boundary so that `tray_exist_bits`, `resolve_global_tray_id` and the
mapping builders all agree on one id; the physical 16 is restored only on the outbound wire
by `crate::ams::MaterialSource::to_mapping2_entry`.

The firmware is internally inconsistent about this unit, which is why one constant cannot
cover it: `tray_exist_bits` uses bit base 24 (id 6's position, not id 16's), `tray_now`
reports a local slot 0-3, and only `ams_mapping2` and the per-unit commands carry 16.

### `build_ams_mapping`

```rust
fn build_ams_mapping(allocations: &[(usize, MaterialSource)]) -> Vec<i32>
```

**Types:** [`MaterialSource`](mapping/index.md#materialsource)

Builds the flat `ams_mapping` integer array from raw project allocations.

`allocations` is a slice of `(filament_id, MaterialSource)` pairs where `filament_id`
represents the 1-based index (1 to N) of the project material defined in the slicer.
Ids above `AMS_MAX_PROJECT_FILAMENTS` (BambuStudio's 32-filament project limit) are dropped
with a warning rather than sizing the output array.

**Array Length Rule [REF-AMS-MAP]:**
The length of the array is governed by the highest filament ID index present in the project,
rather than the total count of active spools. If a project uses filament 1 and filament 4,
the array must be padded to a length of 4 (elements 0 to 3), using the `-1` sentinel for
intermediate unused filament indexes.

### `build_ams_mapping2`

```rust
fn build_ams_mapping2(allocations: &[(usize, MaterialSource)]) -> Vec<AmsMapping2Entry>
```

**Types:** [`MaterialSource`](mapping/index.md#materialsource), [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry)

Builds the structured `ams_mapping2` object array from raw project allocations.

Symmetrical to `build_ams_mapping`, this array provides detailed physical unit routing
parameters to ensure correct material transitions on multi-AMS and IDEX platforms.

### `classify_mapping2_entry`

```rust
fn classify_mapping2_entry(entry: &AmsMapping2Entry) -> AmsEntryKind
```

**Types:** [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry), [`AmsEntryKind`](mapping/index.md#amsentrykind)

Classifies a raw `ams_mapping2` entry by the kind of feed location it names.

`slot_id` is range-checked for the multi-slot unit types (standard and AMS Lite) but
ignored for AMS-HT, which is single-slot and encodes nothing in the field, and for the
external sentinels, whose `slot_id` is `0` or `255` depending on whether the entry means
"external spool" or "unmapped".

### `is_ams_pool_composition_valid`

```rust
fn is_ams_pool_composition_valid(mapping2: &[AmsMapping2Entry], composition: AmsPoolComposition) -> bool
```

**Types:** [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry), [`AmsPoolComposition`](mapping/index.md#amspoolcomposition)

Validates a constructed `ams_mapping2` against the model's actual AMS pool structure.
Rejects configs no real hardware combination could serve — e.g. 4 standard +
8 AMS-HT units on a P2S, which only has independent pools of 4 and 4.

Counts *distinct* `ams_id`s used (not slot allocations) — a config referencing the same
unit across multiple slots isn't an extra unit. External-spool and unmapped sentinel
entries are ignored, since they don't occupy a physical AMS unit slot.

An A2L-attached AMS Lite (id 16) is valid only on a model with [`AmsLiteSlot::Additive`](mapping/index.md#amsliteslot),
and never counts against the shared pool there. [`AmsLiteSlot::Exclusive`](mapping/index.md#amsliteslot) is not enforced:
an A1's AMS Lite uses the standard ids, so nothing in the mapping identifies it.

### `is_external_spool_safety_valid`

```rust
fn is_external_spool_safety_valid(is_single_nozzle: bool, mapping2: &[AmsMapping2Entry]) -> bool
```

**Types:** [`AmsMapping2Entry`](mapping/index.md#amsmapping2entry)

Verifies whether standard expansion systems are active, returning the safe `use_ams` toggle.

**Mandatory use_ams Override on Single-Nozzle Systems [REF-AMS-USEAMS]:**
If a print job is dispatched exclusively from the external spool (meaning all active project
filaments map to `ExternalSpool` or are left `Unmapped`), single-nozzle printers require that the
`use_ams` command parameter be configured strictly to `false`. Failing to override this parameter
causes the printer's execution processor to reject the print task with error `07FF_8012`.

### `is_external_spool_safety_valid_flat`

```rust
fn is_external_spool_safety_valid_flat(is_single_nozzle: bool, ams_mapping: &[i32]) -> bool
```

Flat-array equivalent of `is_external_spool_safety_valid`, for callers using `PrintJobConfig::with_ams()` (flat `Vec<i32>`) rather than `with_ams_mapping2()`.

### `clean_stale_tray_data`

```rust
fn clean_stale_tray_data(tray: &mut crate::types::AmsTray, ams_id: u8)
```

**Types:** [`AmsTray`](../types/telemetry/ams/index.md#amstray)

Explicitly sanitizes and nullifies telemetry fields when a physical slot becomes empty.

**Incremental Telemetry Update Slot Cleansing Rules [REF-AMS-DECODE]:**
To save network bandwidth, the printer's incremental telemetry pushes omit configuration
parameters (like `tray_type` or `tray_color`) when a spool is extracted. Without active
cleanup on the client side, standard parsers would preserve the material properties of the
previously loaded spool indefinitely.

This routine inspects the tray's state — 9 (`AMS_TRAY_STATE_EMPTY`) meaning Empty/Absent and
10 (`AMS_TRAY_STATE_SPOOL_NOT_FED`) meaning a spool is physically present but not yet fed to
the extruder, both treated as absent-equivalent for stale-data cleansing (verified
against pybambu/Bambuddy — see `AMS_TRAY_STATE_SPOOL_NOT_FED`'s doc comment) — and clears all
stale config keys if either applies. Treats an explicit empty `tray_type` string as a
clearing signal too — but an *absent* `tray_type` (the common incremental-update case,
e.g. a `state: 11` update that simply doesn't repeat `tray_type`) is not, by itself, a
clearing signal. Confirmed against `reference/05_materials_ams.md`'s
Bambuddy cross-check (`on_ams_change`'s `loaded = cur_state == 11 or (cur_state not in
(9, 10) and cur_type.strip())`): state 11 is unconditionally treated as loaded regardless
of whether `tray_type` was repeated in that update, so clearing on absence alone would
wipe a currently-printing tray's material data.

`ams_id` gates the state heuristic: on AMS-HT units (`ams_id` 128-135), a partial
power-on frame reports its *loaded* tray as state 9 — the opposite of its meaning on a
standard 4-slot AMS — and its state field is firmware-variant, so neither state 9 nor
state 10 is treated as a clearing signal for HT units. Independently corroborated by
Bambuddy's incremental-merge handler, which skips the same heuristic for `ams_id >= 128`
after a live H2D Pro wiped an HT spool on every power-on (their issue #2594); the
exception is recorded in `reference/05_materials_ams.md`, which also explains why
`AMS_TRAY_STATE_POWER_OFF` (0) is deliberately *not* gated the same way.

A tray whose update carries **no `state` field at all** is treated as absent only when it
also carries no filament metadata. Some firmware reports a fully populated tray without a
`state` key, and an omitted field is not a report of emptiness — see the inline note on the
`has_filament_metadata` check below.

### `evaluate_spool_presence`

```rust
fn evaluate_spool_presence(tray_exist_bits: &str, ams_id: u8, tray_id: u8) -> Option<bool>
```

Evaluates if a physical spool is present in a specific standard AMS slot.

Standard AMS units contain up to 4 slots. The physical presence is tracked via
a hexadecimal bitmask string (`tray_exist_bits`).

**The mask is applied unconditionally [REF-AMS-DECODE]:** a `tray_exist_bits` of `0`
means every slot is empty, whatever `power_on_flag` says. BambuStudio does the same and
reads `power_on_flag` only as the user's "read RFID on startup" option, so a shutdown
packet with a zero mask is not special-cased here.

**AMS-HT units (IDs 128-135) do participate in `tray_exist_bits`, at a fixed offset**
— BambuStudio's `DevAms::GetTrayId` (`DevFilaSystem.cpp`, `GetTrayId`'s N3S
branch) computes the bit index as `16 + (ams_id - 128) + slot_id`, confirmed independently
in OrcaSlicer with an equivalent formula. This reopens and reverses the earlier "AMS-HT
doesn't participate" conclusion, which was based on an incomplete read of BambuStudio's
source.

### `resolve_global_tray_id`

```rust
fn resolve_global_tray_id(ams_id: u8, tray_id: u8) -> Option<u8>
```

Computes the unique global channel identifier for a given expansion unit and local tray.

Returns `None` if `ams_id` falls outside all valid ranges (standard 0–3, the
A2L-attached AMS Lite's normalized 6, the AMS 3H's 32, the AMS 3P's 33, AMS-HT 128–135,
external 254–255) or if `tray_id` is past the unit's slots (`>= 4` on a four-slot path, `>= 9`
on the AMS 3H, `>= 7` on the AMS 3P).

The physical mapping aligns as:
* **Standard AMS Slots**: Sized in blocks of 4 per expansion unit: `(ams_id * 4) + tray_id`.
* **AMS Lite on an A2L**: the normalized id 6 through the same formula, giving global ids
  24–27. Its raw wire id 16 is rejected here — run it through [`normalize_ams_unit_id`](#normalize-ams-unit-id)
  first (`.claude/rules/ams-lite-on-a2l-unit-id.md`).
* **AMS 3H** (unit 32): nine slots, global ids `28 + tray_id`, i.e. 28–36. BambuStudio keys
  this on the unit type; this keys on the id.
* **AMS 3P** (unit 33): seven slots, global ids `37 + tray_id`, i.e. 37–43 (BambuStudio's
  `ZMULTI_B` branch of `DevAms::GetTrayId`).
* **AMS-HT Units**: Single-slot systems where the channel ID equals the bus `ams_id` directly.
* **Virtual Spools**: Channels mapped to the external spool holder (ID 254 or 255).

AMS-HT is single-slot, so its only valid `tray_id` is `0`; a non-zero one is rejected
rather than silently ignored. Without that check this function and its sibling
[`evaluate_spool_presence`](parser/index.md#evaluate-spool-presence) disagreed on the same `(ams_id, tray_id)` pair — an
AMS-HT id paired with a bad `tray_id` (from a mis-decoded `tray_now`, say) got a
silently-accepted `Some(ams_id)` here but `None` there, masking the caller bug the
sibling catches. [`normalize_ams_unit_id`](#normalize-ams-unit-id)'s doc comment requires the two to agree.

### `resolve_global_tray_id_for`

```rust
fn resolve_global_tray_id_for(quirks: &crate::quirks::ModelQuirks, ams_id: u8, tray_id: u8) -> Option<u8>
```

**Types:** [`ModelQuirks`](../quirks/index.md#modelquirks)

Resolves a global tray id as [`resolve_global_tray_id`](parser/index.md#resolve-global-tray-id) does, but accepts the external inputs `quirks` reports.

On a rack with no fixed hotend, `247..=253` (H3C) or `249..=253` (P3C) are external inputs
too, and resolve to the id itself as `254`/`255` do. Every other address resolves exactly as in
the model-free function.

### `resolve_printing_global_id`

```rust
fn resolve_printing_global_id(tray_now: u8, active_extruder: Option<u8>, ams_extruder_map: &[u8]) -> Option<u8>
```

Resolves the currently printing tray's global ID via `tray_now` + an `ams_extruder_map`
inversion, accounting for IDEX map translations.

**Multi-AMS Local Index Resolution [REF-AMS-DECODE]:**
Multi-extruder platforms (such as the H2D series) emit local slot indexes (0 to 3) inside
their `tray_now` telemetry parameter. To resolve this back to a global index, the client must
inspect the active extruder carriage and correlate it against the `ams_extruder_map` matrix.

This is the *fallback* path — prefer
`crate::client::Telemetry::printing_tray_global_id`, which decodes
`ExtruderInfo::current_ams_slot()` (`snow`) directly and needs no `ams_extruder_map` at all.
This function remains unwired in the crate's own client code: `ams_extruder_map`'s
construction from real wire data is itself an unresolved, unconfirmed design question
(no field in this crate's telemetry types currently sources it), and the map can be
genuinely ambiguous (N AMS units per extruder) in ways a flat `&[u8]` array can't express —
a caller with its own confirmed `ams_extruder_map` source may still use this directly.

Map entries may be wire ids: each is passed through [`normalize_ams_unit_id`](#normalize-ams-unit-id), so an
A2L-attached AMS Lite resolves under either its physical 16 or its normalized 6 (#344).

### `slot_label`

```rust
fn slot_label(ams_id: u8, slot_id: u8, extruder_count: u8) -> Option<String>
```

BambuStudio's short label for a slot or external spool, such as `"A1"`, `"HT-A"` or `"Ext-R"`.

Transcribed from BambuStudio's `GUI_App::transition_tridid` (`src/slic3r/GUI/GUI_App.cpp`),
applied to the global tray id [`resolve_global_tray_id`](parser/index.md#resolve-global-tray-id) returns:

- a standard unit's slot is the unit's letter (`A` for id 0) and the 1-based slot, `A1`…`D4`
- an A2L's AMS Lite is `Q1`…`Q4`; `ams_id` may be its physical 16 or its normalized 6
- an AMS-HT is `HT-A`…`HT-H`, lettered from id 128
- an AMS 3H or AMS 3P slot has no label here: `None`
- an external spool is `Ext`, or `Ext-R` (255) and `Ext-L` (254) when `extruder_count` is 2

These are the labels BambuStudio's print, mapping and sync dialogs show, which pass this same
tray id. Its device page instead passes `ams_id * 4 + slot` for every unit, which labels an
AMS-HT plain `A` and collides with standard unit 0; that route is deliberately not
reproduced. For a unit's own name see `crate::types::AmsUnit::display_name`.

`extruder_count` is the printer's, as
`ExtruderCollection::extruder_count`
reports it. `None` when `(ams_id, slot_id)` addresses no slot, as for
[`resolve_global_tray_id`](parser/index.md#resolve-global-tray-id).

