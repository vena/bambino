*[bambino](../../../index.md) / [types](../../index.md) / [telemetry](../index.md) / [ams](index.md)*

---

# Module `ams`

AMS telemetry types (tray slots, units, dry settings, virtual trays).

## Contents

- [Types](#types)
  - [`AmsDrySetting`](#amsdrysetting)
  - [`AmsStatusReport`](#amsstatusreport)
  - [`AmsTray`](#amstray)
  - [`AmsUnit`](#amsunit)
  - [`AmsZone`](#amszone)
  - [`AmsDryFanStatus`](#amsdryfanstatus)
  - [`AmsDryStatus`](#amsdrystatus)
  - [`AmsDrySubStatus`](#amsdrysubstatus)
  - [`AmsFilamentStep`](#amsfilamentstep)
  - [`AmsTaskRunStatus`](#amstaskrunstatus)
  - [`AmsTrayPrintStatus`](#amstrayprintstatus)
  - [`AmsUnitModel`](#amsunitmodel)
  - [`DryBlockReason`](#dryblockreason)
  - [`DryingStartResult`](#dryingstartresult)
  - [`FilamentSwitchInlet`](#filamentswitchinlet)
  - [`VirtualTray`](#virtualtray)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`AmsDrySetting`](#amsdrysetting) | struct | Drying cycle configuration embedded within AMS unit telemetry [REF-AMS-DRYER]. |
| [`AmsStatusReport`](#amsstatusreport) | struct | Top-level AMS status wrapper containing the units array and bus-wide metadata [REF-AMS-DECODE]. |
| [`AmsTray`](#amstray) | struct | Material spool state descriptor representing a single physical tray slot. |
| [`AmsUnit`](#amsunit) | struct | Modular standard expansion unit managing up to 4 physical spool slots. |
| [`AmsZone`](#amszone) | struct | One drying zone of an AMS 3H or AMS 3P (`zone_info[]` on the wire). |
| [`AmsDryFanStatus`](#amsdryfanstatus) | enum | State of one drying fan from `info` bits 18–19 or 20–21, BambuStudio's `DevAms::DryFanStatus` (`DevFilaSystem.h`). |
| [`AmsDryStatus`](#amsdrystatus) | enum | Drying-cycle state from `info` bits 4–7, BambuStudio's `DevAms::DryStatus` (`DevFilaSystem.h`). |
| [`AmsDrySubStatus`](#amsdrysubstatus) | enum | Drying sub-state from `info` bits 22–23, BambuStudio's `DevAms::DrySubStatus` (`DevFilaSystem.h`). |
| [`AmsFilamentStep`](#amsfilamentstep) | enum | Per-slot filament-change step code. |
| [`AmsTaskRunStatus`](#amstaskrunstatus) | enum | The AMS task run status in bits 0-3 of `ams.stat`. |
| [`AmsTrayPrintStatus`](#amstrayprintstatus) | enum | What the AMS is doing with a tray, from the tray's `print_status`. |
| [`AmsUnitModel`](#amsunitmodel) | enum | Which physical AMS accessory is attached, decoded from `info` bits 0–3. |
| [`DryBlockReason`](#dryblockreason) | enum | Why the firmware will not, or did not, start a drying cycle — one entry of `dry_sf_reason`. |
| [`DryingStartResult`](#dryingstartresult) | enum | What a unit or zone did with a drying start, from [`AmsUnit::drying_start_result`](#amsunit). |
| [`FilamentSwitchInlet`](#filamentswitchinlet) | enum | Which Filament Track Switch inlet an AMS unit feeds through. |
| [`VirtualTray`](#virtualtray) | type | External spool holder: `vt_tray` on single-nozzle models, each `vir_slot` entry on IDEX. |

## Types

### `AmsDrySetting`

```rust
struct AmsDrySetting {
    pub dry_temperature: Option<i32>,
    pub dry_duration: Option<i32>,
    pub dry_filament: Option<String>,
}
```

Drying cycle configuration embedded within AMS unit telemetry [REF-AMS-DRYER].

#### Fields

- **`dry_temperature`**: `Option<i32>`

  Target drying temperature in degrees Celsius.

- **`dry_duration`**: `Option<i32>`

  Configured drying duration in hours, not minutes.
  
  Confirmed against BambuStudio, which declares the same field as `dry_hour`
  (`DeviceCore/DevFilaSystem.h`, comment "hours") and parses it unscaled
  (`DevFilaSystem.cpp`); ha-bambulab likewise exposes it as a `UnitOfTime.HOURS` sensor
  with the value taken unmodified off the wire. The range a start accepts is
  [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`](#amsunitmodel).

- **`dry_filament`**: `Option<String>`

  Filament type string for the active drying profile (e.g. "PA-CF").

#### Trait Implementations

##### `impl Clone for AmsDrySetting`

- <span id="amsdrysetting-clone"></span>`fn clone(&self) -> AmsDrySetting` — [`AmsDrySetting`](#amsdrysetting)

##### `impl Debug for AmsDrySetting`

- <span id="amsdrysetting-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsDrySetting`

- <span id="amsdrysetting-default"></span>`fn default() -> AmsDrySetting` — [`AmsDrySetting`](#amsdrysetting)

##### `impl Deserialize<'de> for AmsDrySetting`

- <span id="amsdrysetting-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsDrySetting`

##### `impl Serialize for AmsDrySetting`

- <span id="amsdrysetting-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsStatusReport`

```rust
struct AmsStatusReport {
    pub ams: Option<Vec<AmsUnit>>,
    pub ams_exist_bits: Option<String>,
    pub tray_exist_bits: Option<String>,
    pub tray_is_bbl_bits: Option<String>,
    pub tray_now: Option<String>,
    pub tray_pre: Option<String>,
    pub tray_tar: Option<String>,
    pub version: Option<i32>,
    pub tray_read_done_bits: Option<String>,
    pub tray_reading_bits: Option<String>,
    pub insert_flag: Option<bool>,
    pub power_on_flag: Option<bool>,
    pub cali_id: Option<i32>,
    pub cali_stat: Option<i32>,
    pub calibrate_remain_flag: Option<bool>,
    pub cfs: Option<Vec<AmsFilamentStep>>,
    pub stat: Option<i32>,
    pub cfs_m: Option<Vec<Vec<AmsFilamentStep>>>,
    pub csl: Option<Vec<i32>>,
    pub cs: Option<Vec<i32>>,
}
```

Top-level AMS status wrapper containing the units array and bus-wide metadata [REF-AMS-DECODE].

On the wire, AMS telemetry is nested as `print.ams.ams[...]` — this struct represents
the intermediate `print.ams` object.

#### Fields

- **`ams`**: `Option<Vec<AmsUnit>>`

  Array of connected AMS units on the expansion bus.
  
  `None` means the `ams` key was absent from this push, so cached units stay as they were.
  `Some(vec![])` means the key was present but empty, which removes every cached unit
  (see `merge_from`). Read through `units()` when the distinction doesn't matter.

- **`ams_exist_bits`**: `Option<String>`

  Hexadecimal bitmask string indicating which AMS units are physically present.

- **`tray_exist_bits`**: `Option<String>`

  Hexadecimal bitmask string indicating which tray slots contain a physical spool.

- **`tray_is_bbl_bits`**: `Option<String>`

  Hexadecimal bitmask string indicating which trays contain Bambu Lab branded spools.

- **`tray_now`**: `Option<String>`

  Index of the currently active tray feeding filament to the toolhead.

- **`tray_pre`**: `Option<String>`

  Index of the previously active tray.

- **`tray_tar`**: `Option<String>`

  Target tray index.

- **`version`**: `Option<i32>`

  AMS protocol version.

- **`tray_read_done_bits`**: `Option<String>`

  RFID read completion bitmask (hex string).

- **`tray_reading_bits`**: `Option<String>`

  Active RFID read bitmask (hex string), in the same bit layout as `tray_exist_bits`
  ([REF-AMS-DECODE]).

- **`insert_flag`**: `Option<bool>`

  Whether the AMS "read RFID on insert" option is enabled.
  
  BambuStudio's `DevFilaSystemParser::ParseV1_0` (`DeviceCore/DevFilaSystem.cpp`) feeds it
  to `SetDetectOnInsertEnabled`. `print.cfg` bit 0 carries the same option
  (`MachineObject::parse_new_info`, `DeviceManager.cpp`). It is a user setting, not an
  insertion event ([REF-AMS-DECODE]).

- **`power_on_flag`**: `Option<bool>`

  Whether the AMS "read RFID on startup" option is enabled.
  
  BambuStudio's `DevFilaSystemParser::ParseV1_0` (`DeviceCore/DevFilaSystem.cpp`) feeds it
  to `SetDetectOnPowerupEnabled`. `print.cfg` bit 1 carries the same option
  (`MachineObject::parse_new_info`, `DeviceManager.cpp`). It is a user setting, not a power
  state, and is `false` on a normal idle printer; it does not qualify `tray_exist_bits`
  ([REF-AMS-DECODE]).

- **`cali_id`**: `Option<i32>`

  Calibration tracking ID.

- **`cali_stat`**: `Option<i32>`

  Calibration tracking status.

- **`calibrate_remain_flag`**: `Option<bool>`

  Whether AMS-side remaining-filament detection is enabled (BambuStudio's "Update remaining capacity", which `ams_user_setting` sets). Confirmed
  independently by `bambu-printer-manager` (`bambucommands.py`, `bambutools.py`)
  and `OpenBambuAPI/local-printer-api.md` (community protocol spec).

- **`cfs`**: `Option<Vec<AmsFilamentStep>>`

  Per-slot filament-change step codes. Confirmed against BambuStudio's
  `DevFilaSystem.cpp` (`GetVal<std::vector<DevFilamentStep>>(jj["ams"], "cfs")`);
  consistent with pybambu's `MOCK-X2D.json:184-189` fixture (`"cfs": [2, 9, 5, 7]`).

- **`stat`**: `Option<i32>`

  The AMS-wide status word, read with [`task_run_status`](#amsstatusreport).
  
  BambuStudio reads it as an integer (`m_ams_stat`, `DevFilaSystemParser::ParseV1_0`) and
  decodes only bits 0-3. Not the same field as `print.ams_status` or a nozzle's `stat`.

- **`cfs_m`**: `Option<Vec<Vec<AmsFilamentStep>>>`

  Filament-change steps per changing slot, one row each: the multi-slot counterpart of
  [`cfs`](#amsstatusreport), with the same step codes. Read it with
  [`filament_change_steps`](#amsstatusreport).
  
  Single-source (BambuStudio's `m_filament_change_steps_multi`, `ParseV1_0`); the only
  captures (ha-bambulab `MOCK-H3C.json`, `MOCK-P3C.json`) carry `"cfs_m": []`, so no row has
  been seen on the wire.

- **`csl`**: `Option<Vec<i32>>`

  The slots currently changing filament, as the firmware encodes them; read with
  [`changing_slots`](#amsstatusreport). Newer firmware's spelling of
  [`cs`](#amsstatusreport), and BambuStudio prefers it when both are present.
  
  Each entry is `ams_id << 8 | slot`. The captures carry `[8192]` (`0x2000`, unit `32` slot
  `0`) on the H3C and P3C while idle, so that value is observed; BambuStudio's decoding
  (`DevFilaSystem::DecodeFilamentChangingSlot`) is the rest of the evidence.

- **`cs`**: `Option<Vec<i32>>`

  The older spelling of [`csl`](#amsstatusreport), used when the push has no `csl` key.

#### Implementations

- <span id="amsstatusreport-task-run-status"></span>`fn task_run_status(&self) -> Option<AmsTaskRunStatus>` — [`AmsTaskRunStatus`](#amstaskrunstatus)

  The AMS task run status from bits 0-3 of [`stat`](#amsstatusreport), or `None` before it is reported.

- <span id="amsstatusreport-changing-slot-codes"></span>`fn changing_slot_codes(&self) -> &[i32]`

  The raw `ams_id << 8 | slot` entries of the slots changing filament: [`csl`](#amsstatusreport) when
  the push carried it, else [`cs`](#amsstatusreport), else none (BambuStudio's `csl`-then-`cs` rule).

- <span id="amsstatusreport-changing-slots"></span>`fn changing_slots(&self) -> Vec<(u8, u8)>`

  The `(ams_id, slot)` of each slot changing filament, in the order the firmware lists them.

  Decodes each entry as BambuStudio's `DecodeFilamentChangingSlot` does: the high byte is the
  unit and the low byte the slot, and an entry that names no reported tray that way is tried
  with the bytes swapped. An external spool (`254`/`255`) in the high byte decodes to slot `0`.
  An entry that matches no reported tray, or is negative, is left out, so the list can be
  shorter than [`changing_slot_codes`](#amsstatusreport). The unit id is normalized
  (an A2L-attached AMS Lite is `6`).

- <span id="amsstatusreport-filament-change-steps"></span>`fn filament_change_steps(&self, sub_step: usize) -> &[AmsFilamentStep]` — [`AmsFilamentStep`](#amsfilamentstep)

  The filament-change steps of the change in progress.

  With more than one slot changing and a [`cfs_m`](#amsstatusreport) row for `sub_step` (the
  printer's current sub-step), that row; otherwise [`cfs`](#amsstatusreport). This is BambuStudio's
  `DevFilaSystem::GetCurrentFilamentChangeSteps`; it takes the sub-step from the print task,
  so the caller supplies it.

- <span id="amsstatusreport-units"></span>`fn units(&self) -> &[AmsUnit]` — [`AmsUnit`](#amsunit)

  The reported units, or an empty slice when the `ams` key was absent.

- <span id="amsstatusreport-unit"></span>`fn unit(&self, ams_id: u8) -> Option<&AmsUnit>` — [`AmsUnit`](#amsunit)

  The unit at bus id `ams_id`.

  Ids are held as normalized on ingest (an A2L's AMS Lite is `6`); its physical id `16`
  finds it too.

- <span id="amsstatusreport-tray"></span>`fn tray(&self, ams_id: u8, slot: u8) -> Option<&AmsTray>` — [`AmsTray`](#amstray)

  Slot `slot` of the unit at `ams_id`, if both were reported.

#### Trait Implementations

##### `impl Clone for AmsStatusReport`

- <span id="amsstatusreport-clone"></span>`fn clone(&self) -> AmsStatusReport` — [`AmsStatusReport`](#amsstatusreport)

##### `impl Debug for AmsStatusReport`

- <span id="amsstatusreport-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsStatusReport`

- <span id="amsstatusreport-default"></span>`fn default() -> AmsStatusReport` — [`AmsStatusReport`](#amsstatusreport)

##### `impl Deserialize<'de> for AmsStatusReport`

- <span id="amsstatusreport-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsStatusReport`

##### `impl Serialize for AmsStatusReport`

- <span id="amsstatusreport-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsTray`

```rust
struct AmsTray {
    pub id: String,
    pub state: Option<u32>,
    pub tray_type: Option<String>,
    pub tray_color: Option<String>,
    pub tray_info_idx: Option<String>,
    pub tag_uid: Option<String>,
    pub tray_uuid: Option<String>,
    pub remain: Option<i32>,
    pub tray_sub_brands: Option<String>,
    pub nozzle_temp_max: Option<String>,
    pub nozzle_temp_min: Option<String>,
    pub tray_diameter: Option<String>,
    pub tray_weight: Option<String>,
    pub tray_id_name: Option<String>,
    pub tray_temp: Option<String>,
    pub tray_time: Option<String>,
    pub drying_temp: Option<String>,
    pub drying_time: Option<String>,
    pub bed_temp: Option<String>,
    pub bed_temp_type: Option<String>,
    pub xcam_info: Option<String>,
    pub k: Option<f64>,
    pub n: Option<i32>,
    pub cali_idx: Option<i32>,
    pub cols: Option<Vec<String>>,
    pub ctype: Option<i32>,
    pub total_len: Option<u32>,
    pub remain_g: Option<i32>,
    pub filament_setting_id: Option<String>,
    pub print_status: Option<AmsTrayPrintStatus>,
}
```

Material spool state descriptor representing a single physical tray slot.

On the wire, AMS trays and virtual/external trays (`vt_tray`, `vir_slot`)
share the same field schema. All descriptive fields are optional — under
standard P1/A1 firmware, removing a spool truncates the JSON to only the ID key.

#### Fields

- **`id`**: `String`

  The physical index representing the slot (0 to 3), or an external holder's address
  (`"254"`/`"255"`) for a [`VirtualTray`](#virtualtray). Sent as a string on the wire; empty if omitted.

- **`state`**: `Option<u32>`

  The native state code representing filament routing status [REF-AMS-DECODE].
  
  A `u32`, not a byte: values above 255 occur on the H3C's AMS 3H (`283` on loaded trays,
  `160` on empty ones; ha-bambulab `MOCK-H3C.json`). BambuStudio reads bits 5-7 as
  `remain_fetch_status` (`DevAmsTray`, `ParseAmsTrayInfo` in `DevFilaSystem.cpp`). On the
  AMS 3H, bambuddy reads `27` as "filament in the hotend" and `26` as "held at the AMS
  inlet" (`_RACK_TRAY_IN_HOTEND`, `rack_loaded_slots` in `bambu_mqtt.py`, from an H3C
  capture); that `283` is `0x100 | 27` is inferred, not verified, and the meaning of the
  remaining low-bit values is unrecorded. The loaded-spool rule compares the raw value
  against 0 / 9 / 10 only, so any other value falls through to the filament-metadata rule,
  as in bambuddy's `on_ams_change`.
  
  **Not a loaded signal on the P3C's AMS 3P (unit `33`).** It reports low bits `27` on every
  slot, loaded or not, so its loaded state comes from the nozzle `snow`
  ([`NozzleInfo::snow`](../device/index.md#nozzleinfo)). bambuddy's capture
  `backend/tests/unit/test_p3c_ams3p.py` `FRAME` has loaded slots at `283` and empty ones at
  `27`.

- **`tray_type`**: `Option<String>`

  Material class abbreviation (e.g. "PLA", "PETG", "PA-CF").

- **`tray_color`**: `Option<String>`

  RRGGBBAA hexadecimal color string defining the filament profile.

- **`tray_info_idx`**: `Option<String>`

  Short or unique customized preset index matching slicer calibrations.

- **`tag_uid`**: `Option<String>`

  16-character hexadecimal RFID tag UID, if reading a native spool.

- **`tray_uuid`**: `Option<String>`

  32-character globally unique ID of the filament spool.

- **`remain`**: `Option<i32>`

  Remaining filament volume percentage (or -1 if uncalculated).
  
  Only estimated for a spool whose Bambu RFID tag was read (non-zero `tag_uid`); an
  untagged spool reports `-1`, and the external spool reports `0`. See
  `reference/05_materials_ams.md` ("Remaining Filament").

- **`tray_sub_brands`**: `Option<String>`

  Sub-brand or variant string (e.g. "PLA Matte", "Support for PLA").

- **`nozzle_temp_max`**: `Option<String>`

  Maximum nozzle temperature for the loaded filament (sent as string).

- **`nozzle_temp_min`**: `Option<String>`

  Minimum nozzle temperature for the loaded filament (sent as string).

- **`tray_diameter`**: `Option<String>`

  Filament diameter in mm (sent as string, e.g. `"1.75"`).

- **`tray_weight`**: `Option<String>`

  Spool net weight in grams (sent as string).

- **`tray_id_name`**: `Option<String>`

  Filament preset display name (e.g. "S02-W0", "A01-K1").

- **`tray_temp`**: `Option<String>`

  Filament drying temperature (sent as string). Newer firmware uses `drying_temp`.

- **`tray_time`**: `Option<String>`

  Filament drying time (sent as string). Newer firmware uses `drying_time`.

- **`drying_temp`**: `Option<String>`

  Drying temperature on newer firmware (alias for `tray_temp`).

- **`drying_time`**: `Option<String>`

  Drying time on newer firmware (alias for `tray_time`).

- **`bed_temp`**: `Option<String>`

  Per-tray bed temperature setting (sent as string).

- **`bed_temp_type`**: `Option<String>`

  Bed temperature type/profile (sent as string).

- **`xcam_info`**: `Option<String>`

  XCam inspection info hex string.

- **`k`**: `Option<f64>`

  Flow rate calibration K factor.

- **`n`**: `Option<i32>`

  Flow rate calibration N factor.

- **`cali_idx`**: `Option<i32>`

  Calibration index; -1 means no K profile is selected.
  
  -1 is not only "never calibrated": an X1C power-cycled mid-print came back with every
  tray at -1 while the spools were unchanged (bambuddy #3219).

- **`cols`**: `Option<Vec<String>>`

  Multi-color columns array (e.g. `["000000FF"]`).

- **`ctype`**: `Option<i32>`

  Color type indicator.

- **`total_len`**: `Option<u32>`

  Total filament spool length in mm.

- **`remain_g`**: `Option<i32>`

  Accurate remaining weight in grams, when firmware can resolve it. Distinct
  from `remain`'s coarse percentage estimate. Confirmed against BambuStudio's
  `DevFilaSystem.cpp`/`.h` (`remain_g`, introduced in commit `31637e013`,
  "ENH: support accurate filament remain weight", 2026-06-12) — firmware sends `-1` for
  "not provided", preserved here as the raw wire value; use `remaining_weight_grams()`
  for the sentinel-translated `Option<u32>`.

- **`filament_setting_id`**: `Option<String>`

  Filament preset ID BambuStudio resolves and prefers for print-preset auto-matching,
  distinct from `tray_info_idx`. Wire key is `setting_id`; renamed here to
  avoid confusion with `tray_info_idx`'s own doc name collision. Confirmed against
  BambuStudio's `DevFilaSystem.cpp` (`filament_setting_id`) and `DevMapping.cpp`
  (commit `d1f121d26`, 2026-06-09), which prefers this field over the coarser
  `filament_id` when auto-matching a spool to a slicer preset.

- **`print_status`**: `Option<AmsTrayPrintStatus>`

  What the AMS is doing with this tray, on firmware that reports it; `None` on older firmware.
  
  BambuStudio resets it on every tray push that omits it and never holds it back with the
  tray's edit hold-off (`ParseAmsTrayInfo`). This crate keeps the last reported value across a
  push that omits it, like every other tray field, because minimal `{"id":"N"}` pushes are
  routine.

#### Implementations

- <span id="amstray-slot"></span>`fn slot(&self) -> Option<u8>`

  The slot index parsed from [`id`](#amstray), or `None` if it isn't a number.

- <span id="amstray-material"></span>`fn material(&self) -> Option<&str>`

  The material abbreviation (`"PLA"`, `"PETG"`, ...), or `None` when `tray_type` is
  absent or explicitly blank (empty or `"Empty"`).

- <span id="amstray-color-rgba"></span>`fn color_rgba(&self) -> Option<[u8; 4]>`

  The `RRGGBBAA` `tray_color` decoded to `[r, g, b, a]`, or `None` if absent or malformed.

- <span id="amstray-nozzle-temp-range"></span>`fn nozzle_temp_range(&self) -> Option<(u16, u16)>`

  `(min, max)` nozzle temperature in °C for the loaded filament, if both were reported.

- <span id="amstray-remain-percent"></span>`fn remain_percent(&self) -> Option<u8>`

  Remaining filament in percent, or `None` for the firmware's `-1` "not calculated"
  sentinel or any other out-of-range value.

  The AMS estimates it only for a spool whose Bambu RFID tag it read, and only while its
  `calibrate_remain_flag` setting is on (BambuStudio hides the value otherwise). The
  external spool's `0` is not an estimate either: BambuStudio never shows one there.

  `Some(0)` can also mean "not measured yet": a newly inserted RFID spool reads `0` until
  the AMS has measured it (bambuddy #4041, single-source).

- <span id="amstray-state"></span>`fn state(&self) -> u32`

  Retrieves the raw status code of the spool, defaulting to `9` (Empty) if omitted.

  **Not a loaded/empty answer on its own:** some firmware sends a fully populated tray
  with no `state` key, which reads as `9` here. Use [`is_loaded`](#amstray) to ask
  whether a spool is loaded.

- <span id="amstray-is-loaded"></span>`fn is_loaded(&self, ams_id: u8) -> bool`

  True when this tray, in the unit at `ams_id`, holds a loaded spool.

  The same rule `clean_stale_tray_data` applies before
  keeping a tray's material data: a tray with no filament metadata is loaded only in state
  `11`, a missing `state` with filament metadata is loaded,
  states `9`/`10` mean empty except on AMS-HT units (`ams_id` 128-135, where they don't),
  and an explicitly blank `tray_type` means empty.

- <span id="amstray-remaining-weight-grams"></span>`fn remaining_weight_grams(&self) -> Option<u32>`

  Accurate remaining weight in grams, translating `remain_g`'s raw wire
  sentinel to `None`. Mirrors BambuStudio's `DevAmsTray::get_filament_remain_weight()`
  (`DevFilaSystem.cpp`): `remain_g < 0` means "not provided by firmware" and
  `remain_g == 0` means "confirmed empty," both `None` here; only a positive value is
  returned. Does not replicate BambuStudio's percentage-based fallback (`weight * remain
  / 100`) when `remain_g` is absent — callers needing that estimate already have
  `tray_weight`/`remain` to compute it themselves.

#### Trait Implementations

##### `impl Clone for AmsTray`

- <span id="amstray-clone"></span>`fn clone(&self) -> AmsTray` — [`AmsTray`](#amstray)

##### `impl Debug for AmsTray`

- <span id="amstray-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsTray`

- <span id="amstray-default"></span>`fn default() -> AmsTray` — [`AmsTray`](#amstray)

##### `impl Deserialize<'de> for AmsTray`

- <span id="amstray-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsTray`

##### `impl Serialize for AmsTray`

- <span id="amstray-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsUnit`

```rust
struct AmsUnit {
    pub id: String,
    pub temp: Option<String>,
    pub humidity: Option<String>,
    pub humidity_raw: Option<String>,
    pub dry_time: Option<u32>,
    pub dry_setting: Option<AmsDrySetting>,
    pub tray: Option<Vec<AmsTray>>,
    pub info: Option<String>,
    pub dry_sf_reason: Option<Vec<i32>>,
    pub zone_info: Option<Vec<AmsZone>>,
}
```

Modular standard expansion unit managing up to 4 physical spool slots.

#### Fields

- **`id`**: `String`

  Unique index representing the unit position on the physical expansion bus.
  
  Standard AMS units report 0-3 and AMS-HT units 128-135, both verbatim. The A2L's AMS
  Lite reports physical id **16** on the wire and is normalized to **6** here, so that
  `tray_exist_bits` (whose bit base for this unit is 24 = `6 * 4`), `resolve_global_tray_id`
  and the mapping builders all agree; `MaterialSource::AmsLite` puts the physical 16 back
  on the outbound `ams_mapping2`.

- **`temp`**: `Option<String>`

  Ambient temperature inside the expansion enclosure, in degrees Celsius.
  
  Optional because BambuStudio reads it only when present (`ParseAmsInfo`,
  `DevFilaSystem.cpp`): a partial unit push without it must not fail the frame.

- **`humidity`**: `Option<String>`

  Enclosure climate relative humidity index (1-5 scale). Optional, as for `temp`.

- **`humidity_raw`**: `Option<String>`

  Actual relative humidity percentage (1-100) from the onboard sensor.
  Sent as a string on the wire (e.g., `"17"`).

- **`dry_time`**: `Option<u32>`

  Remaining drying time in minutes during an active dry cycle [REF-AMS-DRYER].
  Sent as an integer on the wire but may vary by firmware.

- **`dry_setting`**: `Option<AmsDrySetting>`

  Drying configuration settings (target temperature, duration, filament type).

- **`tray`**: `Option<Vec<AmsTray>>`

  Trays / spool slots configured inside the designated unit.
  
  `None` means this push's `tray` key was absent from the wire — leave previously
  cached trays untouched. `Some(vec![])` means the key was present but empty, which
  (per `AmsUnit::merge_from`) prunes every cached tray for this unit — `Option` gives
  exactly this absent-vs-present-empty distinction for free (absent key -> `None`,
  present key -> `Some(_)` however short), confirmed against BambuStudio's `DevFilaSystem.cpp`
  (`ParseAmsInfo`'s `if (j_ams.contains("tray"))` gate around both the per-tray parse
  loop and the prune-absent-ids loop).

- **`info`**: `Option<String>`

  Hex-encoded bitmask: bits 0–3 = AMS type, bits 4–7 = dry_status, bits 8–11 = extruder assignment (IDEX routing).

- **`dry_sf_reason`**: `Option<Vec<i32>>`

  Drying failure reason codes per slot (X2D).

- **`zone_info`**: `Option<Vec<AmsZone>>`

  Per-zone climate and drying state of an AMS 3H or AMS 3P, whose slots are split into
  independent drying zones. Absent on every other unit type.
  
  `None` means the key was absent from this push, so cached zones stay as they were; a
  present array replaces them wholesale. BambuStudio instead rebuilds its zone map on every
  push (`ParseAmsInfo` clears `m_zones` before reading `zone_info`), so an absent key
  empties it there; this crate keeps the cache, as for every other field of the unit.

#### Implementations

- <span id="amsunit-ams-id"></span>`fn ams_id(&self) -> Option<u8>`

  The unit's bus id parsed from [`id`](#amsunit), or `None` if it isn't a number.

- <span id="amsunit-temperature-c"></span>`fn temperature_c(&self) -> Option<f32>`

  Enclosure temperature in °C, from the `temp` string.

- <span id="amsunit-humidity-percent"></span>`fn humidity_percent(&self) -> Option<u8>`

  Relative humidity in percent, from `humidity_raw`.

- <span id="amsunit-humidity-level"></span>`fn humidity_level(&self) -> Option<u8>`

  Coarse humidity level `1..=5` from `humidity`, where **`1` is wettest and `5` driest**
  (`reference/05_materials_ams.md`, "Per-Unit Humidity").

- <span id="amsunit-parse-info"></span>`fn parse_info(&self) -> Option<u64>`

  Parses the hex-encoded `info` bitmask string into an integer.

- <span id="amsunit-supports-filament-tab-auto-read-rfid"></span>`fn supports_filament_tab_auto_read_rfid(&self) -> Option<bool>`

  Whether the unit supports the filament-tab auto-read RFID option, from `info` bit 32.

  BambuStudio's `DevAms::SupportsFilamentTabAutoReadRfid` (`DevFilaSystem.cpp`, read as
  `get_flag_bits(info, 32)`). Single-source. `None` when `info` is absent, which means
  "don't assume support".

- <span id="amsunit-supports-external-rfid-read"></span>`fn supports_external_rfid_read(&self) -> Option<bool>`

  Whether the unit can read an external spool's RFID, from `info` bit 33.

  BambuStudio's `support_read_ext_rfid` (`DevFilaSystem.cpp`, `get_flag_bits(info, 33)`).
  Single-source. `None` when `info` is absent.

- <span id="amsunit-ams-type"></span>`fn ams_type(&self) -> Option<u8>`

  Raw AMS unit type from bits 0–3 — e.g. `3` is an AMS 2 Pro, **not** an AMS Lite (`2`).

  Prefer [`unit_model`](#amsunit), which decodes this into [`AmsUnitModel`](#amsunitmodel) and
  carries the capability accessors. This stays for the one case that cannot serve: reading
  a unit type newer than this crate knows about.

- <span id="amsunit-unit-model"></span>`fn unit_model(&self) -> Option<AmsUnitModel>` — [`AmsUnitModel`](#amsunitmodel)

  Which physical AMS accessory this unit is, decoded from `info` bits 0–3.

  Use this rather than [`ams_type`](#amsunit) to ask whether the unit can dry, how
  many slots it has, or what temperature range its heater accepts — see [`AmsUnitModel`](#amsunitmodel).

  `None` when `info` is absent from the payload (older firmware omits it entirely) or when
  it carries a unit type this crate doesn't know. Both cases mean "don't assume a
  capability", which is the safe reading. This accessor is deliberately payload-local: the
  `info` module list carries the unit type a second time as a module-name prefix
  (`ams_f1/0`, `n3f/0`, `n3s/0`) and BambuStudio falls back to it when the bitmask is
  missing, but that lives in a different payload than this one.

- <span id="amsunit-display-name"></span>`fn display_name(&self) -> Option<String>`

  The unit's name as BambuStudio labels it, such as `"AMS 2 Pro(1)"` or `"AMS HT(2)"`.

  Transcribed from BambuStudio's `DevAms::GetDisplayName` (`DeviceCore/DevFilaSystem.cpp`),
  the label its drying panel and filament-mapping popup give a unit. The type part comes
  from [`unit_model`](#amsunit): `AMS`, `AMS Lite` (both AMS Lite variants, since
  upstream's `DevAms::GetAmsType` folds `AMS_LITE_MIXED` into `AMS_LITE`), `AMS 2 Pro` or
  `AMS HT`. Any other type, or none known, falls back to `AMS`, as upstream does. The
  number counts from 1 within the unit's id block: `id + 1` for a standard unit,
  `id - 127` for an AMS-HT, and `1` for an A2L's AMS Lite, which upstream numbers from its
  physical id 16 rather than the normalized 6.

  `None` only when [`id`](#amsunit) isn't a number.

- <span id="amsunit-dry-status"></span>`fn dry_status(&self) -> Option<AmsDryStatus>` — [`AmsDryStatus`](#amsdrystatus)

  Drying status from bits 4–7.

- <span id="amsunit-supports-drying"></span>`fn supports_drying(&self) -> Option<bool>`

  Whether this unit can dry: `None` when its type is unknown (no `info`, or a type newer
  than this crate), which is not the same as "can't dry".

  For an [`Ams3H`](#amsunitmodel) or [`Ams3P`](#amsunitmodel) this is true when
  any reported [`zone`](#amsunit) can dry, BambuStudio's `DevAms::SupportDrying`;
  before any zone has been reported it is `false`.

- <span id="amsunit-dry-temp-range"></span>`fn dry_temp_range(&self) -> Option<(u32, u32)>`

  Inclusive drying temperature range in °C, or `None` if the unit can't dry or its type
  is unknown — see [`AmsUnitModel::dry_temp_range`](#amsunitmodel).

- <span id="amsunit-extruder-assignment"></span>`fn extruder_assignment(&self) -> Option<u8>`

  Extruder assignment from bits 8–11 (0 = right/main, 1 = left/deputy).
  Returns `None` when `info` is absent or the value is 0xE (uninitialized).

- <span id="amsunit-filament-switch-inlet"></span>`fn filament_switch_inlet(&self) -> Option<FilamentSwitchInlet>` — [`FilamentSwitchInlet`](#filamentswitchinlet)

  Filament Track Switch inlet this unit feeds, decoded from `bind_switch_in` (bits 24–27).

  Returns [`FilamentSwitchInlet::InB`](#filamentswitchinlet) for `0` and [`FilamentSwitchInlet::InA`](#filamentswitchinlet) for `1`;
  `None` for `info` absent, or any other value, which upstream treats as "not bound".

  **Only meaningful when [`extruder_assignment`](#amsunit) returns `None`
  because the raw field is `0xE`.** An AMS wired to a fixed extruder reports that extruder
  directly and this field carries nothing; `0xE` means "not fixed", and when a Filament
  Track Switch is installed, this is the only way to recover which physical nozzle the unit
  actually feeds. That matters beyond display: BambuStudio uses the resolved inlet to pick
  the K-profile for the feeding nozzle. Note `extruder_assignment` collapses `0xE` into
  `None` and cannot distinguish "uninitialized" from "routed through a switch". This method
  cannot either: an uninitialized unit's `0` reads as In-B. Check that a switch is installed
  (`PrinterTelemetry::filament_switch_installed`)
  before trusting the inlet.

  The field is four bits, not the two this crate documented before BUG-136 — a 2-bit read
  aliases values 4–15 into 0–3 and reports a valid inlet for a unit that has none.

  **Unverified against hardware.** No Filament Track Switch has been available; the decode
  follows BambuStudio's `DevFilaSystem.cpp`, corroborated by bambuddy (`c5e00558`,
  `7a42e0a7`). See issue #137.

- <span id="amsunit-has-unfixed-extruder"></span>`fn has_unfixed_extruder(&self) -> bool`

  True when this unit reports `0xE` ("not wired to a fixed extruder") in bits 8–11.

  It covers both cases that [`extruder_assignment`](#amsunit) folds into
  `None`: a unit routed through a Filament Track Switch, and one whose assignment the
  firmware has not initialized. The unit alone cannot tell them apart, because
  `bind_switch_in` `0` decodes as [`FilamentSwitchInlet::InB`](#filamentswitchinlet). Whether a switch is
  installed is `print.aux` bit 29
  (`PrinterTelemetry::filament_switch_installed`),
  which BambuStudio's `ParseAmsInfo` checks before it reads the inlet.

- <span id="amsunit-dry-sub-status"></span>`fn dry_sub_status(&self) -> Option<AmsDrySubStatus>` — [`AmsDrySubStatus`](#amsdrysubstatus)

  Drying sub-status from bits 22–23.

- <span id="amsunit-dry-fan1-status"></span>`fn dry_fan1_status(&self) -> Option<AmsDryFanStatus>` — [`AmsDryFanStatus`](#amsdryfanstatus)

  Dry-fan 1 status from bits 18–19. Confirmed against BambuStudio's
  `DevFilaSystem.cpp` (`get_flag_bits(info, 18, 2)`) and independently by
  `bambu-printer-manager`'s `bambutools.py`, an exact match.

- <span id="amsunit-dry-fan2-status"></span>`fn dry_fan2_status(&self) -> Option<AmsDryFanStatus>` — [`AmsDryFanStatus`](#amsdryfanstatus)

  Dry-fan 2 status from bits 20–21. Confirmed against BambuStudio's
  `DevFilaSystem.cpp` (`get_flag_bits(info, 20, 2)`) and independently by
  `bambu-printer-manager`'s `bambutools.py`, an exact match.

- <span id="amsunit-dry-block-reasons"></span>`fn dry_block_reasons(&self) -> Option<Vec<DryBlockReason>>` — [`DryBlockReason`](#dryblockreason)

  Decodes [`dry_sf_reason`](#amsunit) into typed reasons, in reported order.

  A layer over the raw `Vec<i32>` rather than a replacement for it — the same relationship
  [`parse_info`](#amsunit) has with the typed `info` accessors. Unrecognized codes
  survive as [`DryBlockReason::Other`](#dryblockreason).

- <span id="amsunit-primary-dry-block-reason"></span>`fn primary_dry_block_reason(&self) -> Option<DryBlockReason>` — [`DryBlockReason`](#dryblockreason)

  The single reason worth showing a user when the firmware reports several at once.

  Mirrors bambuddy's `primary_reason_code`: a reason the user has to act on outranks one
  that clears on its own, because that is the only case where showing a message beats
  retrying silently. Ties break on reported order.

- <span id="amsunit-drying-start-result"></span>`fn drying_start_result(&self) -> DryingStartResult` — [`DryingStartResult`](#dryingstartresult)

  What this unit did with a drying start, going by the state it reports now.

  The ack of `ams_filament_drying` proves nothing, so call this on each report that arrives
  after it. It keeps no state: a report from before the start describes the time before it,
  and how long to wait on [`Pending`](#dryingstartresult) is the caller's choice
  (`reference/03_mqtt_telemetry.md`, "Reading the Result of a Drying Start"). For a start
  that named a zone, use [`AmsZone::drying_start_result`](#amszone).

#### Trait Implementations

##### `impl Clone for AmsUnit`

- <span id="amsunit-clone"></span>`fn clone(&self) -> AmsUnit` — [`AmsUnit`](#amsunit)

##### `impl Debug for AmsUnit`

- <span id="amsunit-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsUnit`

- <span id="amsunit-default"></span>`fn default() -> AmsUnit` — [`AmsUnit`](#amsunit)

##### `impl Deserialize<'de> for AmsUnit`

- <span id="amsunit-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsUnit`

##### `impl Serialize for AmsUnit`

- <span id="amsunit-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsZone`

```rust
struct AmsZone {
    pub zone_id: Option<u8>,
    pub zone_slots: Vec<u8>,
    pub temp: Option<String>,
    pub humidity: Option<String>,
    pub humidity_raw: Option<String>,
    pub dry_time: Option<u32>,
    pub dry_setting: Option<AmsDrySetting>,
    pub dry_sf_reason: Option<Vec<i32>>,
    pub info: Option<String>,
    pub zone_dry_info: Option<String>,
}
```

One drying zone of an AMS 3H or AMS 3P (`zone_info[]` on the wire).

Mirrors BambuStudio's `DevAms::DevAmsZone` (`DeviceCore/DevFilaSystem.h`), parsed in
`ParseAmsInfo`. Field shapes are from ha-bambulab's `MOCK-H3C.json`: `zone_id` and
`dry_time` integers, climate values strings as on [`AmsUnit`](#amsunit).

#### Fields

- **`zone_id`**: `Option<u8>`

  The zone's id (`0` and `1` in the capture); what a drying command's `zone_id` addresses.

- **`zone_slots`**: `Vec<u8>`

  The unit-local slots this zone covers. A zone dries only with exactly two.
  
  Integers or numeric strings, as BambuStudio accepts both; an entry that is neither is
  dropped rather than failing the frame.

- **`temp`**: `Option<String>`

  Zone temperature in degrees Celsius, as a string (e.g. `"16.7"`).

- **`humidity`**: `Option<String>`

  Coarse humidity level `1..=5`, `1` wettest, as for [`AmsUnit::humidity`](#amsunit).

- **`humidity_raw`**: `Option<String>`

  Relative humidity percentage, as a string (e.g. `"27"`). The AMS 3H reports a real
  percentage (BambuStudio `SupportHumidityPercent` includes `ZMULTI_A`); the AMS 3P is not
  in that list, so read this only for a unit whose type is [`AmsUnitModel::Ams3H`](#amsunitmodel).

- **`dry_time`**: `Option<u32>`

  Remaining drying time in minutes.

- **`dry_setting`**: `Option<AmsDrySetting>`

  Drying cycle configuration of this zone.

- **`dry_sf_reason`**: `Option<Vec<i32>>`

  Why the firmware will not start a drying cycle in this zone, as for
  [`AmsUnit::dry_sf_reason`](#amsunit).

- **`info`**: `Option<String>`

  Hex bitmask in the unit `info` layout (drying status in bits 4-7, fans 18-21, sub-status
  22-23); the capture repeats the unit's own `info` here.

- **`zone_dry_info`**: `Option<String>`

  Raw `zone_dry_info` string (`"1"` / `"0"` in the capture). Meaning unrecorded:
  BambuStudio doesn't read it.

#### Implementations

- <span id="amszone-supports-drying"></span>`fn supports_drying(&self) -> bool`

  Whether this zone can dry: exactly two slots, BambuStudio's
  `DevAmsZone::SupportDrying` (`zone_slots.size() == 2`).

- <span id="amszone-temperature-c"></span>`fn temperature_c(&self) -> Option<f32>`

  Zone temperature in °C, from the `temp` string.

- <span id="amszone-humidity-percent"></span>`fn humidity_percent(&self) -> Option<u8>`

  Relative humidity in percent, from `humidity_raw`.

- <span id="amszone-humidity-level"></span>`fn humidity_level(&self) -> Option<u8>`

  Coarse humidity level `1..=5` from `humidity`, `1` wettest.

- <span id="amszone-dry-status"></span>`fn dry_status(&self) -> Option<AmsDryStatus>` — [`AmsDryStatus`](#amsdrystatus)

  This zone's drying status, from bits 4–7 of its own `info`.

- <span id="amszone-dry-block-reasons"></span>`fn dry_block_reasons(&self) -> Option<Vec<DryBlockReason>>` — [`DryBlockReason`](#dryblockreason)

  Decodes [`dry_sf_reason`](#amszone), as [`AmsUnit::dry_block_reasons`](#amsunit) does.

- <span id="amszone-drying-start-result"></span>`fn drying_start_result(&self) -> DryingStartResult` — [`DryingStartResult`](#dryingstartresult)

  What this zone did with a drying start, as [`AmsUnit::drying_start_result`](#amsunit) for a unit.

  Use this one for a start that named a zone
  (`DryingCycle::with_zone`).

#### Trait Implementations

##### `impl Clone for AmsZone`

- <span id="amszone-clone"></span>`fn clone(&self) -> AmsZone` — [`AmsZone`](#amszone)

##### `impl Debug for AmsZone`

- <span id="amszone-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsZone`

- <span id="amszone-default"></span>`fn default() -> AmsZone` — [`AmsZone`](#amszone)

##### `impl Deserialize<'de> for AmsZone`

- <span id="amszone-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsZone`

##### `impl Serialize for AmsZone`

- <span id="amszone-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsDryFanStatus`

```rust
enum AmsDryFanStatus {
    Off,
    On,
    Other(u8),
}
```

State of one drying fan from `info` bits 18–19 or 20–21, BambuStudio's
`DevAms::DryFanStatus` (`DevFilaSystem.h`).

#### Variants

- **`Off`**

  `0` — off.

- **`On`**

  `1` — on.

- **`Other`**

  A value this crate doesn't know (`2` or `3`), preserved verbatim.

#### Trait Implementations

##### `impl Clone for AmsDryFanStatus`

- <span id="amsdryfanstatus-clone"></span>`fn clone(&self) -> AmsDryFanStatus` — [`AmsDryFanStatus`](#amsdryfanstatus)

##### `impl Copy for AmsDryFanStatus`

##### `impl Debug for AmsDryFanStatus`

- <span id="amsdryfanstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsDryFanStatus`

##### `impl PartialEq for AmsDryFanStatus`

- <span id="amsdryfanstatus-partialeq-eq"></span>`fn eq(&self, other: &AmsDryFanStatus) -> bool` — [`AmsDryFanStatus`](#amsdryfanstatus)

### `AmsDryStatus`

```rust
enum AmsDryStatus {
    Off,
    Checking,
    Drying,
    Cooling,
    Stopping,
    Error,
    HeaterOutOfControl,
    ProductionTest,
    Other(u8),
}
```

Drying-cycle state from `info` bits 4–7, BambuStudio's `DevAms::DryStatus`
(`DevFilaSystem.h`).

#### Variants

- **`Off`**

  `0` — not drying.

- **`Checking`**

  `1` — checking conditions before starting.

- **`Drying`**

  `2` — drying.

- **`Cooling`**

  `3` — cooling down after a cycle.

- **`Stopping`**

  `4` — stopping.

- **`Error`**

  `5` — the cycle hit an error.

- **`HeaterOutOfControl`**

  `6` — the heater could not be stopped (BambuStudio `CannotStopHeatOutofControl`).

- **`ProductionTest`**

  `7` — factory production test (BambuStudio `PrdTesting`).

- **`Other`**

  A value this crate doesn't know, preserved verbatim.

#### Trait Implementations

##### `impl Clone for AmsDryStatus`

- <span id="amsdrystatus-clone"></span>`fn clone(&self) -> AmsDryStatus` — [`AmsDryStatus`](#amsdrystatus)

##### `impl Copy for AmsDryStatus`

##### `impl Debug for AmsDryStatus`

- <span id="amsdrystatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsDryStatus`

##### `impl PartialEq for AmsDryStatus`

- <span id="amsdrystatus-partialeq-eq"></span>`fn eq(&self, other: &AmsDryStatus) -> bool` — [`AmsDryStatus`](#amsdrystatus)

### `AmsDrySubStatus`

```rust
enum AmsDrySubStatus {
    Off,
    Heating,
    Dehumidifying,
    Other(u8),
}
```

Drying sub-state from `info` bits 22–23, BambuStudio's `DevAms::DrySubStatus`
(`DevFilaSystem.h`).

#### Variants

- **`Off`**

  `0` — idle.

- **`Heating`**

  `1` — heating.

- **`Dehumidifying`**

  `2` — dehumidifying.

- **`Other`**

  A value this crate doesn't know (`3`), preserved verbatim.

#### Trait Implementations

##### `impl Clone for AmsDrySubStatus`

- <span id="amsdrysubstatus-clone"></span>`fn clone(&self) -> AmsDrySubStatus` — [`AmsDrySubStatus`](#amsdrysubstatus)

##### `impl Copy for AmsDrySubStatus`

##### `impl Debug for AmsDrySubStatus`

- <span id="amsdrysubstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsDrySubStatus`

##### `impl PartialEq for AmsDrySubStatus`

- <span id="amsdrysubstatus-partialeq-eq"></span>`fn eq(&self, other: &AmsDrySubStatus) -> bool` — [`AmsDrySubStatus`](#amsdrysubstatus)

### `AmsFilamentStep`

```rust
enum AmsFilamentStep {
    Idle,
    Pause,
    HeatNozzle,
    CutFilament,
    PullCurrFilament,
    PushNewFilament,
    GrabNewFilament,
    PurgeOldFilament,
    CheckPosition,
    SwitchExtruder,
    SwitchHotend,
    AmsFilaCooling,
    PushSwitcherFila,
    PullSwitcherFila,
    SwitcherSwitch,
    BatchPullFila,
    NestingPrintTool,
    PurgeFilament,
    PurgeRemainFilament,
    Unknown(i64),
}
```

Per-slot filament-change step code. Mirrors BambuStudio's `DevFilamentStep` enum
(`DevDefs.h`) — used to type `AmsStatusReport.cfs`. `CheckPosition` covers both `0x08`
wire values (`STEP_CHECK_POSITION`/`STEP_CONFIRM_EXTRUDED` share the same discriminant in
the source enum). `Unknown` preserves any other raw value rather than failing to decode.

#### Variants

- **`Idle`**

  No filament-change activity in progress.

- **`Pause`**

  Change sequence paused.

- **`HeatNozzle`**

  Heating the nozzle before the change.

- **`CutFilament`**

  Cutting the current filament.

- **`PullCurrFilament`**

  Retracting the current filament out of the toolhead.

- **`PushNewFilament`**

  Feeding the new filament toward the toolhead.

- **`GrabNewFilament`**

  Grabbing the new filament at the AMS slot.

- **`PurgeOldFilament`**

  Purging leftover old filament from the nozzle.

- **`CheckPosition`**

  Verifying filament position (wire value `0x08`, shared with `STEP_CONFIRM_EXTRUDED`).

- **`SwitchExtruder`**

  Switching to a different extruder (IDEX).

- **`SwitchHotend`**

  Switching to a different hotend (tool-changer).

- **`AmsFilaCooling`**

  Cooling the filament inside the AMS unit.

- **`PushSwitcherFila`**

  Pushing filament into the tool-changer switcher.

- **`PullSwitcherFila`**

  Pulling filament out of the tool-changer switcher.

- **`SwitcherSwitch`**

  Switching the tool-changer's active position.

- **`BatchPullFila`**

  Pulling several filaments back in one batch (BambuStudio: "Batch pull back the filaments").

- **`NestingPrintTool`**

  Nesting the print tool (BambuStudio: "Nesting PrintTool").

- **`PurgeFilament`**

  Purging filament (BambuStudio: "Purge filament").

- **`PurgeRemainFilament`**

  Purging residual filament (BambuStudio: "Purge Residual Filament").

- **`Unknown`**

  Any wire value not covered by a named variant, preserved verbatim.

#### Trait Implementations

##### `impl Clone for AmsFilamentStep`

- <span id="amsfilamentstep-clone"></span>`fn clone(&self) -> AmsFilamentStep` — [`AmsFilamentStep`](#amsfilamentstep)

##### `impl Copy for AmsFilamentStep`

##### `impl Debug for AmsFilamentStep`

- <span id="amsfilamentstep-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for AmsFilamentStep`

- <span id="amsfilamentstep-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsFilamentStep`

##### `impl Eq for AmsFilamentStep`

##### `impl Hash for AmsFilamentStep`

- <span id="amsfilamentstep-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AmsFilamentStep`

- <span id="amsfilamentstep-partialeq-eq"></span>`fn eq(&self, other: &AmsFilamentStep) -> bool` — [`AmsFilamentStep`](#amsfilamentstep)

##### `impl Serialize for AmsFilamentStep`

- <span id="amsfilamentstep-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsTaskRunStatus`

```rust
enum AmsTaskRunStatus {
    Normal,
    Abnormal,
    Unknown(u8),
}
```

The AMS task run status in bits 0-3 of `ams.stat`.

Mirrors BambuStudio's `DevAmsTaskRunStatus` (`DeviceCore/DevDefs.h`), which only names `0` and
`1`; BambuStudio uses `Abnormal` to offer a filament-change retry.

#### Variants

- **`Normal`**

  No fault (value `0`).

- **`Abnormal`**

  The running AMS task faulted (value `1`).

- **`Unknown`**

  Any other value of the four bits, preserved verbatim.

#### Trait Implementations

##### `impl Clone for AmsTaskRunStatus`

- <span id="amstaskrunstatus-clone"></span>`fn clone(&self) -> AmsTaskRunStatus` — [`AmsTaskRunStatus`](#amstaskrunstatus)

##### `impl Copy for AmsTaskRunStatus`

##### `impl Debug for AmsTaskRunStatus`

- <span id="amstaskrunstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsTaskRunStatus`

##### `impl Hash for AmsTaskRunStatus`

- <span id="amstaskrunstatus-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AmsTaskRunStatus`

- <span id="amstaskrunstatus-partialeq-eq"></span>`fn eq(&self, other: &AmsTaskRunStatus) -> bool` — [`AmsTaskRunStatus`](#amstaskrunstatus)

### `AmsTrayPrintStatus`

```rust
enum AmsTrayPrintStatus {
    Idle,
    Using,
    RefillBackup,
    Unknown(i64),
}
```

What the AMS is doing with a tray, from the tray's `print_status`.

Mirrors BambuStudio's `DevAmsTray::PrintStatus` (`DeviceCore/DevFilaSystem.h`), which
reads the value as an integer and treats a tray that doesn't report it (older firmware) as
not known, not as `Idle`; that is `None` on [`AmsTray::print_status`](#amstray). BambuStudio's dryer
logic reads anything but `Idle` as the tray being in use for a print (`DevDryer::IsInPrintUse`).
Single-source: ha-bambulab's `MOCK-H3C.json` and `MOCK-P3C.json` carry `"print_status": 0`
on their trays, which fits `Idle` but shows no other value.

#### Variants

- **`Idle`**

  Not in use (wire `0`).

- **`Using`**

  Feeding the print (wire `1`).

- **`RefillBackup`**

  Waiting as a refill backup for another tray (wire `2`).

- **`Unknown`**

  Any other wire value, preserved verbatim.

#### Trait Implementations

##### `impl Clone for AmsTrayPrintStatus`

- <span id="amstrayprintstatus-clone"></span>`fn clone(&self) -> AmsTrayPrintStatus` — [`AmsTrayPrintStatus`](#amstrayprintstatus)

##### `impl Copy for AmsTrayPrintStatus`

##### `impl Debug for AmsTrayPrintStatus`

- <span id="amstrayprintstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for AmsTrayPrintStatus`

- <span id="amstrayprintstatus-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsTrayPrintStatus`

##### `impl Eq for AmsTrayPrintStatus`

##### `impl Hash for AmsTrayPrintStatus`

- <span id="amstrayprintstatus-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AmsTrayPrintStatus`

- <span id="amstrayprintstatus-partialeq-eq"></span>`fn eq(&self, other: &AmsTrayPrintStatus) -> bool` — [`AmsTrayPrintStatus`](#amstrayprintstatus)

##### `impl Serialize for AmsTrayPrintStatus`

- <span id="amstrayprintstatus-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsUnitModel`

```rust
enum AmsUnitModel {
    ExternalSpool,
    Ams,
    AmsLite,
    Ams2Pro,
    AmsHt,
    AmsLiteMixed,
    Ams3H,
    Ams3P,
}
```

Which physical AMS accessory is attached, decoded from `info` bits 0–3.

**A property of the accessory, not of the host printer.** The quirks engine answers questions
about the printer; this answers questions about the box plugged into it, and the two are
orthogonal. Remote drying in particular needs *both* gates to pass: an AMS that physically has
a heater (here) and a printer whose firmware acts on the command rather than acking and
discarding it (`ModelQuirks::ams_remote_drying_support`). BambuStudio writes the same pair out
longhand at `Widgets/AMSControl.cpp`.

Do not infer any of this from `ams_id`: `0..=3` is shared by the original AMS, the AMS Lite and
the AMS 2 Pro, and only the last of those can dry.

Wire numbering matches BambuStudio's `DevAmsType` (`DevDefs.h`), which casts these four
bits straight to it (`DevFilaSystem.cpp`). bambuddy reaches the same taxonomy by an
independent route — the `info` module-name prefix, `"ams"`/`"n3f"`/`"n3s"`
(`bambu_mqtt.py`) — and ha-bambulab spells out the full prefix map (`ams/N`,
`ams_f1/N`, `n3f/N`, `n3s/N`).

#### Variants

- **`ExternalSpool`**

  External spool / no unit. Wire value `0` (BambuStudio `EXT_SPOOL`).

- **`Ams`**

  The original 4-slot AMS. Wire value `1`. **No drying chamber.**

- **`AmsLite`**

  AMS Lite, as shipped with the A1 series. Wire value `2`. No drying chamber.

- **`Ams2Pro`**

  AMS 2 Pro. Wire value `3` (BambuStudio `N3F`). 4 slots, dries.

- **`AmsHt`**

  AMS-HT. Wire value `4` (BambuStudio `N3S`). Single slot, dries, higher ceiling.

- **`AmsLiteMixed`**

  AMS Lite variant for N9. Wire value `5` (BambuStudio `AMS_LITE_MIXED`). No drying chamber.

- **`Ams3H`**

  The H3C's built-in AMS 3H. Wire value `6` (BambuStudio `ZMULTI_A`). Nine slots, humidity
  reported as a percentage, and drying **per zone** rather than per unit: see
  [`AmsUnit::zone_info`](#amsunit) and [`AmsUnit::supports_drying`](#amsunit).

- **`Ams3P`**

  The P3C's AMS 3P, unit id `33` with seven slots. Wire value `7`. BambuStudio's type for
  it is `ZMULTI_B` and its display name is "AMS-3P".
  
  It has no feeder motor: BambuStudio's `devAmsTypeUtil::CanAutoFeed` is false for it, so its
  filament reaches the hotend only when fed by hand. It cannot dry by itself: its one
  reported zone holds all seven slots, and a zone dries only with exactly two (BambuStudio
  `DevAmsZone::SupportDrying`). The P3C's separate `ht` module dries.

#### Implementations

- <span id="amsunitmodel-from-wire"></span>`fn from_wire(value: u8) -> Option<Self>`

  Decodes a raw `info` bits 0–3 value, or `None` for a unit type this crate doesn't know.

  An unknown value is deliberately not folded onto a neighbouring variant — firmware has
  added unit types before ([`AmsLiteMixed`](#amsunitmodel) being the most recent), and
  guessing a capability for one is how a drying command reaches a unit that can't dry. Read
  [`AmsUnit::ams_type`](#amsunit) for the raw value when this returns `None`.

- <span id="amsunitmodel-supports-drying"></span>`fn supports_drying(self) -> bool`

  Returns true if this unit has a drying chamber at all.

  True for [`Ams2Pro`](#amsunitmodel) and [`AmsHt`](#amsunitmodel) only. The original AMS and
  both AMS Lite variants have no heater, so a drying command addressed to one cannot do
  anything. **False for [`Ams3H`](#amsunitmodel) and [`Ams3P`](#amsunitmodel) because the type
  alone doesn't settle it**: they dry only in a zone with exactly two slots, which
  [`AmsUnit::supports_drying`](#amsunit) reads from the reported zones. Confirmed by BambuStudio (`Widgets/AMSItem.hpp`,
  `support_drying() { return ams_type == N3S || ams_type == N3F; }`) and independently by
  bambuddy (`print_scheduler.py`, `if module_type not in ("n3f", "n3s"): skip`).

- <span id="amsunitmodel-const-dry-duration-hours-range"></span>`const DRY_DURATION_HOURS_RANGE: (u32, u32)`

- <span id="amsunitmodel-dry-temp-range"></span>`fn dry_temp_range(self) -> Option<(u32, u32)>`

  Inclusive `(min, max)` drying-chamber temperature range in °C, or `None` if this unit
  cannot dry.

  `(45, 65)` for the AMS 2 Pro, `(45, 85)` for the AMS-HT and the AMS 3H. **Both bounds are real** —
  BambuStudio refuses a temperature below the minimum just as it refuses one above the
  maximum (`AMSDryControl.cpp`), so a caller clamping only the ceiling still
  publishes values the vendor's own client rejects.

- <span id="amsunitmodel-slot-count"></span>`fn slot_count(self) -> Option<u8>`

  Spool slots this unit type has, or `None` where the type alone doesn't determine it.

  `1` for the AMS-HT, `4` for the original AMS, AMS Lite and AMS 2 Pro, `9` for the
  [`Ams3H`](#amsunitmodel) (nine trays in the H3C capture; bambuddy's `tray_ids.py` agrees),
  `7` for the [`Ams3P`](#amsunitmodel) (seven trays in bambuddy's P3C capture, firmware
  01.01.00.00; BambuStudio's `DevDryer.cpp` `s_module_profiles` also gives 7 host slots).
  `None` for [`ExternalSpool`](#amsunitmodel) and
  [`AmsLiteMixed`](#amsunitmodel): upstream has no static answer for those and falls
  back to the observed tray count (BambuStudio `DevAms::GetSlotCount`), so count
  [`AmsUnit::tray`](#amsunit) rather than trusting a number invented here. BambuStudio has no static
  answer for the AMS 3H or AMS 3P either; the 9 and 7 are this crate's, from the captures.

#### Trait Implementations

##### `impl Clone for AmsUnitModel`

- <span id="amsunitmodel-clone"></span>`fn clone(&self) -> AmsUnitModel` — [`AmsUnitModel`](#amsunitmodel)

##### `impl Copy for AmsUnitModel`

##### `impl Debug for AmsUnitModel`

- <span id="amsunitmodel-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsUnitModel`

##### `impl PartialEq for AmsUnitModel`

- <span id="amsunitmodel-partialeq-eq"></span>`fn eq(&self, other: &AmsUnitModel) -> bool` — [`AmsUnitModel`](#amsunitmodel)

### `DryBlockReason`

```rust
enum DryBlockReason {
    PrinterBusy,
    InsufficientPower,
    AmsBusy,
    FilamentAtOutlet,
    AlreadyStarting,
    Unsupported2dMode,
    AlreadyDrying,
    FirmwareUpgrading,
    ExternalPowerRequired,
    StoppingDrying,
    FilamentAtOutletManualUnload,
    Other(i32),
}
```

Why the firmware will not, or did not, start a drying cycle — one entry of `dry_sf_reason`.

**`dry_sf_reason` is a list of independent codes, not a bitmask.** `reference/05_materials_ams.md`
described it as one for a while and listed only `1` and `8`, whose reading as bit positions was
a coincidence; the field is an enumerated code list, which is why it deserializes as
`Vec<i32>`.

Codes from BambuStudio's `DevAms::CannotDryReason` (`DevFilaSystem.h`), which has eleven
members; bambuddy's `DRY_SF_REASON_MESSAGES` (`backend/app/services/drying_preflight.py`)
agrees on `0`-`8` and omits `9` and `10`. The user-action split is bambuddy's — see
[`needs_user_action`](#dryblockreason).

#### Variants

- **`PrinterBusy`**

  `0` — the printer is busy.

- **`InsufficientPower`**

  `1` — insufficient power: too many AMS units drying at once, or an external PSU is
  required. Needs the user to change something.

- **`AmsBusy`**

  `2` — the AMS is busy.

- **`FilamentAtOutlet`**

  `3` — filament is sitting at the AMS outlet and must be retracted first. Needs the user.

- **`AlreadyStarting`**

  `4` — a drying cycle on this AMS is already starting.

- **`Unsupported2dMode`**

  `5` — not supported in 2D mode.

- **`AlreadyDrying`**

  `6` — the AMS is already drying.

- **`FirmwareUpgrading`**

  `7` — the AMS firmware is upgrading.

- **`ExternalPowerRequired`**

  `8` — the external AMS power adapter must be plugged in. Needs the user.

- **`StoppingDrying`**

  `9` — a drying cycle is being ended.
  
  BambuStudio's `ClosingAmsDrying`. It has no message of its own there: the dialog falls back
  to "System is busy" and asks to wait a few seconds (`AMSDryControl.cpp`).

- **`FilamentAtOutletManualUnload`**

  `10` — filament is at the AMS outlet and must be unloaded by hand before drying.
  
  Needs the user. BambuStudio's `FilamentAtAmsOutletManualUnload`, whose message asks for a manual
  unload (`AMSDryControl.cpp`), unlike `3`, where Studio offers an unload button.

- **`Other`**

  A code this crate doesn't know — newer firmware may add reasons, and folding one onto a
  neighbouring variant would report a wrong cause with full confidence.

#### Implementations

- <span id="dryblockreason-from-code"></span>`fn from_code(code: i32) -> Self`

  Decodes one raw `dry_sf_reason` entry.

- <span id="dryblockreason-code"></span>`fn code(self) -> i32`

  The raw wire code this reason decodes from.

- <span id="dryblockreason-needs-user-action"></span>`fn needs_user_action(self) -> bool`

  Returns true if clearing this needs the user to physically do something.

  This is the distinction that decides a caller's behavior: retry in a moment, or stop and
  surface a message. True for [`InsufficientPower`](#dryblockreason) and
  [`ExternalPowerRequired`](#dryblockreason) (bambuddy's
  `POWER_REASON_CODES = {1, 8}`), for [`FilamentAtOutlet`](#dryblockreason)
  (`RETRACT_REASON_CODE = 3`), and for
  [`FilamentAtOutletManualUnload`](#dryblockreason), which bambuddy doesn't
  know; every other known reason clears on its own.

  [`Other`](#dryblockreason) returns `false` — an unknown reason is reported as transient
  because that is the reading that keeps a caller retrying rather than permanently refusing
  on a code that may be benign.

#### Trait Implementations

##### `impl Clone for DryBlockReason`

- <span id="dryblockreason-clone"></span>`fn clone(&self) -> DryBlockReason` — [`DryBlockReason`](#dryblockreason)

##### `impl Copy for DryBlockReason`

##### `impl Debug for DryBlockReason`

- <span id="dryblockreason-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for DryBlockReason`

- <span id="dryblockreason-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for DryBlockReason`

##### `impl PartialEq for DryBlockReason`

- <span id="dryblockreason-partialeq-eq"></span>`fn eq(&self, other: &DryBlockReason) -> bool` — [`DryBlockReason`](#dryblockreason)

##### `impl ToString for DryBlockReason`

- <span id="dryblockreason-tostring-to-string"></span>`fn to_string(&self) -> String`

### `DryingStartResult`

```rust
enum DryingStartResult {
    Started,
    Refused(DryBlockReason),
    Pending,
}
```

What a unit or zone did with a drying start, from [`AmsUnit::drying_start_result`](#amsunit).

#### Variants

- **`Started`**

  The start took effect: the status is [`Checking`](#amsdrystatus) or
  [`Drying`](#amsdrystatus).

- **`Refused`**

  The unit reports a reason it won't dry, the one most worth showing if there are several.
  
  Never [`AlreadyStarting`](#dryblockreason) or
  [`AlreadyDrying`](#dryblockreason): after a start those mean that it worked,
  and that the unit can't take another one. That reading is inferred from the names, not from
  a capture.

- **`Pending`**

  Nothing reported yet shows either.
  
  [`Cooling`](#amsdrystatus) and [`Stopping`](#amsdrystatus) are here
  because they belong to an earlier cycle that is ending. So is every status that isn't a
  start, [`Error`](#amsdrystatus) and
  [`HeaterOutOfControl`](#amsdrystatus) included: read
  [`AmsUnit::dry_status`](#amsunit) for those. P1 firmware reports no reasons at all, so a refused start
  stays here.

#### Trait Implementations

##### `impl Clone for DryingStartResult`

- <span id="dryingstartresult-clone"></span>`fn clone(&self) -> DryingStartResult` — [`DryingStartResult`](#dryingstartresult)

##### `impl Copy for DryingStartResult`

##### `impl Debug for DryingStartResult`

- <span id="dryingstartresult-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DryingStartResult`

##### `impl PartialEq for DryingStartResult`

- <span id="dryingstartresult-partialeq-eq"></span>`fn eq(&self, other: &DryingStartResult) -> bool` — [`DryingStartResult`](#dryingstartresult)

### `FilamentSwitchInlet`

```rust
enum FilamentSwitchInlet {
    InA,
    InB,
}
```

Which Filament Track Switch inlet an AMS unit feeds through.

The FTS is an accessory that lets one AMS feed either printer nozzle through a shared switch,
instead of being wired to a fixed extruder. A unit routed this way reports `0xE`
("not fixed") for its extruder assignment, and the inlet below is the only thing that says
which physical nozzle it actually reaches.

An enum rather than a bare `u8` because the wire values (`0` = In-B, `1` = In-A) are inverted
relative to how the inlets read alphabetically, and every prior attempt to remember that from
a bare integer is a bug waiting to happen.

#### Variants

- **`InA`**

  Inlet In-A. Wire value `1`.

- **`InB`**

  Inlet In-B. Wire value `0`.

#### Trait Implementations

##### `impl Clone for FilamentSwitchInlet`

- <span id="filamentswitchinlet-clone"></span>`fn clone(&self) -> FilamentSwitchInlet` — [`FilamentSwitchInlet`](#filamentswitchinlet)

##### `impl Copy for FilamentSwitchInlet`

##### `impl Debug for FilamentSwitchInlet`

- <span id="filamentswitchinlet-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FilamentSwitchInlet`

##### `impl PartialEq for FilamentSwitchInlet`

- <span id="filamentswitchinlet-partialeq-eq"></span>`fn eq(&self, other: &FilamentSwitchInlet) -> bool` — [`FilamentSwitchInlet`](#filamentswitchinlet)

### `VirtualTray`

```rust
type VirtualTray = AmsTray;
```

External spool holder: `vt_tray` on single-nozzle models, each `vir_slot` entry on IDEX.

Its wire schema is an AMS tray's, so it is the same type, with the same fields, accessors and
merge. `id` is the holder's address (`"254"`/`"255"`), or empty if a push omitted it.

