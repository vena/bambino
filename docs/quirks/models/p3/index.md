*[bambino](../../../index.md) / [quirks](../../index.md) / [models](../index.md) / [p3](index.md)*

---

# Module `p3`

# P3 Series (P3C) Quirks

The P3C is a tool changer with a seven-dock hotend rack and no fixed hotend, so every hotend
is a rack position (ids `16..=22`, [`ModelQuirks::rack_nozzle_ids`](../../index.md#modelquirks)). Its facts come from
BambuStudio's `resources/printers/N11.json` (a copy of the H3C's `N10.json` with the
differences listed on `P3C`) and its `Bambu Lab P3C 0.4 nozzle.json` machine profile; see
`MODEL_MATRIX.csv`. bambuddy records the model from a P3C support-package capture (firmware
01.01.00.00), and ha-bambulab has synthetic support. Bambu Lab's P3C spec sheet confirms the
build volume, temperature ceilings, tool count and the lack of a chamber heater.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`P3C_BED_TEMP_MAX`](#p3c-bed-temp-max) | const | P3C bed temperature ceiling (°C), `bed_temp_range` in BambuStudio's `N11.json`. |
| [`P3C_MIN_REMOTE_DRY_FIRMWARE`](#p3c-min-remote-dry-firmware) | const | Minimum firmware Bambu Lab states for remote AMS drying, and drying while printing, on the P3C. |
| [`P3C_NOZZLE_TEMP_MAX`](#p3c-nozzle-temp-max) | const | P3C nozzle temperature ceiling (°C), `nozzle_temp_range` in BambuStudio's `N11.json`. |
| [`P3C_RACK_DOCKS`](#p3c-rack-docks) | const | Rack docks on the P3C, `default_nozzle_count` in BambuStudio's `N11.json`. |
| [`P3C_X_MAX`](#p3c-x-max) | const | P3C build volume X (mm), `printable_area` that `Bambu Lab P3C 0.4 nozzle.json` inherits from `fdm_bbl_3dp_001_common.json`. |
| [`P3C_Y_MAX`](#p3c-y-max) | const | P3C build volume Y (mm), `printable_area` that `Bambu Lab P3C 0.4 nozzle.json` inherits from `fdm_bbl_3dp_001_common.json`. |
| [`P3C_Z_MAX`](#p3c-z-max) | const | P3C build volume Z (mm), `printable_height` of BambuStudio's `Bambu Lab P3C 0.4 nozzle.json`. |

## Constants

### `P3C_BED_TEMP_MAX`
```rust
const P3C_BED_TEMP_MAX: u16 = 110u16;
```

P3C bed temperature ceiling (°C), `bed_temp_range` in BambuStudio's `N11.json`.

### `P3C_MIN_REMOTE_DRY_FIRMWARE`
```rust
const P3C_MIN_REMOTE_DRY_FIRMWARE: &str;
```

Minimum firmware Bambu Lab states for remote AMS drying, and drying while printing, on the P3C.

P3C `01.01.00.00` (2026-11-24, <https://wiki.bambulab.com/en/p3c/manual/firmware-release-history>)
adds the optional dryer module and drying in auxiliary AMS units. Bambu Lab's *Filament drying
guide for AMS 2 Pro and AMS HT*
(<https://wiki.bambulab.com/en/ams-2-pro/manual/drying-function>, updated 2026-12-28) gives the
same minimum in both of its lists. It is the oldest release listed but not the first firmware:
its notes describe upgrading from the factory version.

### `P3C_NOZZLE_TEMP_MAX`
```rust
const P3C_NOZZLE_TEMP_MAX: u16 = 300u16;
```

P3C nozzle temperature ceiling (°C), `nozzle_temp_range` in BambuStudio's `N11.json`.

### `P3C_RACK_DOCKS`
```rust
const P3C_RACK_DOCKS: u8 = 7u8;
```

Rack docks on the P3C, `default_nozzle_count` in BambuStudio's `N11.json`.

### `P3C_X_MAX`
```rust
const P3C_X_MAX: f32 = 256f32;
```

P3C build volume X (mm), `printable_area` that `Bambu Lab P3C 0.4 nozzle.json` inherits from `fdm_bbl_3dp_001_common.json`.

### `P3C_Y_MAX`
```rust
const P3C_Y_MAX: f32 = 256f32;
```

P3C build volume Y (mm), `printable_area` that `Bambu Lab P3C 0.4 nozzle.json` inherits from `fdm_bbl_3dp_001_common.json`.

### `P3C_Z_MAX`
```rust
const P3C_Z_MAX: f32 = 260f32;
```

P3C build volume Z (mm), `printable_height` of BambuStudio's `Bambu Lab P3C 0.4 nozzle.json`.

