*[bambino](../../index.md) / [types](../index.md) / [drying](index.md)*

---

# Module `drying`

# Filament Drying Presets

Static per-material drying parameters, as the printer's own drying screen uses them.

A drying cycle takes a free-form `filament` string and a `temp`, leaving a consumer to
source both. This module is the vendor's own answer: one entry
per naked material type, each carrying the temperature, duration and cooling temperature
BambuStudio fills in when that material is picked.

**This is not the filament-*preset* list.** `tray_info_idx`/`setting_id` name brands and
variants (`"Bambu PLA Basic"`); these are the base material types behind them, one per
`fdm_filament_<type>.json` profile in BambuStudio's own resource tree.

All values transcribed from `resources/profiles/BBL/filament/fdm_filament_*.json` at
BambuStudio, read directly rather than from a secondary account of them. bambuddy
corroborates the idle column independently (`DEFAULT_DRYING_PRESETS`,
`print_scheduler.py`) and selects the per-unit column the same way
(`temp_key = module_type if module_type in ("n3f", "n3s") else "n3f"`).

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`GenericFilament`](#genericfilament) | struct | The generic filament preset BambuStudio writes to a tray for a material. |
| [`DryingMaterial`](#dryingmaterial) | enum | A base filament material with vendor-published drying parameters. |
| [`DEFAULT_COMMAND_COOLING_TEMP`](#default-command-cooling-temp) | const | Fallback `cooling_temp` BambuStudio sends when a tray's filament has no drying preset (`AMSDryControl.cpp`, `int cooling_temp = 50;`). |

## Types

### `GenericFilament`

```rust
struct GenericFilament {
    pub preset: &'static str,
    pub material: &'static str,
    pub nozzle_temp_min: u32,
    pub nozzle_temp_max: u32,
}
```

The generic filament preset BambuStudio writes to a tray for a material.

Returned by [`DryingMaterial::generic_filament`](#dryingmaterial). It carries what `ams_filament_setting`
needs to describe a tray whose filament is a plain material rather than a branded one.

**No `setting_id`, deliberately.** BambuStudio's "Generic X @BBL ..." profiles carry a
model- and nozzle-specific `setting_id` (Generic PLA is `GFSL99_04` for "@BBL A1",
`GFSL99_10` for "@BBL P1P" and `GFSL99_05` for "@BBL A1 0.2 nozzle"), which would need a
per-model, per-nozzle table that changes every Studio release. The firmware accepts the key's
absence (see [`TrayFilamentDetails::setting_id`](../../mqtt/commands/index.md)),
so [`spec`](#genericfilament) plus default details omits it.

The preset code and nozzle window do **not** vary by model or nozzle: the machine-specific
profiles inherit them unchanged from the `Generic X @base` profile.

#### Fields

- **`preset`**: `&'static str`

  Short-format preset code (`tray_info_idx`), e.g. `"GFL99"`.

- **`material`**: `&'static str`

  Material string (`tray_type`), e.g. `"PLA"`.

- **`nozzle_temp_min`**: `u32`

  Minimum nozzle temperature, °C.

- **`nozzle_temp_max`**: `u32`

  Maximum nozzle temperature, °C.

#### Implementations

- <span id="genericfilament-spec"></span>`const fn spec(&self) -> FilamentSpec<'static>` — [`FilamentSpec`](../../mqtt/commands/ams/index.md#filamentspec)

  The [`FilamentSpec`](../../mqtt/commands/ams/index.md#filamentspec) that `PrinterClient::set_tray_filament` takes for this preset.

#### Trait Implementations

##### `impl Clone for GenericFilament`

- <span id="genericfilament-clone"></span>`fn clone(&self) -> GenericFilament` — [`GenericFilament`](#genericfilament)

##### `impl Copy for GenericFilament`

##### `impl Debug for GenericFilament`

- <span id="genericfilament-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for GenericFilament`

##### `impl PartialEq for GenericFilament`

- <span id="genericfilament-partialeq-eq"></span>`fn eq(&self, other: &GenericFilament) -> bool` — [`GenericFilament`](#genericfilament)

### `DryingMaterial`

```rust
enum DryingMaterial {
    Pla,
    Petg,
    Pctg,
    Abs,
    Asa,
    Hips,
    Pc,
    Pa,
    Pva,
    Bvoh,
    Tpu,
    Pp,
    Pe,
    Pha,
    Eva,
    Ppa,
    Pps,
}
```

A base filament material with vendor-published drying parameters.

Each material's profile stores temperature and time as an 8-element array: AMS 2 Pro and
AMS-HT idle, then the same two printing, then AMS 3H idle and printing, then AMS 3P idle and
printing (`AMS_DRY_IDX_*` in BambuStudio's `DevUtilBackend.cpp`). Softening and
heat-distortion temperatures are one value per unit. Lookups take an [`AmsUnitModel`](../telemetry/ams/index.md#amsunitmodel), plus a
`printing` flag where the value differs.

**A convenience layer, not a replacement for the `&str` parameter.** The wire `dry_filament`
field is free-form — BambuStudio sends the tray's own `filament_type` string — so
`DryingCycle::filament` keeps taking an arbitrary
`&str` and this enum stays open at the edges via
[`from_filament_type`](#dryingmaterial) returning `None`.

#### Variants

- **`Pla`**

  Polylactic acid.

- **`Petg`**

  Polyethylene terephthalate glycol. Profile `fdm_filament_pet.json`.

- **`Pctg`**

  Copolyester (PCTG).

- **`Abs`**

  Acrylonitrile butadiene styrene.

- **`Asa`**

  Acrylonitrile styrene acrylate.

- **`Hips`**

  High-impact polystyrene.

- **`Pc`**

  Polycarbonate.

- **`Pa`**

  Polyamide (nylon).

- **`Pva`**

  Polyvinyl alcohol (support material).

- **`Bvoh`**

  Butenediol vinyl alcohol copolymer (support material).

- **`Tpu`**

  Thermoplastic polyurethane.

- **`Pp`**

  Polypropylene.

- **`Pe`**

  Polyethylene.

- **`Pha`**

  Polyhydroxyalkanoate.

- **`Eva`**

  Ethylene-vinyl acetate.

- **`Ppa`**

  Polyphthalamide. Profile `fdm_filament_ppa.json`; sold as PPA-CF.

- **`Pps`**

  Polyphenylene sulfide.

#### Implementations

- <span id="dryingmaterial-all"></span>`fn all() -> &'static [DryingMaterial]` — [`DryingMaterial`](#dryingmaterial)

  Every material in this table.

- <span id="dryingmaterial-from-filament-type"></span>`fn from_filament_type(filament_type: &str) -> Option<Self>`

  Matches a wire `filament_type` string to a material, case-insensitively.

  The base material is the leading run of ASCII letters, so composite and variant
  spellings resolve to the profile they inherit from: `"PA-CF"`, `"PAHT-CF"` and `"PA6-GF"`
  to [`Pa`](#dryingmaterial) (BambuStudio's composite presets inherit the base
  `fdm_filament_pa.json`), `"PLA+"` and `"PLA Silk"` to [`Pla`](#dryingmaterial), `"PETG HF"` to
  [`Petg`](#dryingmaterial). `None` for anything unrecognized, which is the case the free-form
  `&str` parameter on `DryingCycle::filament` exists to serve.

- <span id="dryingmaterial-wire-name"></span>`fn wire_name(self) -> &'static str`

  The canonical material name, as it appears in a wire `filament_type` field.

- <span id="dryingmaterial-default-temp"></span>`fn default_temp(self, unit: AmsUnitModel, printing: bool) -> Option<u32>` — [`AmsUnitModel`](../telemetry/ams/index.md#amsunitmodel)

  Vendor default drying temperature in °C for this material on this unit.

  `printing` selects the while-printing column, which exists because the AMS sits in the
  print's thermal envelope. `None` for a unit BambuStudio publishes no values for.
  [`Ams3H`](../telemetry/ams/index.md#amsunitmodel) reads the AMS 3H columns, and
  [`Ams3P`](../telemetry/ams/index.md#amsunitmodel) those of the optional `ht` module that dries an AMS 3P's
  spools. Values here don't mean a unit can dry: see
  [`AmsUnit::supports_drying`](../telemetry/index.md).

  **This is a starting value, not a bound.** It falls inside
  [`AmsUnitModel::dry_temp_range`](../telemetry/ams/index.md#amsunitmodel) wherever the unit has one, but the range is the hardware
  limit and this is the vendor's recommendation within it. The AMS 3P has no range of its
  own; its values fall inside the `ht` module's 45 to 75 °C.

  **Capped at [`heat_distortion_temp`](#dryingmaterial) in both columns.**
  BambuStudio disables Start whenever the temperature exceeds the heat-distortion
  temperature and a tray is loaded, idle or printing (`AMSDryControl.cpp`), yet some raw
  profile values break that rule (TPU idle on every unit, PVA idle on the AMS-HT and
  AMS 3H). The value returned is the one BambuStudio would let a loaded tray start with. It
  also caps the printing column at the softening temperature
  (`min(printing_temp, softening_temp, heat_distortion_temp)`, `AMSDryControl.cpp`);
  no published printing value exceeds [`softening_temp`](#dryingmaterial), so that
  cap changes nothing today. The idle column is not capped at softening: PETG's idle 65 °C
  on the AMS 2 Pro exceeds its 60 °C softening temperature.

- <span id="dryingmaterial-default-duration-hours"></span>`fn default_duration_hours(self, unit: AmsUnitModel, printing: bool) -> Option<u32>` — [`AmsUnitModel`](../telemetry/ams/index.md#amsunitmodel)

  Vendor default drying duration in whole hours for this material on this unit.

  `None` for a unit BambuStudio publishes no values for, as
  [`default_temp`](#dryingmaterial) does.

- <span id="dryingmaterial-softening-temp"></span>`fn softening_temp(self, unit: AmsUnitModel) -> Option<u32>` — [`AmsUnitModel`](../telemetry/ams/index.md#amsunitmodel)

  Temperature (°C) at which this material begins to soften, as published for this unit
  (`filament_dev_drying_softening_temperature`).

  Several materials publish a higher value for the AMS 3H and AMS 3P than for the AMS 2 Pro
  and AMS-HT. `None` for a unit BambuStudio publishes no values for.

  **Also what a drying cycle sends as its wire `cooling_temp`** — not the profile's
  similarly named `filament_dev_drying_cooling_temperature`. BambuStudio parses that second
  field (`DevUtilBackend.cpp`) but never sends it: the drying command is built from
  the softening temperature (`AMSDryControl.cpp`). See [`DEFAULT_COMMAND_COOLING_TEMP`](#default-command-cooling-temp)
  for what BambuStudio sends when a tray's filament resolves to no preset at all.

- <span id="dryingmaterial-heat-distortion-temp"></span>`fn heat_distortion_temp(self, unit: AmsUnitModel) -> Option<u32>` — [`AmsUnitModel`](../telemetry/ams/index.md#amsunitmodel)

  Heat-distortion temperature (°C) as published for this unit
  (`filament_dev_ams_drying_heat_distortion_temperature`).

  `None` for a unit BambuStudio publishes no values for.
  [`Pe`](#dryingmaterial) and [`Pha`](#dryingmaterial) publish no value of their own and inherit 45 °C
  from `fdm_filament_common.json`; BambuStudio reads the merged parent+child config
  (`PresetBundle.cpp`). BambuStudio refuses to start a cycle above this on a
  loaded tray (`AMSDryControl.cpp`), and it is one of the three inputs to the
  cap [`default_temp`](#dryingmaterial) applies
  (`min(printing_temp, softening_temp, heat_distortion_temp)`, `AMSDryControl.cpp`).

- <span id="dryingmaterial-fully-dryable-by"></span>`fn fully_dryable_by(self, unit: AmsUnitModel) -> bool` — [`AmsUnitModel`](../telemetry/ams/index.md#amsunitmodel)

  Returns true if this unit can dry this material *completely*.

  A `false` here does not mean "don't dry it" — BambuStudio still permits the cycle and
  shows "This filament may not be completely dried" (`AMSDryControl.cpp`). It means
  the cycle will not fully remove the moisture. `false` too for a unit BambuStudio
  publishes no values for.

  [`Ams3H`](../telemetry/ams/index.md#amsunitmodel) answers for the unit's drying zones, and
  [`Ams3P`](../telemetry/ams/index.md#amsunitmodel) for the optional `ht` module that dries an AMS 3P's
  spools; neither says a particular unit or zone can dry, which
  [`AmsUnit::supports_drying`](../telemetry/index.md) does.

  Read from `filament_dev_ams_drying_ams_limitations`, whose values do **not** use the
  `DevAmsType` numbering the rest of this module does: in that field `"0"` is the AMS 2 Pro,
  `"1"` the AMS-HT, `"2"` the AMS 3H and `"3"` the AMS 3P (`s_ams_type_map`,
  `DevUtilBackend.cpp`), where `DevAmsType` makes them `3`, `4`, `6` and `7`. `["-1"]` means
  no unit qualifies.

  **A profile that omits the key inherits `["1", "2", "3"]` (all but the AMS 2 Pro)** from
  `fdm_filament_common.json`, which every material preset inherits; BambuStudio reads the
  merged parent+child config (`PresetBundle.cpp`, `DevUtilBackend.cpp`). That covers ABS,
  ASA, HIPS, PC and TPU. PA and PVA name `["1", "2"]`, so not the AMS 3P either. PPA and
  PPS name `["-1"]`.

- <span id="dryingmaterial-generic-filament"></span>`const fn generic_filament(self) -> GenericFilament` — [`GenericFilament`](#genericfilament)

  The generic filament preset BambuStudio writes to a tray of this material.

  Use `generic_filament().spec()` as the [`FilamentSpec`](../../mqtt/commands/ams/index.md#filamentspec) for `PrinterClient::set_tray_filament`
  instead of guessing a preset code. See [`GenericFilament`](#genericfilament) for why there is no `setting_id`.

  [`Ppa`](#dryingmaterial) resolves to "Generic PPA-CF" (`GFN97`, material `"PPA-CF"`), the only
  generic PPA profile BambuStudio ships.

#### Trait Implementations

##### `impl Clone for DryingMaterial`

- <span id="dryingmaterial-clone"></span>`fn clone(&self) -> DryingMaterial` — [`DryingMaterial`](#dryingmaterial)

##### `impl Copy for DryingMaterial`

##### `impl Debug for DryingMaterial`

- <span id="dryingmaterial-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for DryingMaterial`

- <span id="dryingmaterial-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for DryingMaterial`

##### `impl PartialEq for DryingMaterial`

- <span id="dryingmaterial-partialeq-eq"></span>`fn eq(&self, other: &DryingMaterial) -> bool` — [`DryingMaterial`](#dryingmaterial)

##### `impl ToString for DryingMaterial`

- <span id="dryingmaterial-tostring-to-string"></span>`fn to_string(&self) -> String`


---

## Constants

### `DEFAULT_COMMAND_COOLING_TEMP`
```rust
const DEFAULT_COMMAND_COOLING_TEMP: u32 = 50u32;
```

Fallback `cooling_temp` BambuStudio sends when a tray's filament has no drying preset
(`AMSDryControl.cpp`, `int cooling_temp = 50;`).

