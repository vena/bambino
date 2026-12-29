*[bambino](../../../index.md) / [quirks](../../index.md) / [models](../index.md) / [h3](index.md)*

---

# Module `h3`

# H3 Series (H3C) Quirks

The H3C is a CoreXY tool changer with a nine-dock hotend rack and no fixed hotend, so every
hotend is a rack position (ids `16..=24`, [`ModelQuirks::rack_nozzle_ids`](../../index.md#modelquirks)). Its facts come
from BambuStudio's `resources/printers/N10.json` and its `Bambu Lab H3C 0.4 nozzle.json`
machine profile, plus ha-bambulab's `MOCK-H3C.json` capture. Bambu Lab's H3C spec sheet
confirms the build volume, temperature ceilings and tool count; see `MODEL_MATRIX.csv`.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`H3C_BED_TEMP_MAX`](#h3c-bed-temp-max) | const | H3C bed temperature ceiling (°C), `bed_temp_range` in BambuStudio's `N10.json`. |
| [`H3C_CHAMBER_TEMP_MAX`](#h3c-chamber-temp-max) | const | H3C chamber heater ceiling (°C), `support_chamber_temp_edit_range` in BambuStudio's `N10.json`. |
| [`H3C_MIN_REMOTE_DRY_FIRMWARE`](#h3c-min-remote-dry-firmware) | const | Minimum firmware Bambu Lab states for remote AMS drying, and drying while printing, on the H3C. |
| [`H3C_NOZZLE_TEMP_MAX`](#h3c-nozzle-temp-max) | const | H3C nozzle temperature ceiling (°C), `nozzle_temp_range` in BambuStudio's `N10.json`. |
| [`H3C_RACK_DOCKS`](#h3c-rack-docks) | const | Rack docks on the H3C, `default_nozzle_count` in BambuStudio's `N10.json`. |
| [`H3C_X_MAX`](#h3c-x-max) | const | H3C build volume X (mm), `printable_area` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`. |
| [`H3C_Y_MAX`](#h3c-y-max) | const | H3C build volume Y (mm), `printable_area` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`. |
| [`H3C_Z_MAX`](#h3c-z-max) | const | H3C build volume Z (mm), `printable_height` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`. |

## Constants

### `H3C_BED_TEMP_MAX`
```rust
const H3C_BED_TEMP_MAX: u16 = 120u16;
```

H3C bed temperature ceiling (°C), `bed_temp_range` in BambuStudio's `N10.json`.

### `H3C_CHAMBER_TEMP_MAX`
```rust
const H3C_CHAMBER_TEMP_MAX: u16 = 65u16;
```

H3C chamber heater ceiling (°C), `support_chamber_temp_edit_range` in BambuStudio's `N10.json`.

### `H3C_MIN_REMOTE_DRY_FIRMWARE`
```rust
const H3C_MIN_REMOTE_DRY_FIRMWARE: &str;
```

Minimum firmware Bambu Lab states for remote AMS drying, and drying while printing, on the H3C.

Bambu Lab's *Filament drying guide for AMS 2 Pro and AMS HT*
(<https://wiki.bambulab.com/en/ams-2-pro/manual/drying-function>, updated 2026-12-28) gives
`01.01.03.00` in both of its lists. The H3C release notes for that version
(<https://wiki.bambulab.com/en/h3c/manual/firmware-release-history>, undated) announce drying for
auxiliary AMS units on PrintTool 1. Neither says whether the built-in AMS 3H dried remotely
before it. A reported `fun2` bit 5 overrides this for idle drying, and `MOCK-H3C.json` has it set.

### `H3C_NOZZLE_TEMP_MAX`
```rust
const H3C_NOZZLE_TEMP_MAX: u16 = 350u16;
```

H3C nozzle temperature ceiling (°C), `nozzle_temp_range` in BambuStudio's `N10.json`.

### `H3C_RACK_DOCKS`
```rust
const H3C_RACK_DOCKS: u8 = 9u8;
```

Rack docks on the H3C, `default_nozzle_count` in BambuStudio's `N10.json`.

### `H3C_X_MAX`
```rust
const H3C_X_MAX: f32 = 330f32;
```

H3C build volume X (mm), `printable_area` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`.

### `H3C_Y_MAX`
```rust
const H3C_Y_MAX: f32 = 320f32;
```

H3C build volume Y (mm), `printable_area` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`.

### `H3C_Z_MAX`
```rust
const H3C_Z_MAX: f32 = 325f32;
```

H3C build volume Z (mm), `printable_height` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`.

