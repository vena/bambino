*[bambino](../../index.md) / [ams](../index.md) / [auto_map](index.md)*

---

# Module `auto_map`

# Deriving an AMS mapping from a plate's filaments and the loaded trays

A port of BambuStudio's automatic AMS mapping: `DevMappingUtil::ams_filament_mapping`
(`DeviceCore/DevMapping.cpp`) as `SelectMachineDialog::do_ams_mapping` (`SelectMachine.cpp`)
calls it with `use_ams = true`. It is what a consumer that doesn't ask the user for a
mapping needs; see `reference/05_materials_ams.md`, "Choosing a Mapping When the User Is Not
Asked".

[`derive_ams_mapping`](#derive-ams-mapping) takes the plate's filaments (from
[`ProjectRead::plate_filaments`](../../ftps/project/index.md), or built by the caller)
and the cached AMS telemetry, and does no I/O. Its [`AmsMappingResult`](#amsmappingresult) holds the
`ams_mapping2` array [`PrintJobConfig::with_ams_mapping2`](../../mqtt/index.md)
takes and, per filament, which tray it matched, so a consumer can say "filament 3 has no
loaded match" instead of printing wrong.

# The match

For each filament and each loaded tray BambuStudio computes a distance, and picks the
lowest. A tray of a different material is never picked (`type` is a hard condition). For the
same material the distance is the colour distance (0 to 1000, CIELAB ΔE76 combined with the
alpha difference; see [`color_distance`](#color-distance)), plus 2000 for a tray that reports a colour list or
a colour type (`kMultiColorPenalty`, `DevMapping.cpp`, as `e0cb39dc` changed it), plus 0 when the preset (`setting_id`) matches, 10000
when only the filament class (`filament_id`, the file's `tray_info_idx` against the tray's)
matches, and 20000 otherwise. So preset beats class beats colour.

**A file's filament has no `setting_id`**, only the `tray_info_idx` that BambuStudio calls
`filament_id`, so for a file the preset branch never fires and a match is class, then colour.
The code keeps the branch because the internal filament record carries a `setting_id`; the
public entry point leaves it empty.

The selection is greedy: one round per filament, each picking the lowest-distance pair among
the filaments not yet mapped and the trays not yet used. A used tray can be picked again
only at distance under 0.0001, or, when no unused tray matched any remaining filament, at
any distance (BambuStudio's "retry to mapping to used tray"), so two filaments of one
material share a single loaded tray rather than going unmapped. A tie prefers an exact
`filament_id` match, then the tray with less filament left among exact matches
(`_prefer_tray_by_remain`).

# Differences from BambuStudio

- **Retry order.** BambuStudio tries the used-tray retry for a filament as soon as that
  filament finds nothing unused, before later filaments are looked at. This port finishes the
  unused-tray pass over every remaining filament first, which is what its comments describe.
- **Empty ids never tie-break.** BambuStudio's tie-break compares `filament_id` strings with
  `==`, so two empty ids count as an exact match. Here an exact match needs a non-empty id,
  as the class offset already does.
- **A loaded tray** is one [`AmsTray::is_loaded`](../../types/telemetry/ams/index.md#amstray) accepts and that names a material, since the
  cache holds stale fields for an emptied tray (BambuStudio blanks the type itself).
- **Single-nozzle printers ignore a unit's extruder binding.** BambuStudio filters units by
  binding on every printer; the binding only means something with two extruders.
- **Filament Track Switch before `aux`.** For a unit reporting `0xE` ("not fixed"),
  BambuStudio uses both extruders only when a Filament Track Switch is installed
  (`print.aux` bit 29) and the unit's `bind_switch_in` is a valid inlet, and none otherwise
  (`ParseAmsInfo`, `DevFilaSystem.cpp`). bambino does the same once it has seen `aux`
  ([`MappingNozzles::Dual`](#mappingnozzles)'s `filament_switch`). Before that, it checks the inlet alone.

# Printers with two extruders

Filaments are split by the file's `filament_maps` (`1` left/deputy, `2` right/main) and each
side is matched on its own against the AMS units bound to that extruder, plus that side's
external spool only when no unit is bound to it. A filament with no usable `filament_maps`
value is left unmatched. A unit reachable from both extruders (a Filament Track Switch)
is a candidate on both sides, and, as in BambuStudio, the two sides don't see each other's
picks. On a single-nozzle printer the external spool is never a candidate.

# Printers with a hotend rack (H3C, P3C)

A directly connected rack ([`MappingNozzles::DirectRack`](#mappingnozzles)) takes a separate path, BambuStudio's
`_run_hotend_rack_color_mapping`: each filament independently picks the closest slot a rack
hotend reaches, slots may be shared, and `filament_maps` is ignored. It needs the printer's
`device.nozzle` telemetry to know which slots each hotend reaches; the `rack` submodule's doc
has the rules. **This path is single-source (BambuStudio only) and unverified on hardware.**
The H2C's rack has a fixed hotend and maps as [`MappingNozzles::Dual`](#mappingnozzles).

# Using the result

A filament with no match is [`AmsMapping2Entry::UNMAPPED`](../mapping/index.md#amsmapping2entry) in the array. Pass the whole result
to [`PrintJobConfig::with_ams_mapping_result`](../../mqtt/index.md):
[`start_print`](../../client/index.md#printerclient) then **refuses a job with any
unmatched filament**, and a mapping with nothing mapped, publishing nothing. There is no
override, as in BambuStudio, whose send refuses a mapping that doesn't place every filament on a
tray the printer reports (`DevMappingUtil::is_valid_mapping_result`, `DevMapping.cpp`;
`s_is_ams_mapping_result_valid`, `SelectMachine.cpp`). A caller that wants to go ahead
anyway reports the unmatched filaments, asks the user for a mapping of their own and sends it
with [`with_ams_mapping2`](../../mqtt/index.md), or chooses the
external spool with [`external_spool`](../../mqtt/index.md).

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`AmsMappingResult`](#amsmappingresult) | struct | The mapping [`derive_ams_mapping`](#derive-ams-mapping) found and what each filament matched. |
| [`FilamentMatch`](#filamentmatch) | struct | Where one filament landed. |
| [`RackMapping`](#rackmapping) | struct | What the rack path of the mapping reads: the rack's size and the hotends' telemetry. |
| [`MappingNozzles`](#mappingnozzles) | enum | How a printer's hotends are arranged, as the automatic mapping needs to know it. |
| [`color_distance`](#color-distance) | fn | BambuStudio's `GUI::calc_color_distance`: CIELAB ΔE76 combined with the alpha difference, clamped to `0..=1000`. |
| [`derive_ams_mapping`](#derive-ams-mapping) | fn | Derives an `ams_mapping2` for `filaments` from the AMS telemetry in `ams` and the external spools in `external_spools`. |

## Types

### `AmsMappingResult`

```rust
struct AmsMappingResult {
    pub matches: Vec<FilamentMatch>,
    // [REDACTED: Private Fields]
}
```

The mapping [`derive_ams_mapping`](#derive-ams-mapping) found and what each filament matched.

#### Fields

- **`matches`**: `Vec<FilamentMatch>`

  One record per filament given, in the order given.

#### Implementations

- <span id="amsmappingresult-mapping2"></span>`fn mapping2(&self) -> &[AmsMapping2Entry]` — [`AmsMapping2Entry`](../mapping/index.md#amsmapping2entry)

  The `ams_mapping2` array, for display or serialising.

  To send it, pass the whole result to
  [`PrintJobConfig::with_ams_mapping_result`](../../mqtt/index.md).

- <span id="amsmappingresult-unmatched"></span>`fn unmatched(&self) -> impl Iterator<Item = &FilamentMatch>` — [`FilamentMatch`](#filamentmatch)

  The filaments nothing loaded matched.

  [`start_print`](../../client/index.md#printerclient) refuses a job built with
  [`with_ams_mapping_result`](../../mqtt/index.md) while
  this is non-empty, with no override: see the module doc's "Using the result". Report
  them, or ask the user for a mapping of their own.

- <span id="amsmappingresult-is-complete"></span>`fn is_complete(&self) -> bool`

  Whether every filament matched a tray.

#### Trait Implementations

##### `impl Clone for AmsMappingResult`

- <span id="amsmappingresult-clone"></span>`fn clone(&self) -> AmsMappingResult` — [`AmsMappingResult`](#amsmappingresult)

##### `impl Debug for AmsMappingResult`

- <span id="amsmappingresult-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for AmsMappingResult`

- <span id="amsmappingresult-partialeq-eq"></span>`fn eq(&self, other: &AmsMappingResult) -> bool` — [`AmsMappingResult`](#amsmappingresult)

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

  The project filament index, 1-based, as [`PlateFilament::id`](../../ftps/project/slice_info/index.md#platefilament).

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

- <span id="filamentmatch-clone"></span>`fn clone(&self) -> FilamentMatch` — [`FilamentMatch`](#filamentmatch)

##### `impl Copy for FilamentMatch`

##### `impl Debug for FilamentMatch`

- <span id="filamentmatch-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for FilamentMatch`

- <span id="filamentmatch-partialeq-eq"></span>`fn eq(&self, other: &FilamentMatch) -> bool` — [`FilamentMatch`](#filamentmatch)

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
  [`MappingNozzles::for_model`](#mappingnozzles).

#### Trait Implementations

##### `impl Clone for RackMapping<'a>`

- <span id="rackmapping-clone"></span>`fn clone(&self) -> RackMapping<'a>` — [`RackMapping`](#rackmapping)

##### `impl Copy for RackMapping<'a>`

##### `impl Debug for RackMapping<'a>`

- <span id="rackmapping-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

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

Build it with [`MappingNozzles::for_model`](#mappingnozzles).

#### Variants

- **`Single`**

  One nozzle: every unit is a candidate and the external spool never is.

- **`Dual`**

  Two extruders: filaments are split by `filament_maps` and units by their extruder binding.

- **`DirectRack`**

  A directly connected hotend rack (H3C, P3C): each hotend reaches its own slots.

#### Implementations

- <span id="mappingnozzles-for-model"></span>`fn for_model(layout: NozzleLayout, nozzles: Option<&'a NozzleCollection>, filament_switch: Option<bool>) -> Self` — [`NozzleLayout`](../../quirks/index.md#nozzlelayout), [`NozzleCollection`](../../types/telemetry/device/index.md#nozzlecollection)

  The arrangement for a model's `layout` and its cached `device.nozzle` and Filament Track Switch telemetry.

  A rack with no fixed hotend is [`DirectRack`](#mappingnozzles), BambuStudio's
  `DevNozzleRack::IsDirectConnectedRack`; the H2C's rack keeps its fixed hotend and maps as
  [`Dual`](#mappingnozzles). `nozzles` is read only for a direct rack, and `filament_switch`
  only for [`Dual`](#mappingnozzles).

#### Trait Implementations

##### `impl Clone for MappingNozzles<'a>`

- <span id="mappingnozzles-clone"></span>`fn clone(&self) -> MappingNozzles<'a>` — [`MappingNozzles`](#mappingnozzles)

##### `impl Copy for MappingNozzles<'a>`

##### `impl Debug for MappingNozzles<'a>`

- <span id="mappingnozzles-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`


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

**Types:** [`PlateFilaments`](../../ftps/project/index.md#platefilaments), [`AmsStatusReport`](../../types/telemetry/ams/index.md#amsstatusreport), [`VirtualTray`](../../types/telemetry/ams/index.md#virtualtray), [`MappingNozzles`](#mappingnozzles), [`AmsMappingResult`](#amsmappingresult)

Derives an `ams_mapping2` for `filaments` from the AMS telemetry in `ams` and the external spools in `external_spools`.

`ams` is `Telemetry::ams` and `external_spools` is
`vir_slot` (empty on a single-nozzle printer, which
never maps to its external spool). `nozzles` is the printer's arrangement, from
[`MappingNozzles::for_model`](#mappingnozzles). `None` for `ams`, or no loaded tray, leaves every filament
unmatched; it is not an error.

Prefer [`PrinterClient::derive_ams_mapping`](../../client/index.md#printerclient),
which supplies all four. See the module doc for the match and where it differs from
BambuStudio. A filament whose `id` is 0 or above 32 (BambuStudio's project limit) is left
unmatched and out of the array.

