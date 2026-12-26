*[bambino](../index.md) / [types](index.md)*

---

# Module `types`

# Types & Telemetry Schemas

Shared data types used across the crate — most importantly [`PrinterTelemetry`](telemetry/report/index.md#printertelemetry),
the deserialized form of the JSON state reports the printer pushes over MQTT.
Also includes [`VersionInfo`](version/index.md#versioninfo) for firmware version queries and AMS/device
sub-structures like [`AmsTray`](telemetry/ams/index.md#amstray), [`DeviceTelemetry`](telemetry/device/index.md#devicetelemetry), and [`ExtruderInfo`](telemetry/device/index.md#extruderinfo).

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`control`](control/index.md) | mod | Closed sets of control values shared by the command builders, the telemetry decoders and `PrinterClient`. |
| [`drying`](drying/index.md) | mod | # Filament Drying Presets |
| [`telemetry`](telemetry/index.md) | mod | # State Telemetry Payload Schemas |
| [`version`](version/index.md) | mod | Firmware version information returned by the `get_version` command. |

## Modules

- [`control`](control/index.md) — Closed sets of control values shared by the command builders, the telemetry decoders and `PrinterClient`.
- [`drying`](drying/index.md) — # Filament Drying Presets
- [`telemetry`](telemetry/index.md) — # State Telemetry Payload Schemas
- [`version`](version/index.md) — Firmware version information returned by the `get_version` command.


---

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

Returned by [`DryingMaterial::generic_filament`](drying/index.md#dryingmaterial). It carries what `ams_filament_setting`
needs to describe a tray whose filament is a plain material rather than a branded one.

**No `setting_id`, deliberately.** BambuStudio's "Generic X @BBL ..." profiles carry a
model- and nozzle-specific `setting_id` (Generic PLA is `GFSL99_04` for "@BBL A1",
`GFSL99_10` for "@BBL P1P" and `GFSL99_05` for "@BBL A1 0.2 nozzle"), which would need a
per-model, per-nozzle table that changes every Studio release. The firmware accepts the key's
absence (see [`TrayFilamentDetails::setting_id`](../mqtt/commands/index.md)),
so [`spec`](drying/index.md#genericfilament) plus default details omits it.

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

- <span id="genericfilament-spec"></span>`const fn spec(&self) -> FilamentSpec<'static>` — [`FilamentSpec`](../mqtt/commands/ams/index.md#filamentspec)

  The [`FilamentSpec`](../mqtt/commands/ams/index.md#filamentspec) that `PrinterClient::set_tray_filament` takes for this preset.

#### Trait Implementations

##### `impl Clone for GenericFilament`

- <span id="genericfilament-clone"></span>`fn clone(&self) -> GenericFilament` — [`GenericFilament`](drying/index.md#genericfilament)

##### `impl Copy for GenericFilament`

##### `impl Debug for GenericFilament`

- <span id="genericfilament-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for GenericFilament`

##### `impl PartialEq for GenericFilament`

- <span id="genericfilament-partialeq-eq"></span>`fn eq(&self, other: &GenericFilament) -> bool` — [`GenericFilament`](drying/index.md#genericfilament)

### `CalibrationOption`

```rust
struct CalibrationOption();
```

Bitmask flags for selecting hardware calibration routines [REF-MQTT-LIFECYCLE].

Combine flags with `|` (or collect an iterator of them) to trigger several routines at once,
e.g. `CalibrationOption::BED_LEVELING | CalibrationOption::VIBRATION_COMPENSATION`. Only the
named constants can be built, so a value never carries bits no routine owns.

#### Implementations

- <span id="calibrationoption-const-bed-leveling"></span>`const BED_LEVELING: Self`

- <span id="calibrationoption-const-vibration-compensation"></span>`const VIBRATION_COMPENSATION: Self`

- <span id="calibrationoption-const-motor-noise-cancellation"></span>`const MOTOR_NOISE_CANCELLATION: Self`

- <span id="calibrationoption-const-nozzle-height"></span>`const NOZZLE_HEIGHT: Self`

- <span id="calibrationoption-const-heatbed-thermal"></span>`const HEATBED_THERMAL: Self`

- <span id="calibrationoption-empty"></span>`const fn empty() -> Self`

  No routines.

- <span id="calibrationoption-bits"></span>`const fn bits(self) -> u32`

  The wire `option` bitmask.

- <span id="calibrationoption-contains"></span>`const fn contains(self, other: Self) -> bool`

  Whether every routine in `other` is also in `self`.

- <span id="calibrationoption-is-empty"></span>`const fn is_empty(self) -> bool`

  Whether no routine is selected.

#### Trait Implementations

##### `impl BitOr for CalibrationOption`

- <span id="calibrationoption-bitor-type-output"></span>`type Output = CalibrationOption`

- <span id="calibrationoption-bitor"></span>`fn bitor(self, rhs: Self) -> Self`

##### `impl BitOrAssign for CalibrationOption`

- <span id="calibrationoption-bitorassign-bitor-assign"></span>`fn bitor_assign(&mut self, rhs: Self)`

##### `impl Clone for CalibrationOption`

- <span id="calibrationoption-clone"></span>`fn clone(&self) -> CalibrationOption` — [`CalibrationOption`](control/index.md#calibrationoption)

##### `impl Copy for CalibrationOption`

##### `impl Debug for CalibrationOption`

- <span id="calibrationoption-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for CalibrationOption`

- <span id="calibrationoption-default"></span>`fn default() -> CalibrationOption` — [`CalibrationOption`](control/index.md#calibrationoption)

##### `impl Eq for CalibrationOption`

##### `impl FromIterator<CalibrationOption> for CalibrationOption`

- <span id="calibrationoption-fromiterator-from-iter"></span>`fn from_iter<I: IntoIterator<Item = CalibrationOption>>(iter: I) -> Self`

##### `impl Hash for CalibrationOption`

- <span id="calibrationoption-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for CalibrationOption`

- <span id="calibrationoption-partialeq-eq"></span>`fn eq(&self, other: &CalibrationOption) -> bool` — [`CalibrationOption`](control/index.md#calibrationoption)

### `AirPurifierTelemetry`

```rust
struct AirPurifierTelemetry {
    pub kind: Option<i32>,
    pub pm: Option<i32>,
    pub gear: Option<i32>,
    pub rpm: Option<i32>,
}
```

Air purifier (APS) state from `device.aps`, per BambuStudio's `DevAirPurifier.cpp`.

Leaves out the filter fields (`f_type`, `f_use`, `f_to`) only ha-bambulab reports.

#### Fields

- **`kind`**: `Option<i32>`

  Accessory type code (`type` on the wire); meaning unrecorded.

- **`pm`**: `Option<i32>`

  Particulate reading (`pm`); unit unrecorded.

- **`gear`**: `Option<i32>`

  Gear code (`gear`); decode with [`AirPurifierTelemetry::purifier_gear`](telemetry/device/index.md#airpurifiertelemetry).

- **`rpm`**: `Option<i32>`

  Fan speed (`rpm`).

#### Implementations

- <span id="airpurifiertelemetry-purifier-gear"></span>`fn purifier_gear(&self) -> Option<PurifierGear>` — [`PurifierGear`](../mqtt/commands/hardware/index.md#purifiergear)

  The reported gear as a [`PurifierGear`](../mqtt/commands/hardware/index.md#purifiergear); `None` when absent or not a code BambuStudio defines.

#### Trait Implementations

##### `impl Clone for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-clone"></span>`fn clone(&self) -> AirPurifierTelemetry` — [`AirPurifierTelemetry`](telemetry/device/index.md#airpurifiertelemetry)

##### `impl Debug for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-default"></span>`fn default() -> AirPurifierTelemetry` — [`AirPurifierTelemetry`](telemetry/device/index.md#airpurifiertelemetry)

##### `impl Deserialize<'de> for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AirPurifierTelemetry`

##### `impl Eq for AirPurifierTelemetry`

##### `impl PartialEq for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-partialeq-eq"></span>`fn eq(&self, other: &AirPurifierTelemetry) -> bool` — [`AirPurifierTelemetry`](telemetry/device/index.md#airpurifiertelemetry)

##### `impl Serialize for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AirductCollection`

```rust
struct AirductCollection {
    pub parts: Option<Vec<AirductPart>>,
    pub mode_cur: Option<i32>,
    pub mode_list: Option<Vec<AirductModeListEntry>>,
}
```

Climate parts collection nested within `device` parameters.

#### Fields

- **`parts`**: `Option<Vec<AirductPart>>`

  Array of active climate routing nodes (heaters, dampers, supplementary fans) [REF-CLIM-FANS].
  
  `Option<Vec<_>>` for the same absent-vs-present-empty reason as `NozzleCollection.info`
  — see its doc comment.

- **`mode_cur`**: `Option<i32>`

  Currently active airduct mode (0 cooling, 1 heating, 2 exhaust, 3 full cooling; see `AirductMode`).

- **`mode_list`**: `Option<Vec<AirductModeListEntry>>`

  List of airduct modes available on this model.
  
  `Option<Vec<_>>` for the same absent-vs-present-empty reason as `NozzleCollection.info`
  — see its doc comment.

#### Implementations

- <span id="airductcollection-part-percent"></span>`fn part_percent(&self, id: u32) -> Option<u8>`

  The speed of the fan reported as part `id`, as a percentage (0-100).

  Two wire shapes, both real, and the fix for each broke the other once (#31, then #184),
  so order matters:

  1. A negative state is a firmware sentinel for "off/unknown" and reads `None`. It must be
     rejected *before* the mask, since `-1 & 0xFF == 255`, which would clamp to a bogus 100%.
  2. A non-negative state may be bit-packed, with the percentage in the low byte and flags
     above it. BambuStudio's `DevFan::ParseV3_0` applies `get_flag_bits(state, 0, 8)`
     unconditionally to every airduct part, and bambuddy independently does the same
     `int(part["state"]) & 0xFF`. Without the mask a packed `306` clamps to 100 instead of
     decoding to its real 50.

- <span id="airductcollection-fan-control"></span>`fn fan_control(&self, id: u32) -> Option<AirductFanControl>` — [`AirductFanControl`](telemetry/device/index.md#airductfancontrol)

  Who controls the fan reported as part `id` in the current `modeCur`.

  Follows BambuStudio's `FanControlNew::update_mode` (`Widgets/FanControl.cpp`): a fan in
  the current mode's `off` list is [`Off`](telemetry/device/index.md#airductfancontrol), one absent from its
  `ctrl` list is [`Auto`](telemetry/device/index.md#airductfancontrol), any other is
  [`Controllable`](telemetry/device/index.md#airductfancontrol), and a negative `modeCur` leaves every
  fan controllable. An absent list counts as empty, as in Studio. Ids are compared by fan
  port (`id >> 4`), the shift `DevFan::ParseV3_0` applies to both `parts[].id` and the lists.

  `None` when `modeCur` is unknown or no `modeList` entry matches it: this crate does not
  guess there, where Studio would default the fan to Auto.

  `PrinterClient::set_fan_speed` does not check this; an `M106` to an `Off` or `Auto` fan
  is ignored by the firmware.

#### Trait Implementations

##### `impl Clone for AirductCollection`

- <span id="airductcollection-clone"></span>`fn clone(&self) -> AirductCollection` — [`AirductCollection`](telemetry/device/index.md#airductcollection)

##### `impl Debug for AirductCollection`

- <span id="airductcollection-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for AirductCollection`

- <span id="airductcollection-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AirductCollection`

##### `impl Serialize for AirductCollection`

- <span id="airductcollection-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AirductModeListEntry`

```rust
struct AirductModeListEntry {
    pub mode_id: i32,
    pub ctrl: Option<Vec<u32>>,
    pub off: Option<Vec<u32>>,
}
```

Entry in the airduct mode availability list reported by the printer.

#### Fields

- **`mode_id`**: `i32`

  Mode identifier (0 cooling, 1 heating, 2 exhaust, 3 full cooling; see `AirductMode`).

- **`ctrl`**: `Option<Vec<u32>>`

  Raw part ids (as in [`AirductPart::id`](telemetry/device/index.md#airductpart)) whose fan the user controls in this mode.
  
  A fan in neither this list nor [`off`](telemetry/device/index.md#airductmodelistentry) runs under firmware control. Read
  through [`AirductCollection::fan_control`](telemetry/device/index.md#airductcollection).

- **`off`**: `Option<Vec<u32>>`

  Raw part ids whose fan this mode holds off. Read through [`AirductCollection::fan_control`](telemetry/device/index.md#airductcollection).

#### Trait Implementations

##### `impl Clone for AirductModeListEntry`

- <span id="airductmodelistentry-clone"></span>`fn clone(&self) -> AirductModeListEntry` — [`AirductModeListEntry`](telemetry/device/index.md#airductmodelistentry)

##### `impl Debug for AirductModeListEntry`

- <span id="airductmodelistentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AirductModeListEntry`

- <span id="airductmodelistentry-default"></span>`fn default() -> AirductModeListEntry` — [`AirductModeListEntry`](telemetry/device/index.md#airductmodelistentry)

##### `impl Deserialize<'de> for AirductModeListEntry`

- <span id="airductmodelistentry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AirductModeListEntry`

##### `impl Serialize for AirductModeListEntry`

- <span id="airductmodelistentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AirductPart`

```rust
struct AirductPart {
    pub id: u32,
    pub state: Option<i32>,
}
```

Represents an individual auxiliary routing component.

#### Fields

- **`id`**: `u32`

  Part index matching hardware configurations (e.g., `160` for the second
  auxiliary fan on X2D/P2S, port 10).

- **`state`**: `Option<i32>`

  The active operating speed percentage (`0` to `100`) or damper direction flag.

#### Trait Implementations

##### `impl Clone for AirductPart`

- <span id="airductpart-clone"></span>`fn clone(&self) -> AirductPart` — [`AirductPart`](telemetry/device/index.md#airductpart)

##### `impl Debug for AirductPart`

- <span id="airductpart-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for AirductPart`

- <span id="airductpart-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AirductPart`

##### `impl Serialize for AirductPart`

- <span id="airductpart-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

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
  [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`](telemetry/ams/index.md#amsunitmodel).

- **`dry_filament`**: `Option<String>`

  Filament type string for the active drying profile (e.g. "PA-CF").

#### Trait Implementations

##### `impl Clone for AmsDrySetting`

- <span id="amsdrysetting-clone"></span>`fn clone(&self) -> AmsDrySetting` — [`AmsDrySetting`](telemetry/ams/index.md#amsdrysetting)

##### `impl Debug for AmsDrySetting`

- <span id="amsdrysetting-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsDrySetting`

- <span id="amsdrysetting-default"></span>`fn default() -> AmsDrySetting` — [`AmsDrySetting`](telemetry/ams/index.md#amsdrysetting)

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

  The AMS-wide status word, read with [`task_run_status`](telemetry/ams/index.md#amsstatusreport).
  
  BambuStudio reads it as an integer (`m_ams_stat`, `DevFilaSystemParser::ParseV1_0`) and
  decodes only bits 0-3. Not the same field as `print.ams_status` or a nozzle's `stat`.

- **`cfs_m`**: `Option<Vec<Vec<AmsFilamentStep>>>`

  Filament-change steps per changing slot, one row each: the multi-slot counterpart of
  [`cfs`](telemetry/ams/index.md#amsstatusreport), with the same step codes. Read it with
  [`filament_change_steps`](telemetry/ams/index.md#amsstatusreport).
  
  Single-source (BambuStudio's `m_filament_change_steps_multi`, `ParseV1_0`); the only
  captures (ha-bambulab `MOCK-H3C.json`, `MOCK-P3C.json`) carry `"cfs_m": []`, so no row has
  been seen on the wire.

- **`csl`**: `Option<Vec<i32>>`

  The slots currently changing filament, as the firmware encodes them; read with
  [`changing_slots`](telemetry/ams/index.md#amsstatusreport). Newer firmware's spelling of
  [`cs`](telemetry/ams/index.md#amsstatusreport), and BambuStudio prefers it when both are present.
  
  Each entry is `ams_id << 8 | slot`. The captures carry `[8192]` (`0x2000`, unit `32` slot
  `0`) on the H3C and P3C while idle, so that value is observed; BambuStudio's decoding
  (`DevFilaSystem::DecodeFilamentChangingSlot`) is the rest of the evidence.

- **`cs`**: `Option<Vec<i32>>`

  The older spelling of [`csl`](telemetry/ams/index.md#amsstatusreport), used when the push has no `csl` key.

#### Implementations

- <span id="amsstatusreport-task-run-status"></span>`fn task_run_status(&self) -> Option<AmsTaskRunStatus>` — [`AmsTaskRunStatus`](telemetry/ams/index.md#amstaskrunstatus)

  The AMS task run status from bits 0-3 of [`stat`](telemetry/ams/index.md#amsstatusreport), or `None` before it is reported.

- <span id="amsstatusreport-changing-slot-codes"></span>`fn changing_slot_codes(&self) -> &[i32]`

  The raw `ams_id << 8 | slot` entries of the slots changing filament: [`csl`](telemetry/ams/index.md#amsstatusreport) when
  the push carried it, else [`cs`](telemetry/ams/index.md#amsstatusreport), else none (BambuStudio's `csl`-then-`cs` rule).

- <span id="amsstatusreport-changing-slots"></span>`fn changing_slots(&self) -> Vec<(u8, u8)>`

  The `(ams_id, slot)` of each slot changing filament, in the order the firmware lists them.

  Decodes each entry as BambuStudio's `DecodeFilamentChangingSlot` does: the high byte is the
  unit and the low byte the slot, and an entry that names no reported tray that way is tried
  with the bytes swapped. An external spool (`254`/`255`) in the high byte decodes to slot `0`.
  An entry that matches no reported tray, or is negative, is left out, so the list can be
  shorter than [`changing_slot_codes`](telemetry/ams/index.md#amsstatusreport). The unit id is normalized
  (an A2L-attached AMS Lite is `6`).

- <span id="amsstatusreport-filament-change-steps"></span>`fn filament_change_steps(&self, sub_step: usize) -> &[AmsFilamentStep]` — [`AmsFilamentStep`](telemetry/ams/index.md#amsfilamentstep)

  The filament-change steps of the change in progress.

  With more than one slot changing and a [`cfs_m`](telemetry/ams/index.md#amsstatusreport) row for `sub_step` (the
  printer's current sub-step), that row; otherwise [`cfs`](telemetry/ams/index.md#amsstatusreport). This is BambuStudio's
  `DevFilaSystem::GetCurrentFilamentChangeSteps`; it takes the sub-step from the print task,
  so the caller supplies it.

- <span id="amsstatusreport-units"></span>`fn units(&self) -> &[AmsUnit]` — [`AmsUnit`](telemetry/ams/index.md#amsunit)

  The reported units, or an empty slice when the `ams` key was absent.

- <span id="amsstatusreport-unit"></span>`fn unit(&self, ams_id: u8) -> Option<&AmsUnit>` — [`AmsUnit`](telemetry/ams/index.md#amsunit)

  The unit at bus id `ams_id`.

  Ids are held as normalized on ingest (an A2L's AMS Lite is `6`); its physical id `16`
  finds it too.

- <span id="amsstatusreport-tray"></span>`fn tray(&self, ams_id: u8, slot: u8) -> Option<&AmsTray>` — [`AmsTray`](telemetry/ams/index.md#amstray)

  Slot `slot` of the unit at `ams_id`, if both were reported.

#### Trait Implementations

##### `impl Clone for AmsStatusReport`

- <span id="amsstatusreport-clone"></span>`fn clone(&self) -> AmsStatusReport` — [`AmsStatusReport`](telemetry/ams/index.md#amsstatusreport)

##### `impl Debug for AmsStatusReport`

- <span id="amsstatusreport-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsStatusReport`

- <span id="amsstatusreport-default"></span>`fn default() -> AmsStatusReport` — [`AmsStatusReport`](telemetry/ams/index.md#amsstatusreport)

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
  (`"254"`/`"255"`) for a [`VirtualTray`](telemetry/ams/index.md#virtualtray). Sent as a string on the wire; empty if omitted.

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
  ([`NozzleInfo::snow`](telemetry/device/index.md#nozzleinfo)). bambuddy's capture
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

  The slot index parsed from [`id`](telemetry/ams/index.md#amstray), or `None` if it isn't a number.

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
  with no `state` key, which reads as `9` here. Use [`is_loaded`](telemetry/ams/index.md#amstray) to ask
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

- <span id="amstray-clone"></span>`fn clone(&self) -> AmsTray` — [`AmsTray`](telemetry/ams/index.md#amstray)

##### `impl Debug for AmsTray`

- <span id="amstray-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsTray`

- <span id="amstray-default"></span>`fn default() -> AmsTray` — [`AmsTray`](telemetry/ams/index.md#amstray)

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

  The unit's bus id parsed from [`id`](telemetry/ams/index.md#amsunit), or `None` if it isn't a number.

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

  Prefer [`unit_model`](telemetry/ams/index.md#amsunit), which decodes this into [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel) and
  carries the capability accessors. This stays for the one case that cannot serve: reading
  a unit type newer than this crate knows about.

- <span id="amsunit-unit-model"></span>`fn unit_model(&self) -> Option<AmsUnitModel>` — [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel)

  Which physical AMS accessory this unit is, decoded from `info` bits 0–3.

  Use this rather than [`ams_type`](telemetry/ams/index.md#amsunit) to ask whether the unit can dry, how
  many slots it has, or what temperature range its heater accepts — see [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel).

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
  from [`unit_model`](telemetry/ams/index.md#amsunit): `AMS`, `AMS Lite` (both AMS Lite variants, since
  upstream's `DevAms::GetAmsType` folds `AMS_LITE_MIXED` into `AMS_LITE`), `AMS 2 Pro` or
  `AMS HT`. Any other type, or none known, falls back to `AMS`, as upstream does. The
  number counts from 1 within the unit's id block: `id + 1` for a standard unit,
  `id - 127` for an AMS-HT, and `1` for an A2L's AMS Lite, which upstream numbers from its
  physical id 16 rather than the normalized 6.

  `None` only when [`id`](telemetry/ams/index.md#amsunit) isn't a number.

- <span id="amsunit-dry-status"></span>`fn dry_status(&self) -> Option<AmsDryStatus>` — [`AmsDryStatus`](telemetry/ams/index.md#amsdrystatus)

  Drying status from bits 4–7.

- <span id="amsunit-supports-drying"></span>`fn supports_drying(&self) -> Option<bool>`

  Whether this unit can dry: `None` when its type is unknown (no `info`, or a type newer
  than this crate), which is not the same as "can't dry".

  For an [`Ams3H`](telemetry/ams/index.md#amsunitmodel) or [`Ams3P`](telemetry/ams/index.md#amsunitmodel) this is true when
  any reported [`zone`](telemetry/ams/index.md#amsunit) can dry, BambuStudio's `DevAms::SupportDrying`;
  before any zone has been reported it is `false`.

- <span id="amsunit-dry-temp-range"></span>`fn dry_temp_range(&self) -> Option<(u32, u32)>`

  Inclusive drying temperature range in °C, or `None` if the unit can't dry or its type
  is unknown — see [`AmsUnitModel::dry_temp_range`](telemetry/ams/index.md#amsunitmodel).

- <span id="amsunit-extruder-assignment"></span>`fn extruder_assignment(&self) -> Option<u8>`

  Extruder assignment from bits 8–11 (0 = right/main, 1 = left/deputy).
  Returns `None` when `info` is absent or the value is 0xE (uninitialized).

- <span id="amsunit-filament-switch-inlet"></span>`fn filament_switch_inlet(&self) -> Option<FilamentSwitchInlet>` — [`FilamentSwitchInlet`](telemetry/ams/index.md#filamentswitchinlet)

  Filament Track Switch inlet this unit feeds, decoded from `bind_switch_in` (bits 24–27).

  Returns [`FilamentSwitchInlet::InB`](telemetry/ams/index.md#filamentswitchinlet) for `0` and [`FilamentSwitchInlet::InA`](telemetry/ams/index.md#filamentswitchinlet) for `1`;
  `None` for `info` absent, or any other value, which upstream treats as "not bound".

  **Only meaningful when [`extruder_assignment`](telemetry/ams/index.md#amsunit) returns `None`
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

  It covers both cases that [`extruder_assignment`](telemetry/ams/index.md#amsunit) folds into
  `None`: a unit routed through a Filament Track Switch, and one whose assignment the
  firmware has not initialized. The unit alone cannot tell them apart, because
  `bind_switch_in` `0` decodes as [`FilamentSwitchInlet::InB`](telemetry/ams/index.md#filamentswitchinlet). Whether a switch is
  installed is `print.aux` bit 29
  (`PrinterTelemetry::filament_switch_installed`),
  which BambuStudio's `ParseAmsInfo` checks before it reads the inlet.

- <span id="amsunit-dry-sub-status"></span>`fn dry_sub_status(&self) -> Option<AmsDrySubStatus>` — [`AmsDrySubStatus`](telemetry/ams/index.md#amsdrysubstatus)

  Drying sub-status from bits 22–23.

- <span id="amsunit-dry-fan1-status"></span>`fn dry_fan1_status(&self) -> Option<AmsDryFanStatus>` — [`AmsDryFanStatus`](telemetry/ams/index.md#amsdryfanstatus)

  Dry-fan 1 status from bits 18–19. Confirmed against BambuStudio's
  `DevFilaSystem.cpp` (`get_flag_bits(info, 18, 2)`) and independently by
  `bambu-printer-manager`'s `bambutools.py`, an exact match.

- <span id="amsunit-dry-fan2-status"></span>`fn dry_fan2_status(&self) -> Option<AmsDryFanStatus>` — [`AmsDryFanStatus`](telemetry/ams/index.md#amsdryfanstatus)

  Dry-fan 2 status from bits 20–21. Confirmed against BambuStudio's
  `DevFilaSystem.cpp` (`get_flag_bits(info, 20, 2)`) and independently by
  `bambu-printer-manager`'s `bambutools.py`, an exact match.

- <span id="amsunit-dry-block-reasons"></span>`fn dry_block_reasons(&self) -> Option<Vec<DryBlockReason>>` — [`DryBlockReason`](telemetry/ams/index.md#dryblockreason)

  Decodes [`dry_sf_reason`](telemetry/ams/index.md#amsunit) into typed reasons, in reported order.

  A layer over the raw `Vec<i32>` rather than a replacement for it — the same relationship
  [`parse_info`](telemetry/ams/index.md#amsunit) has with the typed `info` accessors. Unrecognized codes
  survive as [`DryBlockReason::Other`](telemetry/ams/index.md#dryblockreason).

- <span id="amsunit-primary-dry-block-reason"></span>`fn primary_dry_block_reason(&self) -> Option<DryBlockReason>` — [`DryBlockReason`](telemetry/ams/index.md#dryblockreason)

  The single reason worth showing a user when the firmware reports several at once.

  Mirrors bambuddy's `primary_reason_code`: a reason the user has to act on outranks one
  that clears on its own, because that is the only case where showing a message beats
  retrying silently. Ties break on reported order.

- <span id="amsunit-drying-start-result"></span>`fn drying_start_result(&self) -> DryingStartResult` — [`DryingStartResult`](telemetry/ams/index.md#dryingstartresult)

  What this unit did with a drying start, going by the state it reports now.

  The ack of `ams_filament_drying` proves nothing, so call this on each report that arrives
  after it. It keeps no state: a report from before the start describes the time before it,
  and how long to wait on [`Pending`](telemetry/ams/index.md#dryingstartresult) is the caller's choice
  (`reference/03_mqtt_telemetry.md`, "Reading the Result of a Drying Start"). For a start
  that named a zone, use [`AmsZone::drying_start_result`](telemetry/ams/index.md#amszone).

#### Trait Implementations

##### `impl Clone for AmsUnit`

- <span id="amsunit-clone"></span>`fn clone(&self) -> AmsUnit` — [`AmsUnit`](telemetry/ams/index.md#amsunit)

##### `impl Debug for AmsUnit`

- <span id="amsunit-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsUnit`

- <span id="amsunit-default"></span>`fn default() -> AmsUnit` — [`AmsUnit`](telemetry/ams/index.md#amsunit)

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
`dry_time` integers, climate values strings as on [`AmsUnit`](telemetry/ams/index.md#amsunit).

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

  Coarse humidity level `1..=5`, `1` wettest, as for [`AmsUnit::humidity`](telemetry/ams/index.md#amsunit).

- **`humidity_raw`**: `Option<String>`

  Relative humidity percentage, as a string (e.g. `"27"`). The AMS 3H reports a real
  percentage (BambuStudio `SupportHumidityPercent` includes `ZMULTI_A`); the AMS 3P is not
  in that list, so read this only for a unit whose type is [`AmsUnitModel::Ams3H`](telemetry/ams/index.md#amsunitmodel).

- **`dry_time`**: `Option<u32>`

  Remaining drying time in minutes.

- **`dry_setting`**: `Option<AmsDrySetting>`

  Drying cycle configuration of this zone.

- **`dry_sf_reason`**: `Option<Vec<i32>>`

  Why the firmware will not start a drying cycle in this zone, as for
  [`AmsUnit::dry_sf_reason`](telemetry/ams/index.md#amsunit).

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

- <span id="amszone-dry-status"></span>`fn dry_status(&self) -> Option<AmsDryStatus>` — [`AmsDryStatus`](telemetry/ams/index.md#amsdrystatus)

  This zone's drying status, from bits 4–7 of its own `info`.

- <span id="amszone-dry-block-reasons"></span>`fn dry_block_reasons(&self) -> Option<Vec<DryBlockReason>>` — [`DryBlockReason`](telemetry/ams/index.md#dryblockreason)

  Decodes [`dry_sf_reason`](telemetry/ams/index.md#amszone), as [`AmsUnit::dry_block_reasons`](telemetry/ams/index.md#amsunit) does.

- <span id="amszone-drying-start-result"></span>`fn drying_start_result(&self) -> DryingStartResult` — [`DryingStartResult`](telemetry/ams/index.md#dryingstartresult)

  What this zone did with a drying start, as [`AmsUnit::drying_start_result`](telemetry/ams/index.md#amsunit) for a unit.

  Use this one for a start that named a zone
  (`DryingCycle::with_zone`).

#### Trait Implementations

##### `impl Clone for AmsZone`

- <span id="amszone-clone"></span>`fn clone(&self) -> AmsZone` — [`AmsZone`](telemetry/ams/index.md#amszone)

##### `impl Debug for AmsZone`

- <span id="amszone-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AmsZone`

- <span id="amszone-default"></span>`fn default() -> AmsZone` — [`AmsZone`](telemetry/ams/index.md#amszone)

##### `impl Deserialize<'de> for AmsZone`

- <span id="amszone-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AmsZone`

##### `impl Serialize for AmsZone`

- <span id="amszone-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `BedInfo`

```rust
struct BedInfo {
    pub temp: Option<u32>,
}
```

Bed info segment with composite-packed temperature.

#### Fields

- **`temp`**: `Option<u32>`

  Composite-packed bed temperature [REF-THER-DECODE].

#### Implementations

- <span id="bedinfo-temperatures"></span>`fn temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../client/index.md#heatertemps)

  The bed's temperatures unpacked from `temp`; `None` when it is absent.

#### Trait Implementations

##### `impl Clone for BedInfo`

- <span id="bedinfo-clone"></span>`fn clone(&self) -> BedInfo` — [`BedInfo`](telemetry/device/index.md#bedinfo)

##### `impl Debug for BedInfo`

- <span id="bedinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for BedInfo`

- <span id="bedinfo-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for BedInfo`

##### `impl Serialize for BedInfo`

- <span id="bedinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `BedTelemetry`

```rust
struct BedTelemetry {
    pub info: Option<BedInfo>,
    pub state: Option<u32>,
}
```

Bed telemetry sub-object from `device.bed` on new-protocol printers.

#### Fields

- **`info`**: `Option<BedInfo>`

  Bed info containing composite-packed temperature.

- **`state`**: `Option<u32>`

  Bed heating state (2 = heating).

#### Trait Implementations

##### `impl Clone for BedTelemetry`

- <span id="bedtelemetry-clone"></span>`fn clone(&self) -> BedTelemetry` — [`BedTelemetry`](telemetry/device/index.md#bedtelemetry)

##### `impl Debug for BedTelemetry`

- <span id="bedtelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for BedTelemetry`

- <span id="bedtelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for BedTelemetry`

##### `impl Serialize for BedTelemetry`

- <span id="bedtelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `CamTelemetry`

```rust
struct CamTelemetry {
    pub tl_internal_free_kb: Option<i64>,
    pub tl_internal_total_kb: Option<i64>,
    pub tl_external_free_kb: Option<i64>,
    pub tl_external_total_kb: Option<i64>,
}
```

Timelapse storage counters from `device.cam`, per BambuStudio's `DevStorage::ParseV1_0`.

Captured on the X2D, H3C and P3C (ha-bambulab's mocks). Other printers send `device.cam`
without the counters, or no `device.cam`, so every field is `None` there.

#### Fields

- **`tl_internal_free_kb`**: `Option<i64>`

  Free internal storage for timelapses, in KB (`tl_internal_free_kb`).

- **`tl_internal_total_kb`**: `Option<i64>`

  Total internal storage for timelapses, in KB (`tl_internal_total_kb`).

- **`tl_external_free_kb`**: `Option<i64>`

  Free external storage for timelapses, in KB (`tl_external_free_kb`).

- **`tl_external_total_kb`**: `Option<i64>`

  Total external storage for timelapses, in KB (`tl_external_total_kb`).

#### Implementations

- <span id="camtelemetry-is-internal-timelapse-storage-low"></span>`fn is_internal_timelapse_storage_low(&self) -> Option<bool>`

  Whether internal storage has too little room for a timelapse (under 20480 KB free).

  `None` when the counter is absent or negative.

- <span id="camtelemetry-is-external-timelapse-storage-low"></span>`fn is_external_timelapse_storage_low(&self) -> Option<bool>`

  Whether external storage has too little room for a timelapse (under 20480 KB free).

  `None` when the counter is absent or negative. A printer reporting 0 KB free of 0 KB total
  (captured on an X2D) reads `Some(true)`, as in BambuStudio.

#### Trait Implementations

##### `impl Clone for CamTelemetry`

- <span id="camtelemetry-clone"></span>`fn clone(&self) -> CamTelemetry` — [`CamTelemetry`](telemetry/device/index.md#camtelemetry)

##### `impl Debug for CamTelemetry`

- <span id="camtelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for CamTelemetry`

- <span id="camtelemetry-default"></span>`fn default() -> CamTelemetry` — [`CamTelemetry`](telemetry/device/index.md#camtelemetry)

##### `impl Deserialize<'de> for CamTelemetry`

- <span id="camtelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for CamTelemetry`

##### `impl Eq for CamTelemetry`

##### `impl PartialEq for CamTelemetry`

- <span id="camtelemetry-partialeq-eq"></span>`fn eq(&self, other: &CamTelemetry) -> bool` — [`CamTelemetry`](telemetry/device/index.md#camtelemetry)

##### `impl Serialize for CamTelemetry`

- <span id="camtelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `CtcInfo`

```rust
struct CtcInfo {
    pub temp: Option<u32>,
    pub target: Option<u32>,
}
```

Controller information segment detailing current temperature coordinates.

#### Fields

- **`temp`**: `Option<u32>`

  Composite-packed integer temperature value [REF-THER-DECODE]; decode with
  [`temperatures()`](telemetry/diagnostics/index.md#ctcinfo).

- **`target`**: `Option<u32>`

  Explicit CTC target temperature (authoritative on new-gen models).

#### Implementations

- <span id="ctcinfo-temperatures"></span>`fn temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../client/index.md#heatertemps)

  The chamber controller's temperatures: `temp` unpacked, with `target` overriding the packed target when present.

  `target` is the authoritative target on new-gen models (bambuddy reads it separately,
  `bambu_mqtt.py`); BambuStudio derives both halves from the packed `temp`. `None` when
  `temp` is absent.

#### Trait Implementations

##### `impl Clone for CtcInfo`

- <span id="ctcinfo-clone"></span>`fn clone(&self) -> CtcInfo` — [`CtcInfo`](telemetry/diagnostics/index.md#ctcinfo)

##### `impl Debug for CtcInfo`

- <span id="ctcinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for CtcInfo`

- <span id="ctcinfo-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for CtcInfo`

##### `impl Serialize for CtcInfo`

- <span id="ctcinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `CtcTelemetry`

```rust
struct CtcTelemetry {
    pub info: Option<CtcInfo>,
    pub state: Option<u32>,
}
```

Chamber Temperature Controller (CTC) telemetry sub-object.

#### Fields

- **`info`**: `Option<CtcInfo>`

  Controller info containing thermal actuals and targets.

- **`state`**: `Option<u32>`

  CTC controller state (0 = idle, 2 = heating).

#### Trait Implementations

##### `impl Clone for CtcTelemetry`

- <span id="ctctelemetry-clone"></span>`fn clone(&self) -> CtcTelemetry` — [`CtcTelemetry`](telemetry/diagnostics/index.md#ctctelemetry)

##### `impl Debug for CtcTelemetry`

- <span id="ctctelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for CtcTelemetry`

- <span id="ctctelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for CtcTelemetry`

##### `impl Serialize for CtcTelemetry`

- <span id="ctctelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `DeviceTelemetry`

```rust
struct DeviceTelemetry {
    pub nozzle: Option<NozzleCollection>,
    pub extruder: Option<ExtruderCollection>,
    pub airduct: Option<AirductCollection>,
    pub ctc: Option<super::diagnostics::CtcTelemetry>,
    pub bed: Option<BedTelemetry>,
    pub ext_tool: Option<ExtToolTelemetry>,
    pub fire_ext: Option<serde_json::Value>,
    pub bed_temp: Option<u32>,
    pub aps: Option<AirPurifierTelemetry>,
    pub ht: Option<Box<HtDryerTelemetry>>,
    pub holder: Option<Box<HolderTelemetry>>,
    pub cam: Option<Box<CamTelemetry>>,
}
```

Device hardware state properties containing physical tooling descriptions.

Appears at two locations on the wire:
- Top-level `{"device": {...}}` for incremental updates (e.g., `push_alt_nozzle_info`)
- Nested inside `{"print": {"device": {...}}}` for pushall on H2/P2/X2 models

#### Fields

- **`nozzle`**: `Option<NozzleCollection>`

  Structured descriptions representing the active extruder assembly properties.

- **`extruder`**: `Option<ExtruderCollection>`

  Per-extruder thermal and routing state for IDEX platforms [REF-THER-DECODE §Dual-Extruder].

- **`airduct`**: `Option<AirductCollection>`

  Nested structures tracking cooling components and climate routing [REF-CLIM-FANS].

- **`ctc`**: `Option<super::diagnostics::CtcTelemetry>`

  Chamber Temperature Controller telemetry [REF-THER-DECODE].

- **`bed`**: `Option<BedTelemetry>`

  Composite-packed bed temperature on H2/P2/X2 models.

- **`ext_tool`**: `Option<ExtToolTelemetry>`

  Laser/cutter tool mount state.

- **`fire_ext`**: `Option<serde_json::Value>`

  Fire alarm/extinguisher status (H2D Pro, H2S).

- **`bed_temp`**: `Option<u32>`

  Composite-packed bed temperature mirroring `bed.info.temp`; confirmed redundant, not a fallback.
  
  A fixture payload carries the identical value in both fields, and both
  pybambu (`models.py`, reads only `device.bed.info.temp`) and bambuddy independently
  never consult this field either. Parsed for wire-format completeness only —
  The bed-temperature decode deliberately does not read it.

- **`aps`**: `Option<AirPurifierTelemetry>`

  Air purifier (APS) state; present only while the accessory reports.
  
  Whether the accessory is fitted is `print.aux` bit 37, not this object's presence.

- **`ht`**: `Option<Box<HtDryerTelemetry>>`

  Optional `ht` drying module (P3C) state; present only while the module reports.
  
  BambuStudio treats the object's presence as the module being online
  (`DevDryerMgr::ParseV1_0`). Boxed for stack size, see this directory's `CLAUDE.md`.

- **`holder`**: `Option<Box<HolderTelemetry>>`

  Hotend rack status (H3C, P3C); absent on printers without a rack.
  
  Boxed for stack size, see this directory's `CLAUDE.md`.

- **`cam`**: `Option<Box<CamTelemetry>>`

  Timelapse storage counters (`device.cam`).
  
  Boxed for stack size, see this directory's `CLAUDE.md`.

#### Trait Implementations

##### `impl Clone for DeviceTelemetry`

- <span id="devicetelemetry-clone"></span>`fn clone(&self) -> DeviceTelemetry` — [`DeviceTelemetry`](telemetry/device/index.md#devicetelemetry)

##### `impl Debug for DeviceTelemetry`

- <span id="devicetelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for DeviceTelemetry`

- <span id="devicetelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for DeviceTelemetry`

##### `impl Serialize for DeviceTelemetry`

- <span id="devicetelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `ExtToolTelemetry`

```rust
struct ExtToolTelemetry {
    pub mount: Option<i32>,
    pub tool_type: Option<String>,
    pub calib: Option<i32>,
    pub low_prec: Option<bool>,
    pub th_temp: Option<i32>,
    pub mount_3d: Option<i32>,
}
```

Laser/cutter external tool telemetry from `device.ext_tool`.

#### Fields

- **`mount`**: `Option<i32>`

  Mount state (0 = not mounted, 1 = mounted).

- **`tool_type`**: `Option<String>`

  Tool type code (e.g. `"LB00"` = 10W laser, `"LB01"` = 40W laser, `"CP00"` = cutter).

- **`calib`**: `Option<i32>`

  Calibration state.

- **`low_prec`**: `Option<bool>`

  Low-precision mode flag.

- **`th_temp`**: `Option<i32>`

  Thermal head temperature.

- **`mount_3d`**: `Option<i32>`

  3D mount state.

#### Trait Implementations

##### `impl Clone for ExtToolTelemetry`

- <span id="exttooltelemetry-clone"></span>`fn clone(&self) -> ExtToolTelemetry` — [`ExtToolTelemetry`](telemetry/device/index.md#exttooltelemetry)

##### `impl Debug for ExtToolTelemetry`

- <span id="exttooltelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for ExtToolTelemetry`

- <span id="exttooltelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for ExtToolTelemetry`

##### `impl Serialize for ExtToolTelemetry`

- <span id="exttooltelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `ExtruderCollection`

```rust
struct ExtruderCollection {
    pub info: Option<Vec<ExtruderInfo>>,
    pub state: Option<super::loose::WireWord>,
}
```

IDEX extruder collection from `device.extruder` [REF-THER-DECODE §Dual-Extruder].

#### Fields

- **`info`**: `Option<Vec<ExtruderInfo>>`

  Per-extruder thermal and routing entries (id 0 = right/main, id 1 = left/deputy).
  
  `Option<Vec<_>>` for the same absent-vs-present-empty reason as `NozzleCollection.info`
  — see its doc comment.

- **`state`**: `Option<super::loose::WireWord>`

  Bitmask: low 4 bits = extruder count, bits 4–7 = active extruder index (`0xF` while switching).

#### Implementations

- <span id="extrudercollection-active-extruder-index"></span>`fn active_extruder_index(&self) -> Option<u8>`

  The active extruder's index from the `state` bitmask, matching [`ExtruderInfo::id`](telemetry/device/index.md#extruderinfo).

  `None` when `state` is absent, or while the printer is switching extruders.
  [`is_switching_extruders`](telemetry/device/index.md#extrudercollection) tells the two apart. For an
  absent `state`, BambuStudio keeps its default of extruder 0 (`m_current_extder_id`).

- <span id="extrudercollection-is-switching-extruders"></span>`fn is_switching_extruders(&self) -> bool`

  Whether the printer is switching extruders, so that none is active.

  The active index then reads `0xF`. BambuStudio's `DevExtderSystem::GetExtderById`
  returns no extruder for it and logs "the extruder maybe changing".

- <span id="extrudercollection-extruder-count"></span>`fn extruder_count(&self) -> u8`

  Returns the extruder count extracted from the `state` bitmask.

#### Trait Implementations

##### `impl Clone for ExtruderCollection`

- <span id="extrudercollection-clone"></span>`fn clone(&self) -> ExtruderCollection` — [`ExtruderCollection`](telemetry/device/index.md#extrudercollection)

##### `impl Debug for ExtruderCollection`

- <span id="extrudercollection-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for ExtruderCollection`

- <span id="extrudercollection-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for ExtruderCollection`

##### `impl Serialize for ExtruderCollection`

- <span id="extrudercollection-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `ExtruderInfo`

```rust
struct ExtruderInfo {
    pub id: u8,
    pub temp: Option<u32>,
    pub snow: Option<u32>,
    pub spre: Option<u32>,
    pub star: Option<u32>,
    pub hnow: Option<u8>,
    pub hpre: Option<u8>,
    pub htar: Option<u8>,
    pub stat: Option<u32>,
    pub info: Option<u32>,
    pub filam_bak: Vec<u32>,
    pub z_bias: Option<f64>,
}
```

Per-extruder thermal and routing state for IDEX platforms.

The `temp` field uses the same composite packing as `chamber_temper`:
values > 500 encode `(target << 16) | actual`, values <= 500 are direct actual temps.

#### Fields

- **`id`**: `u8`

  Extruder carriage index (0 = right/main, 1 = left/deputy).

- **`temp`**: `Option<u32>`

  Composite-packed temperature; decode with [`temperatures()`](telemetry/device/index.md#extruderinfo).

- **`snow`**: `Option<u32>`

  Current AMS slot routing (confirmed against BambuStudio's `ExtderSystemParser::ParseV2_0`, `DevExtruderSystem.cpp`): low 8 bits (0–7) = slot_id, next 8 bits (8–15) = ams_id. A slot byte of `0xff` (including `0xFFFF`) means unmapped — see [`current_ams_slot()`](telemetry/device/index.md#extruderinfo).

- **`spre`**: `Option<u32>`

  Previous AMS slot routing. Same 8/8 (slot_id/ams_id) bit split as `snow`.

- **`star`**: `Option<u32>`

  Target AMS slot routing. Same 8/8 (slot_id/ams_id) bit split as `snow`.

- **`hnow`**: `Option<u8>`

  Current head routing index.

- **`hpre`**: `Option<u8>`

  Previous head routing index.

- **`htar`**: `Option<u8>`

  Target head routing index.

- **`stat`**: `Option<u32>`

  Status bitmask.

- **`info`**: `Option<u32>`

  Info bitmask.
  
  Three bits are known, decoded by BambuStudio's `DevExtruderSystem.cpp` via
  `DevUtil::get_flag_bits(info, N)` (which reads a single bit at position `N`, its `count`
  defaulting to 1):
  
  | Bit | Mask | Meaning |
  |---|---|---|
  | 1 | `0b0010` | The extruder holds filament |
  | 2 | `0b0100` | The buffer holds filament |
  | 3 | `0b1000` | A nozzle is fitted |
  
  Read out of BambuStudio's parser rather than from a wire capture; bit 1 is independently
  corroborated by bambuddy's `ExtruderSlot`, which computes `has_filament` as
  `bool(flags & 0b10)`. Bits 0 and 4+ have no recorded meaning.

- **`filam_bak`**: `Vec<u32>`

  Filament backup groups, one bitmask per group — not slot indices.
  
  Each set bit is a member tray in the `tray_exist_bits` layout (bits 0-15 standard AMS
  `ams_id*4 + slot`, 16-23 AMS-HT 128-135, 24-27 an A2L's AMS Lite); a slot's backups are
  the other members of its group. See `reference/05_materials_ams.md`.

- **`z_bias`**: `Option<f64>`

  Z-axis offset compensation (X2D).

#### Implementations

- <span id="extruderinfo-extrusion-direction"></span>`fn extrusion_direction(&self) -> Option<ExtrusionDirection>` — [`ExtrusionDirection`](telemetry/device/index.md#extrusiondirection)

  Which way the extruder is feeding, from `info` bits 11-12; `None` when `info` is absent.

  BambuStudio's `decode_extrusion_direction` (`DeviceCore/DevExtruderSystem.cpp`).

- <span id="extruderinfo-temperatures"></span>`fn temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../client/index.md#heatertemps)

  Unpacks the composite `temp`; `None` when it is absent.

- <span id="extruderinfo-current-ams-slot"></span>`fn current_ams_slot(&self) -> Option<(u8, u8)>`

  Currently routed `(ams_id, slot_id)`, decoded from `snow` — the preferred source for
  resolving which physical tray is feeding this extruder right now, confirmed
  against BambuStudio's `ExtderSystemParser::ParseV2_0` (`DevExtruderSystem.cpp`), which
  decodes `snow` directly with no extruder-map inversion needed.

- <span id="extruderinfo-previous-ams-slot"></span>`fn previous_ams_slot(&self) -> Option<(u8, u8)>`

  Previously routed `(ams_id, slot_id)`, decoded from `spre`. See
  [`ExtruderInfo::current_ams_slot`](telemetry/device/index.md#extruderinfo)'s doc comment for the shared bit layout.

- <span id="extruderinfo-target-ams-slot"></span>`fn target_ams_slot(&self) -> Option<(u8, u8)>`

  Target `(ams_id, slot_id)` for an in-progress filament change, decoded from `star`. See
  [`ExtruderInfo::current_ams_slot`](telemetry/device/index.md#extruderinfo)'s doc comment for the shared bit layout.

#### Trait Implementations

##### `impl Clone for ExtruderInfo`

- <span id="extruderinfo-clone"></span>`fn clone(&self) -> ExtruderInfo` — [`ExtruderInfo`](telemetry/device/index.md#extruderinfo)

##### `impl Debug for ExtruderInfo`

- <span id="extruderinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for ExtruderInfo`

- <span id="extruderinfo-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for ExtruderInfo`

##### `impl Serialize for ExtruderInfo`

- <span id="extruderinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `HmsEntry`

```rust
struct HmsEntry {
    pub attr: u32,
    pub code: u32,
    pub ts_boot: Option<u64>,
    pub ts_local: Option<String>,
}
```

Raw telemetry entry from the `hms` diagnostic array [REF-DIAG-HMS].

Each entry represents an active hardware fault or status indication. Use
`diagnostics::decode_hms_alert()` to unpack into wiki keys, short-codes, and severity levels.

#### Fields

- **`attr`**: `u32`

  Packed attribute word encoding module ID, severity, and subsystem address.

- **`code`**: `u32`

  Packed code word encoding fault category and error index.

- **`ts_boot`**: `Option<u64>`

  Seconds since boot when the alert was raised (confirmed present on X2 only; unverified on H2/P2).

- **`ts_local`**: `Option<String>`

  When the alert was raised, as the calendar string `YYYYMMDDHHmmss` (e.g.
  `"20260426002648"`) — **not** Unix epoch seconds, despite the wire key `ts_unix`.
  
  Read from the printer's own clock, which LAN-mode printers don't keep synced, so it is
  neither guaranteed UTC nor comparable with host time.

#### Trait Implementations

##### `impl Clone for HmsEntry`

- <span id="hmsentry-clone"></span>`fn clone(&self) -> HmsEntry` — [`HmsEntry`](telemetry/diagnostics/index.md#hmsentry)

##### `impl Debug for HmsEntry`

- <span id="hmsentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for HmsEntry`

- <span id="hmsentry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for HmsEntry`

##### `impl Serialize for HmsEntry`

- <span id="hmsentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `HolderTelemetry`

```rust
struct HolderTelemetry {
    pub stat: Option<i32>,
    pub info: Option<i32>,
    pub info2: Option<u32>,
    pub job: Option<i32>,
    pub step: Option<Vec<i32>>,
    pub pos: Option<i32>,
}
```

Hotend rack state from `device.holder`, per BambuStudio's `DevNozzleRack::ParseRackInfoV1_0`.

Present on the H3C, P3C and H2C (ha-bambulab's captures). Decode the packed fields through the accessors.

#### Fields

- **`stat`**: `Option<i32>`

  Rack status code (`stat`): `-1` unknown, else `0..=12`; read it through [`status`](telemetry/device/index.md#holdertelemetry).

- **`info`**: `Option<i32>`

  Calibration status (`info`): `-1` unknown, `0` not calibrated, `1` calibrated.
  
  Its presence alone marks the rack as type AB when `info2` is absent.

- **`info2`**: `Option<u32>`

  Packed rack info (`info2`): bit 0 calibrated, bits 1-4 the rack type; the rest are unmodelled.
  
  BambuStudio reads it as an int. A decimal string is accepted here too; a negative or
  non-numeric value reads `None`.

- **`job`**: `Option<i32>`

  Current rack job code (`job`); `0` means none. Meanings are unrecorded here.

- **`step`**: `Option<Vec<i32>>`

  Job step codes (`step`); BambuStudio keeps only the integer entries.
  
  A string, float or `null` entry is dropped, as BambuStudio's `ParseRackInfoV1_0` does
  with its `is_number_integer()` filter.

- **`pos`**: `Option<i32>`

  Rack position (`pos`), which BambuStudio reads only when the rack is not directly connected.

#### Implementations

- <span id="holdertelemetry-status"></span>`fn status(&self) -> RackStatus` — [`RackStatus`](telemetry/device/index.md#rackstatus)

  The rack's operation; [`RackStatus::Unknown`](telemetry/device/index.md#rackstatus) when `stat` is absent or out of range.

- <span id="holdertelemetry-rack-type"></span>`fn rack_type(&self) -> Option<RackType>` — [`RackType`](telemetry/device/index.md#racktype)

  The rack type: `info2` bits 1-4 when `info2` is present, else AB when `info` is.

  `None` when neither is present, or when `info2` carries a type BambuStudio does not define.

- <span id="holdertelemetry-is-calibrated"></span>`fn is_calibrated(&self) -> Option<bool>`

  Whether the rack's hotend docking is calibrated: `info2` bit 0 when present, else `info`.

  `None` when unknown (`info` of `-1`, or neither field present).

- <span id="holdertelemetry-is-direct-connected"></span>`fn is_direct_connected(&self) -> bool`

  Whether the rack is directly connected (type A, B or C), as BambuStudio's `IsDirectConnectedRack`.

  Only a directly connected rack reports hotend temperature state and engagement, and only
  a rack that is not reports `pos`.

#### Trait Implementations

##### `impl Clone for HolderTelemetry`

- <span id="holdertelemetry-clone"></span>`fn clone(&self) -> HolderTelemetry` — [`HolderTelemetry`](telemetry/device/index.md#holdertelemetry)

##### `impl Debug for HolderTelemetry`

- <span id="holdertelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for HolderTelemetry`

- <span id="holdertelemetry-default"></span>`fn default() -> HolderTelemetry` — [`HolderTelemetry`](telemetry/device/index.md#holdertelemetry)

##### `impl Deserialize<'de> for HolderTelemetry`

- <span id="holdertelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for HolderTelemetry`

##### `impl Eq for HolderTelemetry`

##### `impl PartialEq for HolderTelemetry`

- <span id="holdertelemetry-partialeq-eq"></span>`fn eq(&self, other: &HolderTelemetry) -> bool` — [`HolderTelemetry`](telemetry/device/index.md#holdertelemetry)

##### `impl Serialize for HolderTelemetry`

- <span id="holdertelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `HtDryerTelemetry`

```rust
struct HtDryerTelemetry {
    pub temp_cur: Option<f32>,
    pub temp_tar: Option<f32>,
    pub humidity_level: Option<i32>,
    pub humidity_raw: Option<i32>,
    pub total_time: Option<i32>,
    pub remain_time: Option<i32>,
    pub state: Option<u32>,
    pub forbid_reason: Option<Vec<i32>>,
    pub filament: Option<String>,
}
```

Optional `ht` drying module state from `device.ht`, per BambuStudio's
`DevHtDryerModule::ParseV1_0` (`DevDryer.cpp`).

BambuStudio reads each number as a JSON number or a decimal string, so every numeric field
here does too. `total_time` and `remain_time` are minutes: Studio derives the drying hours
as `(total_time + 30) / 60`. Only the P3C (`N11`) is known to carry the module.

#### Fields

- **`temp_cur`**: `Option<f32>`

  Current module temperature in °C (`temp_cur`).

- **`temp_tar`**: `Option<f32>`

  Target temperature in °C (`temp_tar`); below `1` means no target.

- **`humidity_level`**: `Option<i32>`

  Humidity level (`humidity_level`).

- **`humidity_raw`**: `Option<i32>`

  Relative humidity in percent (`humidity_raw`).

- **`total_time`**: `Option<i32>`

  Total cycle length in minutes (`total_time`).

- **`remain_time`**: `Option<i32>`

  Remaining cycle time in minutes (`remain_time`).

- **`state`**: `Option<u32>`

  Packed state word; decode with the accessors on this type.

- **`forbid_reason`**: `Option<Vec<i32>>`

  Why the module will not dry (`forbid_reason`), as [`DryBlockReason`](telemetry/ams/index.md#dryblockreason) codes; see
  [`HtDryerTelemetry::forbid_reasons`](telemetry/device/index.md#htdryertelemetry).

- **`filament`**: `Option<String>`

  Filament type being dried (`filament`).

#### Implementations

- <span id="htdryertelemetry-power-adapter-connected"></span>`fn power_adapter_connected(&self) -> Option<bool>`

  Whether the module's power adapter is connected (`state` bits 0-1 equal `1`).

- <span id="htdryertelemetry-dry-status"></span>`fn dry_status(&self) -> Option<AmsDryStatus>` — [`AmsDryStatus`](telemetry/ams/index.md#amsdrystatus)

  Drying status from `state` bits 2-5.

- <span id="htdryertelemetry-damper-open"></span>`fn damper_open(&self) -> Option<bool>`

  Whether the damper is open (`state` bit 6).

- <span id="htdryertelemetry-dry-sub-status"></span>`fn dry_sub_status(&self) -> Option<AmsDrySubStatus>` — [`AmsDrySubStatus`](telemetry/ams/index.md#amsdrysubstatus)

  Drying sub-status from `state` bits 7-8.

- <span id="htdryertelemetry-forbid-reasons"></span>`fn forbid_reasons(&self) -> Option<Vec<DryBlockReason>>` — [`DryBlockReason`](telemetry/ams/index.md#dryblockreason)

  Decodes [`forbid_reason`](telemetry/device/index.md#htdryertelemetry) into typed reasons, in reported order.

#### Trait Implementations

##### `impl Clone for HtDryerTelemetry`

- <span id="htdryertelemetry-clone"></span>`fn clone(&self) -> HtDryerTelemetry` — [`HtDryerTelemetry`](telemetry/device/index.md#htdryertelemetry)

##### `impl Debug for HtDryerTelemetry`

- <span id="htdryertelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for HtDryerTelemetry`

- <span id="htdryertelemetry-default"></span>`fn default() -> HtDryerTelemetry` — [`HtDryerTelemetry`](telemetry/device/index.md#htdryertelemetry)

##### `impl Deserialize<'de> for HtDryerTelemetry`

- <span id="htdryertelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for HtDryerTelemetry`

##### `impl PartialEq for HtDryerTelemetry`

- <span id="htdryertelemetry-partialeq-eq"></span>`fn eq(&self, other: &HtDryerTelemetry) -> bool` — [`HtDryerTelemetry`](telemetry/device/index.md#htdryertelemetry)

##### `impl Serialize for HtDryerTelemetry`

- <span id="htdryertelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `IpcamTelemetry`

```rust
struct IpcamTelemetry {
    pub ipcam_dev: Option<String>,
    pub ipcam_record: Option<String>,
    pub timelapse: Option<String>,
    pub mode_bits: Option<u32>,
    pub resolution: Option<String>,
    pub tutk_server: Option<String>,
    pub rtsp_url: Option<String>,
    pub current_liveview: Option<i32>,
    pub support_liveview_cams: Option<Vec<i32>>,
    pub support_record_cams: Option<Vec<i32>>,
    pub enable_record_cams: Option<Vec<i32>>,
    pub cam_present: Option<Vec<i32>>,
}
```

Camera and recording state telemetry, nested as `print.ipcam` on the wire.

#### Fields

- **`ipcam_dev`**: `Option<String>`

  State of the camera module.
  
  BambuStudio (`DevCamera::ParseIpcam`) reads `"1"` as ready, `"2"` as released (the
  printer freed the camera for lack of resources; try again later) and anything else as
  not present. See `reference/06_cameras.md` §6.2.

- **`ipcam_record`**: `Option<String>`

  Camera live feed recording status (`"enable"` or `"disable"`); see
  [`recording`](telemetry/diagnostics/index.md#ipcamtelemetry).

- **`timelapse`**: `Option<String>`

  Frame-by-layer timelapse recording status (`"enable"` or `"disable"`); see
  [`timelapse_enabled`](telemetry/diagnostics/index.md#ipcamtelemetry).

- **`mode_bits`**: `Option<u32>`

  Camera mode bitmask.

- **`resolution`**: `Option<String>`

  Camera resolution setting.

- **`tutk_server`**: `Option<String>`

  TUTK server status (`"enable"` or `"disable"`).

- **`rtsp_url`**: `Option<String>`

  RTSP streaming URL (e.g. `"rtsps://192.168.1.64/streaming/live/1"`).

- **`current_liveview`**: `Option<i32>`

  The camera the live view currently shows, an integer id (4 and 5 on printers with a
  birdseye camera, per ha-bambulab's `LIVEVIEW_CAMERAS`); `None` when not reported.
  
  BambuStudio (`MachineObject::parse_json`) reads it only when it is a number; this crate
  also reads a decimal string.

- **`support_liveview_cams`**: `Option<Vec<i32>>`

  Ids of the cameras the live view can show (`support_liveview_cams`).

- **`support_record_cams`**: `Option<Vec<i32>>`

  Ids of the cameras that can record (`support_record_cams`).

- **`enable_record_cams`**: `Option<Vec<i32>>`

  Ids of the cameras currently recording (`enable_record_cams`).

- **`cam_present`**: `Option<Vec<i32>>`

  Ids of the cameras the printer reports as fitted (`cam_present`), kept as the raw list.
  
  ha-bambulab's H3C capture shows an id list (`[1, 4]`), not a bitmask or a count.
  BambuStudio never reads this field, so its meaning is unverified.

#### Implementations

- <span id="ipcamtelemetry-recording"></span>`fn recording(&self) -> Option<bool>`

  Whether live-feed recording is on, from `ipcam_record`.

- <span id="ipcamtelemetry-timelapse-enabled"></span>`fn timelapse_enabled(&self) -> Option<bool>`

  Whether timelapse recording is on, from `timelapse`.

- <span id="ipcamtelemetry-tutk-server-enabled"></span>`fn tutk_server_enabled(&self) -> Option<bool>`

  Whether the TUTK cloud-relay server is on, from `tutk_server`.

#### Trait Implementations

##### `impl Clone for IpcamTelemetry`

- <span id="ipcamtelemetry-clone"></span>`fn clone(&self) -> IpcamTelemetry` — [`IpcamTelemetry`](telemetry/diagnostics/index.md#ipcamtelemetry)

##### `impl Debug for IpcamTelemetry`

- <span id="ipcamtelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for IpcamTelemetry`

- <span id="ipcamtelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for IpcamTelemetry`

##### `impl Serialize for IpcamTelemetry`

- <span id="ipcamtelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `LightReport`

```rust
struct LightReport {
    pub node: Option<String>,
    pub mode: Option<String>,
}
```

Chamber/work/heatbed light state entry from the `lights_report` array.

#### Fields

- **`node`**: `Option<String>`

  Light identifier (e.g. "chamber_light", "work_light").

- **`mode`**: `Option<String>`

  Current state (e.g. "on", "off", "flashing"); see [`is_on`](telemetry/report/index.md#lightreport).

#### Implementations

- <span id="lightreport-led-node"></span>`fn led_node(&self) -> Option<LedNode>` — [`LedNode`](control/index.md#lednode)

  The fixture this entry reports, or `None` for an absent or unrecognized node.

- <span id="lightreport-light-mode"></span>`fn light_mode(&self) -> Option<LightMode>` — [`LightMode`](control/index.md#lightmode)

  The fixture's mode, or `None` for an absent or unrecognized mode.

- <span id="lightreport-is-on"></span>`fn is_on(&self) -> Option<bool>`

  Whether the light is lit: `true` for `"on"` and `"flashing"`, `false` for `"off"`,
  `None` when the mode is absent or unrecognized.

#### Trait Implementations

##### `impl Clone for LightReport`

- <span id="lightreport-clone"></span>`fn clone(&self) -> LightReport` — [`LightReport`](telemetry/report/index.md#lightreport)

##### `impl Debug for LightReport`

- <span id="lightreport-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for LightReport`

- <span id="lightreport-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for LightReport`

##### `impl Serialize for LightReport`

- <span id="lightreport-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NetInfo`

```rust
struct NetInfo {
    pub conf: Option<u32>,
}
```

Network interface state from `print.net` [REF-NET-PORTS].

#### Fields

- **`conf`**: `Option<u32>`

  Bitmask; bit 0 (`0x1`) set means wired Ethernet is the active connection.

#### Trait Implementations

##### `impl Clone for NetInfo`

- <span id="netinfo-clone"></span>`fn clone(&self) -> NetInfo` — [`NetInfo`](telemetry/report/index.md#netinfo)

##### `impl Debug for NetInfo`

- <span id="netinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for NetInfo`

- <span id="netinfo-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for NetInfo`

##### `impl Serialize for NetInfo`

- <span id="netinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleCollection`

```rust
struct NozzleCollection {
    pub info: Option<Vec<NozzleInfo>>,
    pub exist: Option<super::loose::WireWord>,
    pub state: Option<super::loose::WireWord>,
    pub src_id: Option<u32>,
    pub tar_id: Option<u32>,
    pub hc: Option<u32>,
}
```

Wrap block holding nozzle characteristics.

#### Fields

- **`info`**: `Option<Vec<NozzleInfo>>`

  Polymorphic array representing active carriages and tool configurations.
  
  `None` means this push's `info` key was absent from the wire — leave previously cached
  entries untouched. `Some(vec![])` means the key was present but empty, which (per
  `NozzleCollection::merge_from`) replaces the cached entries with an empty list.
  Confirmed against BambuStudio's `json_diff::restore_objects` (`src/slic3r/Utils/
  json_diff.cpp`) — its generic recursive JSON-delta merge treats a present array
  differing from the last-known value as the new authoritative value (including an empty
  array replacing a non-empty one), and only an absent key as "carry the old value
  forward." So an absent key reads `None` and a list reads `Some(_)`, however short.
  
  Anything but a list of entries is `None` too. X1C firmware `01.08.02.00` sends an integer
  here (#887, `reference/03_mqtt_telemetry.md` [REF-NOZZLE-KEYS]). A list with a bad entry
  is dropped whole, so that a partial one never replaces the cache.

- **`exist`**: `Option<super::loose::WireWord>`

  Bitmask of physically present nozzle IDs (HotendRack).

- **`state`**: `Option<super::loose::WireWord>`

  Nozzle state bitmask.

- **`src_id`**: `Option<u32>`

  Tool-change source nozzle ID.

- **`tar_id`**: `Option<u32>`

  Tool-change target nozzle ID.

- **`hc`**: `Option<u32>`

  Bitmask of hotends whose tool is connected, indexed by [`NozzleInfo::addr_id`](telemetry/device/index.md#nozzleinfo) (`hc`).
  
  BambuStudio reads it into `DevNozzle::m_hc_state` (`DevNozzleSystemParser::ParseV2_0`).
  Read it through [`is_tool_lost_in_holder`](telemetry/device/index.md#nozzlecollection).

#### Implementations

- <span id="nozzlecollection-is-present"></span>`fn is_present(&self, nozzle: &NozzleInfo) -> Option<bool>` — [`NozzleInfo`](telemetry/device/index.md#nozzleinfo)

  Whether `nozzle` is physically present, from `exist` indexed by [`NozzleInfo::id`](telemetry/device/index.md#nozzleinfo).

  `None` when `exist` is absent or unreadable. BambuStudio's `DevNozzle::m_is_exist` then keeps its
  default of present; this accessor leaves that choice to the caller.

  Don't infer presence from the entry itself. A serial of `"N/A"` with no temperature
  rating also describes a fitted hotend without a chip, such as the H2C's fixed left one
  (id 1), and [`NozzleInfo::diameter`](telemetry/device/index.md#nozzleinfo) and [`stat`](https://docs.rs/libc/latest/libc/unix/bsd/apple/struct.stat.html) don't state it either.

- <span id="nozzlecollection-is-tool-lost-in-holder"></span>`fn is_tool_lost_in_holder(&self, nozzle: &NozzleInfo) -> bool` — [`NozzleInfo`](telemetry/device/index.md#nozzleinfo)

  Whether `nozzle`'s tool is connected but its hotend is gone (`hc` bit set, `exist` bit clear).

  BambuStudio's `DevNozzle::IsToolLostInHolder` is `m_hc_state && !m_is_exist`, and both
  default to `true` when the push omits `hc`, `addr_id` or `exist`. This returns `false` in
  those cases instead, so a push that never carried the rack fields cannot report a lost tool.

- <span id="nozzlecollection-filament-engagement-of"></span>`fn filament_engagement_of(&self, nozzle: &NozzleInfo) -> FilamentEngagement` — [`NozzleInfo`](telemetry/device/index.md#nozzleinfo), [`FilamentEngagement`](telemetry/device/index.md#filamentengagement)

  `nozzle`'s filament engagement, `None` for a hotend that is not present.

  Applies BambuStudio's `DevNozzle::GetFilamentEngagementStatus` rule that an empty
  position reads [`FilamentEngagement::None`](telemetry/device/index.md#filamentengagement). With `exist` absent the hotend counts as
  present, as in BambuStudio.

- <span id="nozzlecollection-rack-reading-count"></span>`fn rack_reading_count(&self) -> Option<u8>`

  Number of hotends the rack is reading, `state` bits 4-7; `0` when idle.

  BambuStudio's `DevNozzleSystem::m_reading_count`. Non-zero means a read is in progress.

- <span id="nozzlecollection-reading-index"></span>`fn reading_index(&self) -> Option<u8>`

  Index of the hotend being read, `state` bits 8-11 (`m_reading_idx`).

- <span id="nozzlecollection-reading-nozzle-flag"></span>`fn reading_nozzle_flag(&self) -> Option<u8>`

  Raw reading-target byte, `state` bits 13-20 (`m_reading_nozzle_id_flag`).

  `0` means no read, `0xFF` means every hotend, and any other value is the
  position id (`0x10 + addr_id`) of the one hotend being read. It is a position id, not a
  bitmask. See [`is_being_read`](telemetry/device/index.md#nozzlecollection).

- <span id="nozzlecollection-is-being-read"></span>`fn is_being_read(&self, nozzle: &NozzleInfo) -> bool` — [`NozzleInfo`](telemetry/device/index.md#nozzleinfo)

  Whether `nozzle` is being read: the target byte is `0xFF` or its position id.

  BambuStudio's `DevicePageHotendSlotStateResolver::ResolveOpState`.

#### Trait Implementations

##### `impl Clone for NozzleCollection`

- <span id="nozzlecollection-clone"></span>`fn clone(&self) -> NozzleCollection` — [`NozzleCollection`](telemetry/device/index.md#nozzlecollection)

##### `impl Debug for NozzleCollection`

- <span id="nozzlecollection-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for NozzleCollection`

- <span id="nozzlecollection-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for NozzleCollection`

##### `impl Serialize for NozzleCollection`

- <span id="nozzlecollection-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleInfo`

```rust
struct NozzleInfo {
    pub id: u8,
    pub diameter: Option<f32>,
    pub tm: Option<u32>,
    pub max_temp: Option<u32>,
    pub nozzle_type: Option<String>,
    pub wear: Option<f32>,
    pub serial_number: Option<String>,
    pub sn: Option<String>,
    pub filament_colour: Option<String>,
    pub color_m: Option<String>,
    pub filament_id: Option<String>,
    pub fila_id: Option<String>,
    pub stat: Option<u32>,
    pub p_t: Option<u64>,
    pub snow: Option<u32>,
    pub addr_id: Option<u32>,
    pub bind_ams: Option<Vec<u32>>,
    pub temp: Option<u32>,
    pub c_t: Option<u32>,
}
```

Dynamic extruder nozzle details.

Integrates both legacy abbreviated keys (standard platforms) and descriptive keys
(IDEX platforms) to provide unified schema matching.

#### Fields

- **`id`**: `u8`

  Extruder carriage index (0 = Right/Main, 1 = Left/Deputy), or on H2C, a packed rack
  slot: high nibble (bits 4–7) `1` flags a rack-stored spare nozzle, low nibble (bits
  0–3) is the slot index within the rack — see [`NozzleInfo::is_rack_stored()`](telemetry/device/index.md#nozzleinfo).

- **`diameter`**: `Option<f32>`

  Nozzle orifice diameter in millimeters (e.g. 0.4).
  
  **Can be stale.** An empty hotend is still reported in `nozzle_info`, carrying the
  diameter of the nozzle it last held — measured on an idle H2C, where an unoccupied
  position read `diameter: 0.4` alongside `max_temp: 0` and serial `"N/A"`. Establish
  presence with [`NozzleCollection::is_present()`](telemetry/device/index.md#nozzlecollection) before trusting this.

- **`tm`**: `Option<u32>`

  Target maximum temperature (Standard Platform abbreviated representation). Each of the
  four values below has two wire spellings; read them through [`max_temp_c`](telemetry/device/index.md#nozzleinfo),
  [`serial`](telemetry/device/index.md#nozzleinfo), [`filament_colour`](telemetry/device/index.md#nozzleinfo) and
  [`filament_id`](telemetry/device/index.md#nozzleinfo), which fall back from one to the other.

- **`max_temp`**: `Option<u32>`

  Target maximum temperature (IDEX Platform verbose representation).

- **`nozzle_type`**: `Option<String>`

  Core physical nozzle composition or tool type designation.
  
  **Two vocabularies by generation.** Legacy printers report the nozzle *material* here
  (e.g. `"hardened_steel"`, `"stainless_steel"`); H2-generation printers report a packed
  tool code instead: tool (`H` hotend), flow (`"HH"` = high flow, `"HS"` = standard), then
  a material digit pair (`00` stainless, `01` hardened, `05` tungsten carbide), e.g.
  `"HH01"`. Do not assume one and parse the other. The related but distinct
  `nozzle_id` on a K-profile entry uses the flow-code vocabulary only — see
  `crate::diagnostics::KProfileEntry::nozzle_id`.

- **`wear`**: `Option<f32>`

  Normalized physical wear tracker value.
  
  A float: H2C, P2S and X2D send `0.0`, and BambuStudio stores it as `float m_wear`
  (`DevNozzleSystem.h`).

- **`serial_number`**: `Option<String>`

  Hotend manufacturer serial number (verbose IDEX platform representation).

- **`sn`**: `Option<String>`

  Hotend manufacturer serial number (standard platform abbreviated representation).

- **`filament_colour`**: `Option<String>`

  Physical filament color hex code loaded into the extruder.

- **`color_m`**: `Option<String>`

  Abbreviated filament color hex code.

- **`filament_id`**: `Option<String>`

  Filament preset calibration index.

- **`fila_id`**: `Option<String>`

  Abbreviated filament preset calibration index.

- **`stat`**: `Option<u32>`

  Nozzle status bitmask.
  
  **Not a presence indicator.** It read `0` on every entry of an H2C's `nozzle_info`,
  occupied and empty alike — use [`NozzleCollection::is_present()`](telemetry/device/index.md#nozzlecollection) instead.

- **`p_t`**: `Option<u64>`

  Cumulative print time for this individual hotend.
  
  A wear/usage counter tied to the physical hotend rather than the position it sits in,
  which is what makes it meaningful on a rack machine where hotends are swapped between
  slots. Reported by H2C Vortek rack hotends; absent elsewhere — BambuStudio guards it with
  `if (njon.contains("p_t"))` and a `/*maybe not contains*/` note
  (`DevNozzleSystem.cpp`, parsing the same `device.nozzle` push this field comes
  from).
  
  **Units are seconds.** BambuStudio's nozzle-rack panel names the value `usedSeconds` and
  formats it as `usedSeconds / 3600` hours, falling back to `usedSeconds / 60` minutes
  under an hour and displaying `"0 h"` below a minute
  (`wgtDeviceNozzleRackUpdate.cpp`). ha-bambulab agrees independently, dividing by
  3600 for an hours sensor (`definitions.py`).

- **`snow`**: `Option<u32>`

  Packed AMS routing for this nozzle: low byte = slot, next byte = `ams_id`, low byte `0xFF`
  = no slot. Read it through [`current_ams_slot`](telemetry/device/index.md#nozzleinfo).
  
  Sent on every `nozzle.info[]` entry of an H3C (ha-bambulab's `MOCK-H3C.json`, e.g.
  `{"id":16,"addr_id":0,"bind_ams":[],"snow":8192}`, which is unit 32 slot 0). BambuStudio
  reads it in `DevNozzleSystemParser::ParseV2_0` (`DevNozzleSystem.cpp`). It is the only
  signal that an AMS 3P slot's filament is in a hotend: bambuddy's `rack_slot_in_hotend`
  (`utils/tray_ids.py`, P3C issue #3737, tested on a P3C) compares it with
  `(33 << 8) | slot`, because the AMS 3P's tray `state` does not change with loading.

- **`addr_id`**: `Option<u32>`

  The rack dock address of this hotend (`0..=8` on the H3C's `MOCK-H3C.json`).
  
  The dock's position is `0x10 + addr_id`. It survives a pick-up: a mounted hotend reports
  `id: 0` and keeps its `addr_id`, which is how BambuStudio finds it again
  (`DevNozzleSystem::GetNozzleOptByAddrId`, `DevNozzleSystem.cpp`). It also names the hotend's
  own rack AMS slot and external input (`255 - addr_id`), which the rack's automatic mapping
  follows: see [`MappingNozzles`](../ams/auto_map/index.md#mappingnozzles). BambuStudio reads it as an integer
  (`DevNozzleSystemParser::ParseV2_0`).

- **`bind_ams`**: `Option<Vec<u32>>`

  AMS ids bound to this nozzle (raw list).
  
  Sub-AMS units (an AMS, AMS 2 Pro or AMS-HT attached to the hotend) whose every tray the
  hotend can reach. `null` on some entries and `[]` on others in `MOCK-H3C.json`, which
  means no sub-AMS; BambuStudio reads an int list (`DevNozzleSystemParser::ParseV2_0`,
  `DevNozzleSystem.cpp`). The rack's automatic mapping reads it
  (`_collect_mapping_hotend_item_candidates`, `DevMapping.cpp`); no capture with a non-empty
  one exists, so that part of the port is untested against hardware.

- **`temp`**: `Option<u32>`

  Packed hotend temperature: bits 0-15 current, bits 16-31 target, in °C.
  
  Rack hotends send it always packed, never as a plain actual. Read it through
  [`temperatures`](telemetry/device/index.md#nozzleinfo).

- **`c_t`**: `Option<u32>`

  Hotend switch count (`c_t`): how many times this hotend has been swapped in.

#### Implementations

- <span id="nozzleinfo-temperatures"></span>`fn temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../client/index.md#heatertemps)

  The hotend's current and target temperature, unpacked from [`temp`](telemetry/device/index.md#nozzleinfo).

  BambuStudio's `DevNozzleSystemParser::ParseV2_0` splits it into 16-bit halves with no
  threshold, unlike [`unpack_temperature`](telemetry/index.md#unpack-temperature), which treats a value up to 500 as an actual
  reading only. The two agree for any real reading, since a non-zero target puts the raw
  value above 65535.

- <span id="nozzleinfo-switch-count"></span>`fn switch_count(&self) -> Option<u32>`

  How many times this hotend has been swapped in, from [`c_t`](telemetry/device/index.md#nozzleinfo).

- <span id="nozzleinfo-rack-temperature-state"></span>`fn rack_temperature_state(&self) -> Option<RackHotendTempState>` — [`RackHotendTempState`](telemetry/device/index.md#rackhotendtempstate)

  The rack hotend's temperature state, `stat` bits 3-4; `None` when `stat` is absent.

  BambuStudio reads it only when the rack is directly connected
  ([`HolderTelemetry::is_direct_connected`](telemetry/device/index.md#holdertelemetry)) and ignores it otherwise, so gate on that.

- <span id="nozzleinfo-filament-engagement"></span>`fn filament_engagement(&self) -> FilamentEngagement` — [`FilamentEngagement`](telemetry/device/index.md#filamentengagement)

  Filament engagement at the inlet, `stat` bits 6-8; [`FilamentEngagement::None`](telemetry/device/index.md#filamentengagement) when `stat` is absent.

  BambuStudio's `DevNozzle::GetFilamentEngagementStatus` also reports none for a hotend that
  is not present; use [`NozzleCollection::filament_engagement_of`](telemetry/device/index.md#nozzlecollection) for that.

- <span id="nozzleinfo-current-ams-slot"></span>`fn current_ams_slot(&self) -> Option<(u8, u8)>`

  Currently routed `(ams_id, slot_id)`, decoded from [`snow`](telemetry/device/index.md#nozzleinfo).

  Same layout and `0xFF` rule as [`ExtruderInfo::current_ams_slot`](telemetry/device/index.md#extruderinfo); BambuStudio's
  `DevNozzleSystemParser::ParseV2_0` (`DevNozzleSystem.cpp`) documents the nozzle field the
  same way (low byte slot, `0xff` = none, next byte `ams_id`).

- <span id="nozzleinfo-max-temp-c"></span>`fn max_temp_c(&self) -> Option<u32>`

  Maximum rated temperature in °C, from `max_temp` (IDEX spelling) or else `tm`.

- <span id="nozzleinfo-serial"></span>`fn serial(&self) -> Option<&str>`

  Hotend serial number, from `serial_number` (IDEX spelling) or else `sn`.

- <span id="nozzleinfo-filament-colour"></span>`fn filament_colour(&self) -> Option<&str>`

  Loaded filament colour hex code, from `filament_colour` or else `color_m`.

- <span id="nozzleinfo-filament-id"></span>`fn filament_id(&self) -> Option<&str>`

  Filament preset id, from `filament_id` or else `fila_id`.

- <span id="nozzleinfo-is-rack-stored"></span>`fn is_rack_stored(&self) -> bool`

  Returns whether this entry is a rack-stored spare nozzle rather than an installed one.

  Confirmed directly against BambuStudio's source
  (`DevNozzleSystem.cpp`, `DevNozzleSystemParser::ParseV2_0`) — rack-stored spare
  nozzles are appended to the *same* `nozzle.info` array as installed ones, distinguished
  by `DevUtil::get_hex_bits(id, 1) == 1`. `get_hex_bits(num, pos, base=10)` extracts the
  4-bit **nibble** at `pos*4` (`(num >> (pos*4)) & 0xF`), not a single bit — so this
  checks the *high* nibble (bits 4–7) of `id`, matching `reference/04_toolhead_thermal_
  motion.md`'s independently-documented H2C rack range of ids `16`-`21` (all of which
  have high nibble `1`; the low nibble `id & 0xF` is the rack slot index). Reachable on
  real hardware: H2C ("2 Slots, up to 7 active nozzles" per `MODEL_MATRIX.csv`) is a
  currently-modeled printer with existing rack-aware code elsewhere
  (`src/client/thermal.rs`'s H2C nozzle-ID validation, `src/quirks/mod.rs`).

- <span id="nozzleinfo-tool"></span>`fn tool(&self) -> Option<NozzleTool>` — [`NozzleTool`](telemetry/device/index.md#nozzletool)

  What kind of tool this entry is, decoded from [`nozzle_type`](telemetry/device/index.md#nozzleinfo), or `None`
  when the type is absent or not recognised as a tool.

  BambuStudio's `s_parse_nozzle_type` (`DevNozzleSystem.cpp`): a legacy material name or
  `"N/A"` is a hotend; a code of four or more characters is a hotend for `H`, a cutter for
  `C`, a laser for `L` and a fan for `F`, and no tool for any other letter. A shorter
  unrecognised string is no tool.

- <span id="nozzleinfo-flow"></span>`fn flow(&self) -> Option<NozzleFlow>` — [`NozzleFlow`](telemetry/device/index.md#nozzleflow)

  The flow type, decoded from [`nozzle_type`](telemetry/device/index.md#nozzleinfo), or `None` when it has none.

  BambuStudio's `s_parse_nozzle_type` never resets its flow, which starts as standard, so a
  legacy material name, an `H` code with an unknown flow letter and a short unrecognised
  string are all [`NozzleFlow::Standard`](telemetry/device/index.md#nozzleflow). Only `"N/A"`, a code of four or more characters
  that doesn't start with `H`, and an absent type have none.

- <span id="nozzleinfo-effective-diameter"></span>`fn effective_diameter(&self) -> f32`

  The orifice diameter in mm that BambuStudio uses: a `-<diameter>` suffix of an `H` code
  (`"HS01-0.6"`, rounded to 0.1), else [`diameter`](telemetry/device/index.md#nozzleinfo), else `0.0`.

- <span id="nozzleinfo-has-filament-at-inlet"></span>`fn has_filament_at_inlet(&self) -> bool`

  Whether filament is engaged at this hotend's inlet, decoded from [`stat`](telemetry/device/index.md#nozzleinfo).

  BambuStudio sets `HasFilamentAtNozzleInlet` on a directly connected rack when `stat` is
  present and bit 5 is set or bits 6 to 8 are not zero (`DevNozzleSystemParser::ParseV2_0`).
  With no `stat` it is `false`.

#### Trait Implementations

##### `impl Clone for NozzleInfo`

- <span id="nozzleinfo-clone"></span>`fn clone(&self) -> NozzleInfo` — [`NozzleInfo`](telemetry/device/index.md#nozzleinfo)

##### `impl Debug for NozzleInfo`

- <span id="nozzleinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for NozzleInfo`

- <span id="nozzleinfo-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for NozzleInfo`

##### `impl Serialize for NozzleInfo`

- <span id="nozzleinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `PrinterTelemetry`

```rust
struct PrinterTelemetry {
    pub gcode_state: Option<String>,
    pub command: Option<String>,
    pub gcode_file: Option<String>,
    pub subtask_name: Option<String>,
    pub subtask_id: Option<String>,
    pub layer_num: Option<i32>,
    pub total_layers: Option<i32>,
    pub mc_remaining_time: Option<i32>,
    pub spd_lvl: Option<u8>,
    pub spd_mag: Option<u16>,
    pub mc_percent: Option<i32>,
    pub mc_print_sub_stage: Option<i32>,
    pub mc_print_stage: Option<String>,
    pub home_flag: Option<u32>,
    pub stat: Option<String>,
    pub stg_cur: Option<i32>,
    pub print_error: Option<u32>,
    pub hms: Option<Vec<super::diagnostics::HmsEntry>>,
    pub sdcard: Option<bool>,
    pub wifi_signal: Option<String>,
    pub net: Option<NetInfo>,
    pub cooling_fan_speed: Option<String>,
    pub big_fan1_speed: Option<String>,
    pub big_fan2_speed: Option<String>,
    pub heatbreak_fan_speed: Option<String>,
    pub nozzle_target_temper: Option<f64>,
    pub nozzle_temper: Option<super::WireTemp>,
    pub bed_temper: Option<f64>,
    pub bed_target_temper: Option<f64>,
    pub chamber_temper: Option<f64>,
    pub ipcam: Option<Box<super::diagnostics::IpcamTelemetry>>,
    pub xcam: Option<Box<super::xcam::XcamTelemetry>>,
    pub ams: Option<Box<super::ams::AmsStatusReport>>,
    pub p_list: Option<PrintPauseList>,
    pub ams_status: Option<i32>,
    pub ams_mapping: Vec<i32>,
    pub vt_tray: Option<Box<super::ams::VirtualTray>>,
    pub vir_slot: Option<Vec<super::ams::VirtualTray>>,
    pub refill_info: Option<Box<super::refill::RefillInfo>>,
    pub device: Option<Box<super::device::DeviceTelemetry>>,
    pub fun: Option<String>,
    pub fun2: Option<String>,
    pub print_type: Option<String>,
    pub lights_report: Option<Vec<LightReport>>,
    pub gcode_file_prepare_percent: Option<String>,
    pub hw_switch_state: Option<i32>,
    pub s_obj: Option<Vec<i32>>,
    pub nozzle_type: Option<String>,
    pub nozzle_diameter: Option<String>,
    pub fan_gear: Option<u32>,
    pub print_gcode_action: Option<i32>,
    pub print_real_action: Option<i32>,
    pub task_id: Option<String>,
    pub job_id: Option<String>,
    pub job_attr: Option<u32>,
    pub remain_time: Option<i32>,
    pub cfg: Option<String>,
    pub aux: Option<String>,
    pub flag3: Option<u32>,
    pub stg: Option<Vec<i32>>,
    pub mapping: Option<Vec<i32>>,
    pub gcode_start_time: Option<String>,
    pub cali_version: Option<i32>,
    pub support_flow_calibration: Option<bool>,
    pub support_filament_remain_edit: Option<bool>,
    pub support_filament_remain_edit_rfid: Option<bool>,
    pub err: Option<String>,
    pub fail_reason: Option<String>,
    pub canvas_id: Option<String>,
    pub design_id: Option<String>,
    pub model_id: Option<String>,
    pub plate_idx: Option<i32>,
    pub profile_id: Option<String>,
    pub project_id: Option<String>,
    pub batch_id: Option<String>,
}
```

Core printer state machine telemetry, containing kinematics, thermal targets, auxiliary fan configurations, and connected AMS arrays.

Most fields mirror the wire as-is. Where a decoded accessor exists, prefer it over reading the
raw field and re-implementing the decode:

| Instead of the raw field | Use |
| :--- | :--- |
| `stg_cur`, `stg` | [`current_stage`](telemetry/report/index.md#printertelemetry) (gated on `gcode_state` [REF-MQTT-IDLEBUG]), [`stage_queue`](telemetry/report/index.md#printertelemetry) |
| `aux` bits 12–13, `home_flag` bits 8–9, `sdcard` | [`sdcard_status`](telemetry/report/index.md#printertelemetry) |
| `gcode_state` | [`print_status`](telemetry/report/index.md#printertelemetry) |
| `home_flag` bit 23, `stat` | [`is_door_open_from_home_flag`](telemetry/report/index.md#printertelemetry), [`is_door_open_from_stat`](telemetry/report/index.md#printertelemetry) |
| `home_flag` bit 3 | [`is_220v_power`](telemetry/report/index.md#printertelemetry) |
| `net.conf`, `wifi_signal` | [`is_ethernet_active`](telemetry/report/index.md#printertelemetry), with [`is_ethernet_active_via_wifi_signal`](telemetry/report/index.md#printertelemetry) as the fallback |
| `gcode_start_time` | [`gcode_start_time_secs`](telemetry/report/index.md#printertelemetry) |
| `chamber_temper` (packed) | [`chamber_temperatures`](telemetry/report/index.md#printertelemetry) |
| `bed_temper` / `device.bed` | [`TelemetryReport::bed_temperatures`](telemetry/index.md#telemetryreport) |
| `nozzle_temper` / `device.extruder` | [`TelemetryReport::nozzle_temperatures`](telemetry/index.md#telemetryreport) |
| `*_fan_speed` | [`TelemetryReport::fan_percent`](telemetry/index.md#telemetryreport) |
| `device`, `fun`, `fun2` | [`TelemetryReport::device`](telemetry/index.md#telemetryreport), [`fun`](telemetry/index.md#telemetryreport), [`fun2_bit`](telemetry/index.md#telemetryreport) (both wire locations) |
| `ipcam.*` toggles | [`IpcamTelemetry::recording`](telemetry/diagnostics/index.md#ipcamtelemetry), [`timelapse_enabled`](telemetry/diagnostics/index.md#ipcamtelemetry) |
| `lights_report[]` | [`LightReport::is_on`](telemetry/report/index.md#lightreport), [`LightReport::led_node`](telemetry/report/index.md#lightreport), [`LightReport::light_mode`](telemetry/report/index.md#lightreport) |
| `xcam.cfg`, `xcam.halt_print_sensitivity` | the `XcamTelemetry` detector accessors, [`halt_print_sensitivity_level`](telemetry/xcam/index.md#xcamtelemetry) |

#### Fields

- **`gcode_state`**: `Option<String>`

  High-level execution status of the G-code processor (e.g., "IDLE", "RUNNING", "PAUSE").

- **`command`**: `Option<String>`

  Wire command name this frame arrived under (`"push_status"`/`"pushall"` for genuine
  telemetry pushes; a command-echo response — e.g. `"extrusion_cali_get"` — shares this
  same `print` envelope and can otherwise deserialize as an emptyish telemetry report
  [see poll_telemetry's command-echo filter].

- **`gcode_file`**: `Option<String>`

  Path or parent project file currently loaded for execution.

- **`subtask_name`**: `Option<String>`

  User-assigned name of the active print queue task.

- **`subtask_id`**: `Option<String>`

  Hardware-enforced unique 32-bit transaction identifier tracking active jobs.

- **`layer_num`**: `Option<i32>`

  Active layer progress tracker.
  
  Permissive: bambuddy's `_probe_number` coerces this because "firmware is inconsistent
  about whether these arrive as ints or as numeric strings". BambuStudio reads it as a
  bare `get<int>()` and does not corroborate the string form, so the permissive binding is
  defensive rather than confirmed — it costs nothing and cannot fail a frame.

- **`total_layers`**: `Option<i32>`

  Total layers within the sliced print pipeline.
  Wire sends as `total_layer_num`; `total_layers` accepted for compatibility.
  
  Permissive on the same single-source basis as `layer_num`.

- **`mc_remaining_time`**: `Option<i32>`

  Estimated remaining print duration, in **minutes**.
  
  The wire unit is minutes, not seconds — BambuStudio multiplies by 60 on both parse arms
  to reach its own seconds-based `mc_left_time` (`DeviceManager.cpp`), and
  bambuddy does the same (`notification_service.py`, "in minutes, convert to
  seconds"). Callers wanting seconds must multiply.
  
  Permissive: BambuStudio branches on `is_string()` here, so the quoted form is real.

- **`spd_lvl`**: `Option<u8>`

  Active speed profile level (1=Silent, 2=Standard, 3=Sport, 4=Ludicrous).

- **`spd_mag`**: `Option<u16>`

  Speed magnitude as a percentage of the nominal feedrate.

- **`mc_percent`**: `Option<i32>`

  Motion controller progress percentage (0–100).
  
  Permissive: BambuStudio branches on `is_string()` (`DeviceManager.cpp`) and
  bambuddy coerces via `float()`/`_probe_number`, so the quoted form is confirmed.

- **`mc_print_sub_stage`**: `Option<i32>`

  Print sub-stage identifier tracking granular execution phases within the active print stage.

- **`mc_print_stage`**: `Option<String>`

  Motion controller print stage.
  
  Captures show the quoted form (`"2"`), but BambuStudio parses both an `is_string()` and
  an `is_number()` arm, so a bare number must not fail the frame. A numeric wire value is
  normalized to its decimal text.

- **`home_flag`**: `Option<u32>`

  Kinematics flag field tracking homing states, networking interfaces, and door nodes.
  
  Transmitted as a signed 32-bit int on the wire [REF-HOMEFLAG]; bit 31 set produces a
  negative JSON number that a bare `u32` target rejects, failing the whole telemetry
  message's deserialize. Masked into `u32` via `deserialize_permissive_opt_flags`.

- **`stat`**: `Option<String>`

  State field used in newer enclosed printer lines to track sensors (e.g., door status hex strings).

- **`stg_cur`**: `Option<i32>`

  Stage currently executing, drawn from the same ID space as [`Self::stg`](telemetry/report/index.md#printertelemetry).
  
  Reads `0` ("printing") while genuinely idle on A1/P1 firmware [REF-MQTT-IDLEBUG], so the
  stage accessor gates it on `gcode_state` for every model rather than per-model quirk.
  
  Emitted in incremental pushes, so it is usable for real-time stage tracking subject to
  the [REF-MQTT-IDLEBUG] `gcode_state` gate — A1/P1 firmware reports `0` ("printing") while
  genuinely idle, so the value means nothing unless `gcode_state` is `RUNNING` or `PAUSE`.

- **`print_error`**: `Option<u32>`

  Active error code register, packed as a 32-bit integer [REF-DIAG-HMS].

- **`hms`**: `Option<Vec<super::diagnostics::HmsEntry>>`

  Active hardware fault and diagnostic alert entries [REF-DIAG-HMS].

- **`sdcard`**: `Option<bool>`

  Top-level MicroSD presence flag, sent as a bool, an integer or a string such as `"HAS_SDCARD_NORMAL"`.
  
  `None` when this frame doesn't carry it — distinct from `Some(false)`, "no card". It
  cannot report a degraded card; prefer [`sdcard_status`](telemetry/report/index.md#printertelemetry), which reads
  the richer bit fields first.

- **`wifi_signal`**: `Option<String>`

  Raw wireless network reception scale returned as a formatted string (e.g. "-52dBm").

- **`net`**: `Option<NetInfo>`

  Network interface state, nested as `print.net` on the wire.

- **`cooling_fan_speed`**: `Option<String>`

  On-board part cooling fan speed (represented as discrete steps 0 to 15) [REF-CLIM-FANS].

- **`big_fan1_speed`**: `Option<String>`

  On-board auxiliary fan speed (represented as discrete steps 0 to 15).

- **`big_fan2_speed`**: `Option<String>`

  On-board filtration or chamber exhaust fan speed (represented as discrete steps 0 to 15).

- **`heatbreak_fan_speed`**: `Option<String>`

  On-board toolhead heatbreak fan speed (represented as discrete steps 0 to 15).

- **`nozzle_target_temper`**: `Option<f64>`

  Hotend target temperature register.
  
  Wire sends both integers and floats depending on model. Never composite-packed —
  unlike `chamber_temper`, no unpacking is needed here.

- **`nozzle_temper`**: `Option<super::WireTemp>`

  Hotend actual temperature register.
  
  Wire sends both integers and floats depending on model [REF-THER-DECODE]. A value that
  can't be read is [`WireTemp::Unreadable`](telemetry/loose/index.md#wiretemp), not `None`: the
  cold-extrusion check refuses on it.

- **`bed_temper`**: `Option<f64>`

  Heated build-plate temperature register (actual value; never composite-packed).

- **`bed_target_temper`**: `Option<f64>`

  Bed target temperature, sent alongside `bed_temper` (old-gen models; never composite-packed).

- **`chamber_temper`**: `Option<f64>`

  Active chamber heater or sensor telemetry (actual, target, or composite packed).

- **`ipcam`**: `Option<Box<super::diagnostics::IpcamTelemetry>>`

  Camera and recording telemetry. Nested as `print.ipcam` on the wire.

- **`xcam`**: `Option<Box<super::xcam::XcamTelemetry>>`

  AI detection settings (spaghetti detection, first-layer inspection, etc.).
  
  Appears to be pushall-only — no incremental `msg: 1` frame in this repo's captures
  carries it. Prefer [`xcam`](telemetry/xcam/index.md), which caches and merges it.

- **`ams`**: `Option<Box<super::ams::AmsStatusReport>>`

  AMS expansion bus status container [REF-AMS-DECODE].

- **`p_list`**: `Option<PrintPauseList>`

  Schedule of pauses the firmware plans for the running job. Nested as `print.p_list`.
  
  Present only while a job with scheduled pauses (e.g. filament swaps) is loaded; absent
  otherwise, which is not an error.

- **`ams_status`**: `Option<i32>`

  Combined AMS state bitmask (lower 8 bits = sub status, bits 8–15 = main status).

- **`ams_mapping`**: `Vec<i32>`

  Slicer-mapped material assignment channels configured during print dispatch [REF-AMS-MAP].
  
  Raw wire values. A print started on the printer's screen names an AMS-HT tray here as
  `ams_id * 4` (`512` for unit `128`), not the `128..=135` a dispatched flat mapping uses
  (bambuddy `ams_ht_from_flat_mapping`, `tray_ids.py`; single-source).

- **`vt_tray`**: `Option<Box<super::ams::VirtualTray>>`

  Virtual/external spool holder state on single-nozzle platforms (P1S, P1P, A1, X1C, H2S).
  Dual-nozzle IDEX platforms (H2D, H2D Pro, X2D) report `vir_slot` instead [REF-AMS-DECODE].

- **`vir_slot`**: `Option<Vec<super::ams::VirtualTray>>`

  IDEX external spool holder array. Each entry uses the same schema as `VirtualTray`.

- **`refill_info`**: `Option<Box<super::refill::RefillInfo>>`

  The AMS refill groups (`print.RefillInfo`), on firmware whose `fun2` bit 25 is set.
  
  A push carrying the key replaces the whole list. Single-source (BambuStudio); the only
  capture is an empty array from an H3C and a P3C. Prefer `crate::client::Telemetry::refill_info`, which caches it.

- **`device`**: `Option<Box<super::device::DeviceTelemetry>>`

  Device sub-object nested inside pushall `print` envelope on H2/P2/X2 models.
  Contains CTC, nozzle, and airduct telemetry for enclosed printers.

- **`fun`**: `Option<String>`

  Developer LAN Mode bitmask field (hex string) nested inside `print` [REF-MQTT-ENV §3.2.1].

- **`fun2`**: `Option<String>`

  Second capability bitfield (hex string), distinct from [`fun`](telemetry/report/index.md#printertelemetry).
  
  Carries the printer's own firmware capability flags — most importantly bit 5,
  remote-dry support. Read via [`fun2_bit`](telemetry/index.md#telemetryreport) rather than directly:
  BambuStudio notes this string "may have infinite length" (`DeviceManager.cpp`) and
  reads it with a no-border bit extractor, so it must not be parsed into a fixed-width
  integer the way `fun` is.

- **`print_type`**: `Option<String>`

  Print source identifier (e.g. `"cloud"`, `"local"`, `"idle"`).

- **`lights_report`**: `Option<Vec<LightReport>>`

  Chamber/work/heatbed light states array.

- **`gcode_file_prepare_percent`**: `Option<String>`

  File download progress percentage (sent as string).

- **`hw_switch_state`**: `Option<i32>`

  Legacy main-extruder filament sensor state -- **not** a boolean, and not
  per-extruder.
  
  BambuStudio assigns this value unmodified to `MAIN_EXTRUDER_ID` only
  (`DeviceManager.cpp`, `parse_json`) and never bitmask-decodes it, so no
  interpretation beyond "non-zero means the main extruder reports filament" is
  confirmed. Dual-nozzle hardware (H2S/P2S/X2D-class) is observed sending values
  above 1 (`2` and `3` in captured telemetry), so a `== 1` comparison misreads
  those models.
  
  For per-extruder filament state on dual-nozzle models, read
  [`ExtruderCollection`](telemetry/device/index.md) /
  [`ExtruderInfo`](telemetry/device/index.md) instead, which model the V2
  per-extruder `info` bit field BambuStudio actually uses for the deputy extruder
  (`DevExtruderSystem.cpp`, `ExtderSystemParser::ParseV2_0`).

- **`s_obj`**: `Option<Vec<i32>>`

  Skipped object IDs during selective printing.
  
  A P1S sends this only in full status reports, so `None` means "not in this frame", not
  "nothing skipped". Keep the last list seen until the job changes.

- **`nozzle_type`**: `Option<String>`

  Legacy single-nozzle type string (pre-IDEX models).

- **`nozzle_diameter`**: `Option<String>`

  Legacy single-nozzle diameter string (pre-IDEX models).

- **`fan_gear`**: `Option<u32>`

  Fan gear composite bitmask.

- **`print_gcode_action`**: `Option<i32>`

  G-code action state (H2/X2 models).

- **`print_real_action`**: `Option<i32>`

  Real action state (H2/X2 models).

- **`task_id`**: `Option<String>`

  Cloud task identifier.

- **`job_id`**: `Option<String>`

  Cloud job identifier.

- **`job_attr`**: `Option<u32>`

  Job attribute bitmask; bits 4-7 are the job state that decides whether a remote resume is allowed.
  
  BambuStudio reads only those bits (`jobState_`, `DeviceManager.cpp`) and refuses to resume
  a job whose state is above `1`, such as a laser job (`check_resume_condition`). The
  resuming methods of `PrinterClient` refuse it too, for instance
  [`resume_print`](../client/index.md#printerclient). The other bits are
  unrecorded.

- **`remain_time`**: `Option<i32>`

  Alternative remaining time field (minutes).
  
  Prefer [`mc_remaining_time`](telemetry/report/index.md#printertelemetry): it is the field BambuStudio reads
  for the ETA (`DeviceManager.cpp`) and the one `PrinterClient::print_progress`
  tracks. This one is kept for completeness; nothing in either upstream client prefers it.

- **`cfg`**: `Option<String>`

  Hex config bitmask string of user-facing printer settings [REF-MQTT-TELEMETRY].
  
  Bit 18 is AMS Filament Backup (auto-refill), confirmed against both upstreams:
  BambuStudio decodes it as `SetAutoRefillEnabled(get_flag_bits(cfg, 18))`
  (`DeviceManager.cpp`, the `/*cfg*/` block), and `DevFilaSystem::CanShowFilamentBackup()`
  gates the "Filament Backup" UI on that same `IsAutoRefillEnabled()` — the auto-refill
  flag and the feature's user-facing name are the same thing. bambuddy reads the identical
  position in `parse_ams_filament_backup_from_cfg` (`services/bambu_mqtt.py`).
  
  P1P, P1S, A1 and A1 Mini omit `cfg` entirely, so absent is not "off" — hence `Option`.
  Those families carry Filament Backup in [`home_flag`](telemetry/report/index.md#printertelemetry) bit 10 instead
  (BambuStudio's `parse_home_flag`; bambuddy #3259).
  
  For decoded settings, use the getters on `PrinterClient` (`prompt_sound_enabled`,
  `filament_backup_enabled`, `door_open_check`, ...): they prefer `cfg`, fall back to
  `home_flag`, and cache across frames, since one frame can't tell `cfg` absent from
  unsent.

- **`aux`**: `Option<String>`

  Auxiliary state hex string, sent only by firmware using BambuStudio's "np" payload format.
  
  Its *presence* is one quarter of BambuStudio's `check_enable_np` probe
  (`DeviceManager.cpp`) — see [`Self::reports_np_format`](telemetry/report/index.md#printertelemetry). BambuStudio reads it
  as a string (`DeviceManager.cpp`).

- **`flag3`**: `Option<u32>`

  Third capability bitfield.
  
  Bit 9 is BambuStudio's `is_enable_ams_np`, the AMS-side "np" flag
  (`DeviceManager.cpp`), read alongside the `cfg`/`fun`/`aux`/`stat` probe — see
  [`Self::reports_np_format`](telemetry/report/index.md#printertelemetry). Bit 3 is editing filament settings during a print, see
  `Capabilities::filament_setting_while_printing_support`. Bit 20 is timelapse memory, see
  `Capabilities::timelapse_memory_support`. Masked into `u32` like
  [`home_flag`](telemetry/report/index.md#printertelemetry).

- **`stg`**: `Option<Vec<i32>>`

  Stage queue for the run in progress — the stages still to execute, emptied to `[]` at
  `FINISH`.
  
  Emitted in incremental (`msg: 1`) pushes, not only in `pushall` — see [REF-MQTT-IDLEBUG],
  which corrects an earlier claim to the contrary. For a standalone `calibration` command
  the queue tracks the option bitmask: bed-leveling alone gives `[14, 1]`, bed-leveling
  plus vibration compensation gives `[14, 1, 3]` (P1S, firmware `01.10.00.00`). Stage IDs
  follow BambuStudio's `get_stage_string` table; decode them with [`Self::stage_queue`](telemetry/report/index.md#printertelemetry).
  
  Reflects what the firmware actually accepted: unsupported option bits are dropped from
  the queue without an error or a failed ack. [`start_calibration()`](../client/index.md#printerclient)
  masks those bits up front so a caller does not have to diff this against the request.

- **`mapping`**: `Option<Vec<i32>>`

  Per-filament AMS tray mapping of the running print.
  
  Each entry is `ams_id * 256 + slot_id`, and `65535` means unmapped (BambuStudio
  `DeviceManager.cpp`). It is task-level state: an idle H2 keeps reporting the
  previous print's mapping, so it is meaningful only while a print runs.

- **`gcode_start_time`**: `Option<String>`

  Print start time as Unix epoch seconds in a decimal string (e.g. `"1681479206"`); see
  [`gcode_start_time_secs`](telemetry/report/index.md#printertelemetry).
  
  Read from the printer's own clock, which LAN-mode printers don't keep synced. Not seen in
  local-print captures; see `reference/03_mqtt_telemetry.md`.

- **`cali_version`**: `Option<i32>`

  Version of the printer's stored PA (K-value) profiles; `-1` means not initialized.
  
  BambuStudio offers its stored-profile picker for a loaded filament only once this reads
  above `-1` (`DevCalib::IsVersionInited`) — see
  [`ModelQuirks::k_profile_selection_support`](../quirks/index.md#modelquirks).

- **`support_flow_calibration`**: `Option<bool>`

  Whether the printer runs flow dynamics calibration as part of a print job.
  
  BambuStudio reads it into the same `is_support_pa_calibration` the `fun` and `home_flag`
  bits set (`DeviceManager.cpp`) — see
  [`ModelQuirks::pa_calibration_support`](../quirks/index.md#modelquirks).
  Its value there comes from the printer profile (`resources/printers/<type>.json`), which
  BambuStudio merges under each full message. No capture shows a printer sending it.

- **`support_filament_remain_edit`**: `Option<bool>`

  Whether the printer lets a tray's spool weight be edited (`set_filament_weight`).
  
  Normally `None`: BambuStudio takes the value from its printer profile
  (`resources/printers/<type>.json`, `true` for the H3C and P3C only), which it merges under
  each full message, and no capture shows a printer sending it. A message that did carry it
  would override the profile. BambuStudio shows its weight fields only when it is set
  (`DevConfig::ParsePrintOptionsConfig`); a Bambu RFID spool also needs
  [`support_filament_remain_edit_rfid`](telemetry/report/index.md#printertelemetry). Read
  `Telemetry::filament_weight_edit_support`,
  which applies the model rule, instead of this field.
  BambuStudio's getter takes a JSON boolean only; this crate also reads an integer or a
  string, like every other boolean here.

- **`support_filament_remain_edit_rfid`**: `Option<bool>`

  Whether the printer also lets the weight of a Bambu RFID spool be edited.
  
  BambuStudio's `m_support_filament_remain_edit_rfid`, from the same printer profiles as
  [`support_filament_remain_edit`](telemetry/report/index.md#printertelemetry); it is the extra
  capability an RFID spool needs on top of that one (`can_edit_filament_weight`).

- **`err`**: `Option<String>`

  Error string field.

- **`fail_reason`**: `Option<String>`

  Failure reason description.

- **`canvas_id`**: `Option<String>`

  Cloud canvas project ID.

- **`design_id`**: `Option<String>`

  Cloud design ID.

- **`model_id`**: `Option<String>`

  Cloud model ID.

- **`plate_idx`**: `Option<i32>`

  Which plate of a multi-plate 3MF the current job was sliced for.
  
  Needed to pull the right plate's metadata — thumbnail, filament list, bed temperature —
  out of the project file, since a 3MF's per-plate data is indexed on exactly this. It is
  also authoritative over the 3MF's own `slice_info`, which can name a different plate on
  a retained or reused archive.
  
  Firmware sends this as **either a number or a decimal string** — BambuStudio branches on
  `is_number()` / `is_string()` for exactly this field (`DeviceManager.cpp`), so
  the permissive deserializer is load-bearing rather than defensive: a bare `Option<i32>`
  would fail the entire telemetry frame on the string form.

- **`profile_id`**: `Option<String>`

  Cloud profile ID.

- **`project_id`**: `Option<String>`

  Cloud project ID.

- **`batch_id`**: `Option<String>`

  Cloud batch ID.

#### Implementations

- <span id="printertelemetry-gcode-start-time-secs"></span>`fn gcode_start_time_secs(&self) -> Option<u64>`

  [`gcode_start_time`](telemetry/report/index.md#printertelemetry) parsed to epoch seconds.

- <span id="printertelemetry-reports-np-format"></span>`fn reports_np_format(&self) -> bool`

  Returns true if this frame shows the firmware uses BambuStudio's "np" payload format.

  This is not the MQTT version — the transport is MQTT 3.1.1 on every printer. It is a
  firmware-side difference in which JSON fields and commands the printer understands.
  BambuStudio tracks it as `is_enable_np` / `is_enable_ams_np` and never expands "np"; the
  name here follows it rather than guessing.

  Mirrors BambuStudio's selector (`StatusPanel.cpp`,
  `obj->is_enable_np || obj->is_enable_ams_np`): either `cfg`, `fun`, `aux` and `stat` are
  all present (`check_enable_np`, `DeviceManager.cpp`), or `flag3` bit 9 is set
  (`DeviceManager.cpp`). `false` means this frame didn't show it, which on a partial
  frame is not proof the firmware lacks it.

- <span id="printertelemetry-reports-np-payload"></span>`fn reports_np_payload(&self) -> bool`

  Returns true if this frame carries BambuStudio's `is_enable_np` probe alone.

  That is `cfg`, `fun`, `aux` and `stat` all present (`check_enable_np`,
  `DeviceManager.cpp`). Unlike [`Self::reports_np_format`](telemetry/report/index.md#printertelemetry) it leaves out `flag3` bit 9
  (`is_enable_ams_np`, the RFID selector). Studio's extrusion commands branch on
  `is_enable_np` only (`StatusPanel::on_axis_ctrl_e_up_10`, `run_extrude`), so
  `PrinterClient::extrude` selects on this one. `false` on a partial frame is not proof
  the firmware lacks it.

- <span id="printertelemetry-current-stage"></span>`fn current_stage(&self) -> Option<PrintStage>` — [`PrintStage`](telemetry/stage/index.md#printstage)

  Returns the stage currently executing, decoded, or `None` when it cannot be trusted.

  Applies the [REF-MQTT-IDLEBUG] gate: A1/P1 firmware reports `stg_cur = 0` ("printing")
  while genuinely idle, so this returns `None` unless `gcode_state` is `RUNNING` or `PAUSE`.
  That gate matters more once the value is typed than it did when it was a bare `i32` — a
  [`PrintStage::Printing`](telemetry/stage/index.md#printstage) rendered in a UI reads as authoritative. Use
  [`Self::current_stage_ungated`](telemetry/report/index.md#printertelemetry) only when you are applying your own gate.

  A `Some(PrintStage::Idle)` during a run is not a bug and not completion: after the last
  queued stage finishes, `stg_cur` reads idle for the tail of the run.

- <span id="printertelemetry-print-status"></span>`fn print_status(&self) -> Option<PrintStatus>` — [`PrintStatus`](control/index.md#printstatus)

  Classifies `gcode_state`; `None` when this frame doesn't carry it.

- <span id="printertelemetry-current-stage-ungated"></span>`fn current_stage_ungated(&self) -> Option<PrintStage>` — [`PrintStage`](telemetry/stage/index.md#printstage)

  Decodes `stg_cur` with no [REF-MQTT-IDLEBUG] gate applied.

  Prefer [`Self::current_stage`](telemetry/report/index.md#printertelemetry). This exists for callers applying their own state gate;
  on an A1 or P1 the raw value is `0` ("printing") when the machine is idle.

- <span id="printertelemetry-stage-queue"></span>`fn stage_queue(&self) -> Vec<PrintStage>` — [`PrintStage`](telemetry/stage/index.md#printstage)

  Decodes the queued stage list, in wire order.

  Needs no state gate — the idle-bug anomaly is specific to `stg_cur`, and an empty or
  absent queue is unambiguous. Returns an empty `Vec` when `stg` is absent; the queue also
  legitimately empties to `[]` at `FINISH`.

- <span id="printertelemetry-chamber-temperatures"></span>`fn chamber_temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../client/index.md#heatertemps)

  The chamber's temperatures, unpacked from `chamber_temper`; `None` when this frame doesn't carry it.

  Values above 500 are composite-packed `(target << 16) | actual` on models with an active
  chamber heater; at or below 500 the value is the reading itself with target `0`, which is
  what every model without a heater sends, so the unpack is correct on both.

- <span id="printertelemetry-is-ethernet-active"></span>`fn is_ethernet_active(&self) -> bool`

  Evaluates whether the physical printer is connected via wired Ethernet [REF-NET-PORTS].

  Previously inspected bit 18 (`0x00040000`) of `home_flag`, following a
  pybambu-sourced heuristic. Both first-party clients (BambuStudio's
  `DevPrintOptions.cpp`, OrcaSlicer identically) actually decode that bit as
  `is_support_prompt_sound_detection`, unrelated to networking — confirmed wrong, not
  merely disputed. Real wired-ethernet state comes from `print.net.conf` bit 0
  (`DeviceManager.cpp`: `network_wired = (net.conf & 0x1) != 0`). Returns `false`
  (not `None`) when `net`/`net.conf` haven't been observed yet, matching
  `is_ethernet_active_via_wifi_signal()`'s existing no-signal-observed convention.

- <span id="printertelemetry-is-ethernet-active-via-wifi-signal"></span>`fn is_ethernet_active_via_wifi_signal(&self) -> bool`

  Evaluates whether the physical printer is connected via wired Ethernet using the `wifi_signal` sentinel value [REF-NET-PORTS], as a fallback for firmware that doesn't populate `print.net.conf`.

  A printer with no wifi signal to report (i.e. running wired-only) sends a fixed
  `wifi_signal` of `"-90dBm"`. Prefer `is_ethernet_active()` — this heuristic is kept
  only as a fallback for firmware that doesn't send `net.conf`.

- <span id="printertelemetry-is-220v-power"></span>`fn is_220v_power(&self) -> bool`

  Evaluates whether the printer's mains power supply is wired for the 220V region, based on bit 3 (`0x00000008`) of the `home_flag` register.

  Used by [`crate::quirks::ModelQuirks::bed_temp_max`](../quirks/index.md#modelquirks) on X1C, where the safe bed
  temperature ceiling is genuinely voltage-dependent (110°C @220V, 120°C @110V per the
  official spec sheet.

- <span id="printertelemetry-sdcard-state"></span>`fn sdcard_state(&self) -> Option<SdcardState>` — [`SdcardState`](telemetry/report/index.md#sdcardstate)

  Evaluates the SD-card presence/health state from `home_flag` bits 8–9 alone. See
  [`SdcardState`](telemetry/report/index.md#sdcardstate)'s doc comment for verification sources, and prefer
  [`sdcard_status`](telemetry/report/index.md#printertelemetry), which also reads `aux` and the `sdcard` flag.
  Returns `None` when this frame doesn't carry `home_flag` — distinct from `Some(NoSdcard)`.

- <span id="printertelemetry-sdcard-status"></span>`fn sdcard_status(&self) -> Option<SdcardState>` — [`SdcardState`](telemetry/report/index.md#sdcardstate)

  The SD-card state from whichever signal this frame carries, in BambuStudio's precedence.

  BambuStudio reads all three and lets the later one win (`DeviceManager.cpp`): the
  top-level `sdcard` flag (`DevStorage::ParseV1_0`), then `home_flag` bits 8–9
  (`parse_home_flag`, `:1075`), then — on "np" firmware — `aux` bits 12–13 (`:4514`). This
  returns the first present of `aux`, `home_flag`, `sdcard`, which is the same answer.

  bambuddy reads only `sdcard`, saying heartbeat pushes clear `home_flag` bits 8–9 with a
  card inserted (`bambu_mqtt.py`). BambuStudio, the authoritative source, reads the
  bits on every frame that carries `home_flag`, so they are followed here; see
  `reference/03_mqtt_telemetry.md` for the disagreement.

- <span id="printertelemetry-air-purifier-present"></span>`fn air_purifier_present(&self) -> Option<bool>`

  Whether this frame's `aux` bit 37 reports an air purifier (APS) fitted (BambuStudio `DevAirPurifier`).

  `None` when the frame carries no `aux` (or an empty one), as BambuStudio leaves its
  presence flag untouched then. Distinct from `Some(false)`, a reported absence.

- <span id="printertelemetry-filament-switch-installed"></span>`fn filament_switch_installed(&self) -> Option<bool>`

  Whether this frame's `aux` bit 29 reports a Filament Track Switch installed (BambuStudio `DevFilaSwitch`).

  `None` when the frame carries no `aux` (or an empty one), as BambuStudio leaves its
  installed flag untouched then. Distinct from `Some(false)`, a reported absence.

- <span id="printertelemetry-is-door-open-from-home-flag"></span>`fn is_door_open_from_home_flag(&self) -> bool`

  Reads door sensor state from bit 23 of the `home_flag` register [REF-NET-DOOR].

  Used by X1 series models where the door sensor is wired to the home_flag bitmask.

- <span id="printertelemetry-is-door-open-from-stat"></span>`fn is_door_open_from_stat(&self) -> bool`

  Reads door sensor state from bit 23 of the parsed hexadecimal `stat` field [REF-NET-DOOR].

  Used by H2, P2, and X2 series models where the door sensor state is encoded in the `stat` string.

- <span id="printertelemetry-top-cover-open"></span>`fn top_cover_open(&self) -> Option<bool>`

  Reads the top cover state from bit 24 of the parsed hexadecimal `stat` field [REF-NET-DOOR].

  `Some(true)` open, `Some(false)` closed, `None` when `stat` is absent or unreadable. Reads
  `stat` only: `home_flag` bit 24 is the unrelated nozzle blob detection setting. Whether
  the model has a top cover sensor is the caller's question
  ([`DoorSensor::Stat`](../quirks/index.md#doorsensor)).

- <span id="printertelemetry-door-state"></span>`fn door_state(&self, sensor: crate::quirks::DoorSensor) -> Option<bool>` — [`DoorSensor`](../quirks/index.md#doorsensor)

  Reads the door state from wherever `sensor` says this model reports it [REF-NET-DOOR].

  `Some(true)` open, `Some(false)` closed, `None` when the model has no sensor or this frame
  doesn't carry a readable field — never a guess of "closed". Get `sensor` from
  [`ModelQuirks::door_sensor`](../quirks/index.md#modelquirks).

#### Trait Implementations

##### `impl Clone for PrinterTelemetry`

- <span id="printertelemetry-clone"></span>`fn clone(&self) -> PrinterTelemetry` — [`PrinterTelemetry`](telemetry/report/index.md#printertelemetry)

##### `impl Debug for PrinterTelemetry`

- <span id="printertelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for PrinterTelemetry`

- <span id="printertelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for PrinterTelemetry`

##### `impl Serialize for PrinterTelemetry`

- <span id="printertelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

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

- <span id="refillcolor-clone"></span>`fn clone(&self) -> RefillColor` — [`RefillColor`](telemetry/refill/index.md#refillcolor)

##### `impl Debug for RefillColor`

- <span id="refillcolor-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillColor`

- <span id="refillcolor-default"></span>`fn default() -> RefillColor` — [`RefillColor`](telemetry/refill/index.md#refillcolor)

##### `impl Deserialize<'de> for RefillColor`

- <span id="refillcolor-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillColor`

##### `impl Eq for RefillColor`

##### `impl PartialEq for RefillColor`

- <span id="refillcolor-partialeq-eq"></span>`fn eq(&self, other: &RefillColor) -> bool` — [`RefillColor`](telemetry/refill/index.md#refillcolor)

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

- <span id="refillgroup-slots"></span>`fn slots(&self) -> impl Iterator<Item = RefillSlot> + '_` — [`RefillSlot`](telemetry/refill/index.md#refillslot)

  The chain's slots in the printer's order, skipping any entry without a `pos`.

- <span id="refillgroup-head"></span>`fn head(&self) -> Option<RefillSlot>` — [`RefillSlot`](telemetry/refill/index.md#refillslot)

  The slot the printer feeds from first: the first one listed.

  **Inferred.** `RefillInfo` marks no head; BambuStudio creates a group with its first slot
  as `to_pos` and lists the rest after it (`CtrlCreateGroup`), and its group builder
  iterates `spool` in order, but no parser or capture states that the first entry is the head.

- <span id="refillgroup-members"></span>`fn members(&self) -> impl Iterator<Item = RefillSlot> + '_` — [`RefillSlot`](telemetry/refill/index.md#refillslot)

  Every slot after the [`head`](telemetry/refill/index.md#refillgroup), in the printer's order.

- <span id="refillgroup-contains"></span>`fn contains(&self, slot: RefillSlot) -> bool` — [`RefillSlot`](telemetry/refill/index.md#refillslot)

  Whether `slot` is in the chain.

  An A2L-attached AMS Lite is found by either id, `6` or its physical `16`.

#### Trait Implementations

##### `impl Clone for RefillGroup`

- <span id="refillgroup-clone"></span>`fn clone(&self) -> RefillGroup` — [`RefillGroup`](telemetry/refill/index.md#refillgroup)

##### `impl Debug for RefillGroup`

- <span id="refillgroup-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillGroup`

- <span id="refillgroup-default"></span>`fn default() -> RefillGroup` — [`RefillGroup`](telemetry/refill/index.md#refillgroup)

##### `impl Deserialize<'de> for RefillGroup`

- <span id="refillgroup-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillGroup`

##### `impl PartialEq for RefillGroup`

- <span id="refillgroup-partialeq-eq"></span>`fn eq(&self, other: &RefillGroup) -> bool` — [`RefillGroup`](telemetry/refill/index.md#refillgroup)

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

- <span id="refillinfo-group-of"></span>`fn group_of(&self, slot: RefillSlot) -> Option<&RefillGroup>` — [`RefillSlot`](telemetry/refill/index.md#refillslot), [`RefillGroup`](telemetry/refill/index.md#refillgroup)

  The group `slot` belongs to, if any.

- <span id="refillinfo-group-by-tag"></span>`fn group_by_tag(&self, tag: &str) -> Option<&RefillGroup>` — [`RefillGroup`](telemetry/refill/index.md#refillgroup)

  The group whose `tag` is `tag`, the value a reset takes as its `group_tag`.

#### Trait Implementations

##### `impl Clone for RefillInfo`

- <span id="refillinfo-clone"></span>`fn clone(&self) -> RefillInfo` — [`RefillInfo`](telemetry/refill/index.md#refillinfo)

##### `impl Debug for RefillInfo`

- <span id="refillinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillInfo`

- <span id="refillinfo-default"></span>`fn default() -> RefillInfo` — [`RefillInfo`](telemetry/refill/index.md#refillinfo)

##### `impl Deserialize<'de> for RefillInfo`

- <span id="refillinfo-deserialize"></span>`fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, <D as >::Error>`

##### `impl DeserializeOwned for RefillInfo`

##### `impl PartialEq for RefillInfo`

- <span id="refillinfo-partialeq-eq"></span>`fn eq(&self, other: &RefillInfo) -> bool` — [`RefillInfo`](telemetry/refill/index.md#refillinfo)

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

  The nozzle diameter in hundredths of a millimetre; read it with [`diameter_mm`](telemetry/refill/index.md#refillnozzle).

- **`vol`**: `Option<String>`

  The flow type letter: `S`, `H`, `U`, `T` or `E` (BambuStudio's `parse_refill_nozzle_flow_type`); anything else it reads as absent.

#### Implementations

- <span id="refillnozzle-diameter-mm"></span>`fn diameter_mm(&self) -> Option<f64>`

  The nozzle diameter in millimetres.

#### Trait Implementations

##### `impl Clone for RefillNozzle`

- <span id="refillnozzle-clone"></span>`fn clone(&self) -> RefillNozzle` — [`RefillNozzle`](telemetry/refill/index.md#refillnozzle)

##### `impl Debug for RefillNozzle`

- <span id="refillnozzle-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillNozzle`

- <span id="refillnozzle-default"></span>`fn default() -> RefillNozzle` — [`RefillNozzle`](telemetry/refill/index.md#refillnozzle)

##### `impl Deserialize<'de> for RefillNozzle`

- <span id="refillnozzle-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillNozzle`

##### `impl PartialEq for RefillNozzle`

- <span id="refillnozzle-partialeq-eq"></span>`fn eq(&self, other: &RefillNozzle) -> bool` — [`RefillNozzle`](telemetry/refill/index.md#refillnozzle)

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
  supply; [`PrinterClient`](../client/index.md#printerclient) methods translate it.

- <span id="refillslot-from-pos"></span>`const fn from_pos(pos: u32) -> Self`

  Unpacks a wire `pos`, keeping only its low two bytes as BambuStudio does.

#### Trait Implementations

##### `impl Clone for RefillSlot`

- <span id="refillslot-clone"></span>`fn clone(&self) -> RefillSlot` — [`RefillSlot`](telemetry/refill/index.md#refillslot)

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

- <span id="refillslot-partialeq-eq"></span>`fn eq(&self, other: &RefillSlot) -> bool` — [`RefillSlot`](telemetry/refill/index.md#refillslot)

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

  The packed slot, `(ams_id << 8) | slot_id`; decode it with [`slot`](telemetry/refill/index.md#refillspool).

- **`ext`**: `Option<i32>`

  `0` for a link the printer made, `1` for one a user added; decode it with [`origin`](telemetry/refill/index.md#refillspool).

#### Implementations

- <span id="refillspool-slot"></span>`fn slot(&self) -> Option<RefillSlot>` — [`RefillSlot`](telemetry/refill/index.md#refillslot)

  The slot, with the A2L-attached AMS Lite's physical `16` normalized to the crate's `6`.

  `None` when the entry has no `pos`, which BambuStudio skips.

- <span id="refillspool-origin"></span>`fn origin(&self) -> Option<RefillOrigin>` — [`RefillOrigin`](telemetry/refill/index.md#refillorigin)

  Who made the link, `None` for an absent `ext` or one that is neither `0` nor `1`.

#### Trait Implementations

##### `impl Clone for RefillSpool`

- <span id="refillspool-clone"></span>`fn clone(&self) -> RefillSpool` — [`RefillSpool`](telemetry/refill/index.md#refillspool)

##### `impl Debug for RefillSpool`

- <span id="refillspool-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for RefillSpool`

- <span id="refillspool-default"></span>`fn default() -> RefillSpool` — [`RefillSpool`](telemetry/refill/index.md#refillspool)

##### `impl Deserialize<'de> for RefillSpool`

- <span id="refillspool-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillSpool`

##### `impl Eq for RefillSpool`

##### `impl PartialEq for RefillSpool`

- <span id="refillspool-partialeq-eq"></span>`fn eq(&self, other: &RefillSpool) -> bool` — [`RefillSpool`](telemetry/refill/index.md#refillspool)

##### `impl Serialize for RefillSpool`

- <span id="refillspool-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `TelemetryReport`

```rust
struct TelemetryReport {
    pub print: Option<Box<PrinterTelemetry>>,
    // [REDACTED: Private Fields]
}
```

Unified top-level telemetry report received from the printer's local MQTT broker.

Under the over-the-wire schema, updates are typically nested within separate
top-level domains depending on which micro-system published the frame.

#### Fields

- **`print`**: `Option<Box<PrinterTelemetry>>`

  Telemetry parameters representing the physical printer state machine.

#### Implementations

- <span id="telemetryreport-bed-temperatures"></span>`fn bed_temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../client/index.md#heatertemps)

  Returns the bed's temperatures, or `None` when this report carries none.

  Handles the different wire formats across printer generations automatically:
  new-gen composite-packed `device.bed`, pushall-nested `print.device.bed`, and
  old-gen direct `bed_temper`/`bed_target_temper` fields.

  # Example

  ```rust,ignore
  if let Some(bed) = report.bed_temperatures() {
      println!("Bed: {}°C (target {}°C)", bed.actual, bed.target);
  }
  ```

- <span id="telemetryreport-nozzle-temperatures"></span>`fn nozzle_temperatures(&self) -> Vec<NozzleTemps>` — [`NozzleTemps`](../client/index.md#nozzletemps)

  Returns one entry per nozzle this report carries temperatures for, empty when none.

  Prefers per-extruder `device.extruder.info`; falls back to the flat
  `nozzle_temper`/`nozzle_target_temper` fields, including their IDEX routing quirk — see
  `PrinterClient::nozzle_temperatures`.

- <span id="telemetryreport-fan-percent"></span>`fn fan_percent(&self, fan: FanTarget) -> Option<u8>` — [`FanTarget`](control/index.md#fantarget)

  Returns `fan`'s speed as a percentage (0-100), or `None` when this report doesn't carry it.

- <span id="telemetryreport-device"></span>`fn device(&self) -> Option<&DeviceTelemetry>` — [`DeviceTelemetry`](telemetry/device/index.md#devicetelemetry)

  Returns the `DeviceTelemetry` sub-object, checking both wire locations it can arrive at.

  Top-level `device` (incremental updates) is checked first, falling back to
  pushall-nested `print.device` (H2/P2/X2 models). Returns `None` if neither location is
  present. Use this instead of manually checking both locations for
  nozzle/extruder/airduct/ctc/ext_tool sub-telemetry.

- <span id="telemetryreport-fun"></span>`fn fun(&self) -> Option<&str>`

  Returns the `fun` Developer LAN Mode bitmask, checking both wire locations it can
  arrive at.

  Mirrors `device()`'s fallback order — top-level `fun` is checked first,
  falling back to `print.fun` [REF-MQTT-ENV §3.2.1].

- <span id="telemetryreport-is-developer-mode"></span>`fn is_developer_mode(&self) -> Option<bool>`

  Whether Developer LAN Mode is on, from [`fun()`](telemetry/index.md#telemetryreport) — see [`is_developer_mode`](telemetry/index.md#is-developer-mode).

- <span id="telemetryreport-fun2"></span>`fn fun2(&self) -> Option<&str>`

  Returns the `fun2` capability bitfield, checking both wire locations.

  Same first-found-wins order as [`fun`](telemetry/index.md#telemetryreport). Prefer [`fun2_bit`](telemetry/index.md#telemetryreport)
  over parsing this yourself — see [`hex_bit`](telemetry/index.md#hex-bit) for why the string can't go through
  `u64::from_str_radix`.

- <span id="telemetryreport-fun2-bit"></span>`fn fun2_bit(&self, bit: u32) -> Option<bool>`

  Reads a single bit of the `fun2` capability bitfield.

  `None` only when `fun2` is absent or carries no hex digits at all — "the printer didn't
  say", which is distinct from a bit that is present and clear. A bit index past the end of
  the string reads `false`, matching BambuStudio's extractor, which returns `0` rather than
  failing (`DevUtil.cpp`).

  Known bits (`DeviceManager.cpp`): `0` print with eMMC, `3` PA mode,
  **`5` remote dry supported** (see [`supports_remote_dry`](telemetry/index.md#telemetryreport)),
  `6` update-remain hide display, `7` print TPU from left extruder (model-gated),
  `8` active arc fitting, `17` model internal storage, `19` check track-switch matches
  sliced printer, `21`-`22` AMS preload version, `23` filament manual multi-color.

- <span id="telemetryreport-supports-remote-dry"></span>`fn supports_remote_dry(&self) -> Option<bool>`

  Whether the printer reports its own support for remote AMS drying — `fun2` bit 5.

  This is the printer-side half of the drying gate; the attached unit's heater is the other
  half (see [`AmsUnitModel::supports_drying`](telemetry/ams/index.md#amsunitmodel)). BambuStudio requires both
  (`Widgets/AMSControl.cpp`).

  `None` means the printer never reported `fun2`, which is not the same as reporting `0` —
  older firmware omits the field entirely, and treating that as "unsupported" would refuse
  drying on hardware that has always accepted it.

- <span id="telemetryreport-print-status"></span>`fn print_status(&self) -> Option<PrintStatus>` — [`PrintStatus`](control/index.md#printstatus)

  Returns the printer's activity classification from `print.gcode_state`.

#### Trait Implementations

##### `impl Clone for TelemetryReport`

- <span id="telemetryreport-clone"></span>`fn clone(&self) -> TelemetryReport` — [`TelemetryReport`](telemetry/index.md#telemetryreport)

##### `impl Debug for TelemetryReport`

- <span id="telemetryreport-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for TelemetryReport`

- <span id="telemetryreport-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for TelemetryReport`

##### `impl Serialize for TelemetryReport`

- <span id="telemetryreport-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `XcamDetector`

```rust
struct XcamDetector {
    pub enabled: bool,
    pub sensitivity: Option<XcamSensitivity>,
}
```

One AI failure detector's decoded state.

#### Fields

- **`enabled`**: `bool`

  Whether the firmware is running this detector.

- **`sensitivity`**: `Option<XcamSensitivity>`

  How eagerly it halts the print, or `None` if the field holds the unassigned value `3`.

#### Trait Implementations

##### `impl Clone for XcamDetector`

- <span id="xcamdetector-clone"></span>`fn clone(&self) -> XcamDetector` — [`XcamDetector`](telemetry/xcam/index.md#xcamdetector)

##### `impl Copy for XcamDetector`

##### `impl Debug for XcamDetector`

- <span id="xcamdetector-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for XcamDetector`

##### `impl PartialEq for XcamDetector`

- <span id="xcamdetector-partialeq-eq"></span>`fn eq(&self, other: &XcamDetector) -> bool` — [`XcamDetector`](telemetry/xcam/index.md#xcamdetector)

### `XcamTelemetry`

```rust
struct XcamTelemetry {
    pub cfg: Option<u32>,
    pub printing_monitor: Option<bool>,
    pub spaghetti_detector: Option<bool>,
    pub print_halt: Option<bool>,
    pub halt_print_sensitivity: Option<String>,
    pub first_layer_inspector: Option<bool>,
    pub buildplate_marker_detector: Option<bool>,
    pub allow_skip_parts: Option<bool>,
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}
```

AI detection and print-option settings, nested as `print.xcam` on the wire.

Every field is `Option` because which keys arrive depends on both firmware generation and
model, and because `xcam` appears to be pushall-only — an incremental `msg: 1` frame carries
none of it. Use `merge_from` rather than replacing a cached copy wholesale.

Unmodeled keys survive in [`extra`](telemetry/xcam/index.md#xcamtelemetry): this wire object is still largely uncharted
and model-dependent, so round-tripping a report must not silently drop what it carries.

#### Fields

- **`cfg`**: `Option<u32>`

  New-gen packed detector bitmask. Decode via the detector accessors, not by hand.
  
  Its presence is also what BambuStudio uses to decide the printer supports AI monitoring
  at all — see [`supports_ai_monitoring`](telemetry/xcam/index.md#xcamtelemetry).

- **`printing_monitor`**: `Option<bool>`

  Mid-generation AI-monitoring master switch.
  
  AI monitoring is its own switch, not `cfg`'s spaghetti detector, and newer firmware
  reports it in the top-level `print.cfg` (bit 15) instead. Read it through
  `Telemetry::xcam_detector_state`,
  which sees both containers.

- **`spaghetti_detector`**: `Option<bool>`

  Oldest-generation AI-monitoring master switch, superseded by `printing_monitor`.

- **`print_halt`**: `Option<bool>`

  Whether a detected failure halts the print rather than only warning.

- **`halt_print_sensitivity`**: `Option<String>`

  AI-monitoring sensitivity as a bare string (`"low"`/`"medium"`/`"high"`).
  
  bambuddy reports it as reliably stale (`bambu_mqtt.py`, "it's always stale"). No `cfg`
  detector stands in for it; the top-level `print.cfg` bits 13-14 do, and
  `Telemetry::xcam_detector_state`
  prefers them.

- **`first_layer_inspector`**: `Option<bool>`

  Whether first-layer inspection is enabled.

- **`buildplate_marker_detector`**: `Option<bool>`

  Whether buildplate-marker detection is enabled.

- **`allow_skip_parts`**: `Option<bool>`

  Per-job or runtime flag whose exact semantics are **not settled** — do not gate anything
  on it.
  
  It is not a model-capability flag (Bambu documents every current model as supporting
  skip-objects, yet this reads `false` in all twelve upstream fixtures carrying it) and not a
  user setting (no such setting exists in Bambu Studio or on the printer). Gating
  [`crate::client::PrinterClient::skip_objects`](../client/index.md#printerclient) on it would break skip-objects outright on
  hardware that supports the feature.

- **`extra`**: `std::collections::BTreeMap<String, serde_json::Value>`

  Every `xcam` key this struct does not model, preserved verbatim.
  
  `auto_recovery_step_loss` and `filament_tangle_detect` land here deliberately: bambuddy
  reads them out of `xcam` (`bambu_mqtt.py`, itself commented "tracked locally
  only"), but BambuStudio sources both from `home_flag` instead (bits 4 and 20), and no
  capture shows either inside `xcam`. Same for `ipcam_record`/`timelapse`, which bambino
  models under [`IpcamTelemetry`](telemetry/diagnostics/index.md#ipcamtelemetry) from `print.ipcam`.

#### Implementations

- <span id="xcamtelemetry-halt-print-sensitivity-level"></span>`fn halt_print_sensitivity_level(&self) -> Option<XcamSensitivity>` — [`XcamSensitivity`](telemetry/xcam/index.md#xcamsensitivity)

  The old-gen [`halt_print_sensitivity`](telemetry/xcam/index.md#xcamtelemetry) string as a typed
  level, comparable with the per-detector sensitivities. `None` if absent or unrecognized.

- <span id="xcamtelemetry-supports-ai-monitoring"></span>`fn supports_ai_monitoring(&self) -> bool`

  Returns whether this printer supports on-device AI failure monitoring.

  Presence of `cfg` is the signal, matching BambuStudio's `is_support_detect` assignment.

- <span id="xcamtelemetry-spaghetti-detection"></span>`fn spaghetti_detection(&self) -> Option<XcamDetector>` — [`XcamDetector`](telemetry/xcam/index.md#xcamdetector)

  Returns spaghetti-detection state decoded from `cfg`, or `None` when `cfg` is absent.

- <span id="xcamtelemetry-purge-chute-pileup-detection"></span>`fn purge_chute_pileup_detection(&self) -> Option<XcamDetector>` — [`XcamDetector`](telemetry/xcam/index.md#xcamdetector)

  Returns purge-chute-pileup detection state decoded from `cfg`, or `None` when `cfg` is absent.

- <span id="xcamtelemetry-nozzle-clumping-detection"></span>`fn nozzle_clumping_detection(&self) -> Option<XcamDetector>` — [`XcamDetector`](telemetry/xcam/index.md#xcamdetector)

  Returns nozzle-clumping detection state decoded from `cfg`, or `None` when `cfg` is absent.

- <span id="xcamtelemetry-air-printing-detection"></span>`fn air_printing_detection(&self) -> Option<XcamDetector>` — [`XcamDetector`](telemetry/xcam/index.md#xcamdetector)

  Returns air-printing detection state decoded from `cfg`, or `None` when `cfg` is absent.

- <span id="xcamtelemetry-buildplate-align-detection"></span>`fn buildplate_align_detection(&self) -> Option<bool>`

  Returns whether buildplate-alignment detection is enabled, or `None` when `cfg` is absent.

- <span id="xcamtelemetry-fod-check"></span>`fn fod_check(&self) -> Option<bool>`

  Returns whether the foreign-object-detection check is enabled, or `None` when `cfg` is absent.

- <span id="xcamtelemetry-displacement-detection"></span>`fn displacement_detection(&self) -> Option<bool>`

  Returns whether displacement detection is enabled, or `None` when `cfg` is absent.

#### Trait Implementations

##### `impl Clone for XcamTelemetry`

- <span id="xcamtelemetry-clone"></span>`fn clone(&self) -> XcamTelemetry` — [`XcamTelemetry`](telemetry/xcam/index.md#xcamtelemetry)

##### `impl Debug for XcamTelemetry`

- <span id="xcamtelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for XcamTelemetry`

- <span id="xcamtelemetry-default"></span>`fn default() -> XcamTelemetry` — [`XcamTelemetry`](telemetry/xcam/index.md#xcamtelemetry)

##### `impl Deserialize<'de> for XcamTelemetry`

- <span id="xcamtelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for XcamTelemetry`

##### `impl Serialize for XcamTelemetry`

- <span id="xcamtelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `HeaterTemps`

```rust
struct HeaterTemps {
    pub actual: u16,
    pub target: u16,
}
```

One heater's actual and target temperature, in °C.

#### Fields

- **`actual`**: `u16`

  Measured temperature.

- **`target`**: `u16`

  Target temperature; `0` when the heater is off or the wire carries no target.

#### Trait Implementations

##### `impl Clone for HeaterTemps`

- <span id="heatertemps-clone"></span>`fn clone(&self) -> HeaterTemps` — [`HeaterTemps`](../client/index.md#heatertemps)

##### `impl Copy for HeaterTemps`

##### `impl Debug for HeaterTemps`

- <span id="heatertemps-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for HeaterTemps`

- <span id="heatertemps-default"></span>`fn default() -> HeaterTemps` — [`HeaterTemps`](../client/index.md#heatertemps)

##### `impl Eq for HeaterTemps`

##### `impl Hash for HeaterTemps`

- <span id="heatertemps-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for HeaterTemps`

- <span id="heatertemps-partialeq-eq"></span>`fn eq(&self, other: &HeaterTemps) -> bool` — [`HeaterTemps`](../client/index.md#heatertemps)

### `NozzleTemps`

```rust
struct NozzleTemps {
    pub id: u8,
    pub actual: u16,
    pub target: u16,
}
```

One nozzle's temperatures, in °C.

#### Fields

- **`id`**: `u8`

  Nozzle id: `0` on single-nozzle models; `0` (right) and `1` (left) on IDEX.

- **`actual`**: `u16`

  Measured temperature.

- **`target`**: `u16`

  Target temperature.

#### Trait Implementations

##### `impl Clone for NozzleTemps`

- <span id="nozzletemps-clone"></span>`fn clone(&self) -> NozzleTemps` — [`NozzleTemps`](../client/index.md#nozzletemps)

##### `impl Copy for NozzleTemps`

##### `impl Debug for NozzleTemps`

- <span id="nozzletemps-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleTemps`

##### `impl Hash for NozzleTemps`

- <span id="nozzletemps-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for NozzleTemps`

- <span id="nozzletemps-partialeq-eq"></span>`fn eq(&self, other: &NozzleTemps) -> bool` — [`NozzleTemps`](../client/index.md#nozzletemps)

### `VersionInfo`

```rust
struct VersionInfo {
    pub command: String,
    pub sequence_id: String,
    pub module: Vec<VersionModule>,
}
```

Typed response from a `get_version` command containing all expansion bus modules.

#### Fields

- **`command`**: `String`

  Command name echoed back (always "get_version").

- **`sequence_id`**: `String`

  Sequence ID echoed back from the request.

- **`module`**: `Vec<VersionModule>`

  All hardware and firmware modules on the expansion bus.

#### Implementations

- <span id="versioninfo-from-reply"></span>`fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>>` — [`Error`](../error/index.md#error)

  Reads a `get_version` reply out of a report-topic payload.

  Reads the fields under `info`, falling back to the top level, which is where the reply
  sits on the wire. Works on the payload of a `TelemetryEvent::Command` message and of a
  `TelemetryEvent::Unknown` one (a reply to another client's request) alike.

  - `None`: the payload is not a `get_version` reply (another or no `command`, or not JSON).
  - `Some(Err(Error::Serialization(_)))`: it names `get_version` but doesn't parse.
  - `Some(Ok(_))`: parsed.

  The `sequence_id` is not checked; matching a reply to a request is the command handle's job.

- <span id="versioninfo-module"></span>`fn module(&self, name: &str) -> Option<&VersionModule>` — [`VersionModule`](version/index.md#versionmodule)

  The module named `name` (e.g. [`OTA_MODULE_NAME`](version/index.md#ota-module-name), `"esp32"`, `"mc"`), if reported.

- <span id="versioninfo-firmware-version"></span>`fn firmware_version(&self) -> Option<&str>`

  The printer's own firmware version — `module[name == "ota"].sw_ver`.

  The `ota` module is the main controller firmware, which is what version-gated
  capabilities are expressed against; the other modules report their own independent
  versions (`mc`, `esp32`, per-AMS entries) and are not interchangeable with it. bambuddy
  reads the same module for the same purpose (`bambu_mqtt.py`, "Firmware version info
  (from info.module[name=\"ota\"].sw_ver)").

  `None` when no `ota` module is present in the response, or its `sw_ver` is empty or
  whitespace-only.

  A printer that is still starting can answer `get_version` with an `ota` module whose
  `sw_ver` is empty (ha-bambulab, `pybambu/utils.py` `get_sw_version`). Reporting that as a
  version would read as `00.00.00.00` in `firmware_at_least` and stop the next prime from
  asking again; bambuddy likewise keeps the `ota` version only when it is non-empty
  (`bambu_mqtt.py` `_handle_version_info`).

#### Trait Implementations

##### `impl Clone for VersionInfo`

- <span id="versioninfo-clone"></span>`fn clone(&self) -> VersionInfo` — [`VersionInfo`](version/index.md#versioninfo)

##### `impl Debug for VersionInfo`

- <span id="versioninfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for VersionInfo`

- <span id="versioninfo-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for VersionInfo`

### `VersionModule`

```rust
struct VersionModule {
    pub product_name: String,
    pub name: String,
    pub hw_ver: String,
    pub sw_ver: String,
    pub sn: String,
    pub visible: bool,
    pub project_name: Option<String>,
    pub loader_ver: Option<String>,
    pub ota_ver: Option<String>,
    pub flag: Option<i32>,
}
```

Hardware or firmware module entry from the printer's expansion bus version database.

#### Fields

- **`product_name`**: `String`

  Marketing product name (e.g. "Bambu Lab X1 Carbon"). Empty if not reported.

- **`name`**: `String`

  Internal module name (e.g. "ota", "esp32", "mc", "ams").

- **`hw_ver`**: `String`

  Hardware revision string.

- **`sw_ver`**: `String`

  Firmware version string (e.g. "01.09.00.00").

- **`sn`**: `String`

  Module serial number.

- **`visible`**: `bool`

  Whether this module shows in user-facing version lists. Defaults to true.

- **`project_name`**: `Option<String>`

  Used by older firmware (P1P/P1S/A1) for printer type identification via esp32 module.

- **`loader_ver`**: `Option<String>`

  Bootloader version.

- **`ota_ver`**: `Option<String>`

  OTA update version.

- **`flag`**: `Option<i32>`

  Module flags.

#### Trait Implementations

##### `impl Clone for VersionModule`

- <span id="versionmodule-clone"></span>`fn clone(&self) -> VersionModule` — [`VersionModule`](version/index.md#versionmodule)

##### `impl Debug for VersionModule`

- <span id="versionmodule-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for VersionModule`

- <span id="versionmodule-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for VersionModule`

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
heat-distortion temperatures are one value per unit. Lookups take an [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel), plus a
`printing` flag where the value differs.

**A convenience layer, not a replacement for the `&str` parameter.** The wire `dry_filament`
field is free-form — BambuStudio sends the tray's own `filament_type` string — so
`DryingCycle::filament` keeps taking an arbitrary
`&str` and this enum stays open at the edges via
[`from_filament_type`](drying/index.md#dryingmaterial) returning `None`.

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

- <span id="dryingmaterial-all"></span>`fn all() -> &'static [DryingMaterial]` — [`DryingMaterial`](drying/index.md#dryingmaterial)

  Every material in this table.

- <span id="dryingmaterial-from-filament-type"></span>`fn from_filament_type(filament_type: &str) -> Option<Self>`

  Matches a wire `filament_type` string to a material, case-insensitively.

  The base material is the leading run of ASCII letters, so composite and variant
  spellings resolve to the profile they inherit from: `"PA-CF"`, `"PAHT-CF"` and `"PA6-GF"`
  to [`Pa`](drying/index.md#dryingmaterial) (BambuStudio's composite presets inherit the base
  `fdm_filament_pa.json`), `"PLA+"` and `"PLA Silk"` to [`Pla`](drying/index.md#dryingmaterial), `"PETG HF"` to
  [`Petg`](drying/index.md#dryingmaterial). `None` for anything unrecognized, which is the case the free-form
  `&str` parameter on `DryingCycle::filament` exists to serve.

- <span id="dryingmaterial-wire-name"></span>`fn wire_name(self) -> &'static str`

  The canonical material name, as it appears in a wire `filament_type` field.

- <span id="dryingmaterial-default-temp"></span>`fn default_temp(self, unit: AmsUnitModel, printing: bool) -> Option<u32>` — [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel)

  Vendor default drying temperature in °C for this material on this unit.

  `printing` selects the while-printing column, which exists because the AMS sits in the
  print's thermal envelope. `None` for a unit BambuStudio publishes no values for.
  [`Ams3H`](telemetry/ams/index.md#amsunitmodel) reads the AMS 3H columns, and
  [`Ams3P`](telemetry/ams/index.md#amsunitmodel) those of the optional `ht` module that dries an AMS 3P's
  spools. Values here don't mean a unit can dry: see
  [`AmsUnit::supports_drying`](telemetry/index.md).

  **This is a starting value, not a bound.** It falls inside
  [`AmsUnitModel::dry_temp_range`](telemetry/ams/index.md#amsunitmodel) wherever the unit has one, but the range is the hardware
  limit and this is the vendor's recommendation within it. The AMS 3P has no range of its
  own; its values fall inside the `ht` module's 45 to 75 °C.

  **Capped at [`heat_distortion_temp`](drying/index.md#dryingmaterial) in both columns.**
  BambuStudio disables Start whenever the temperature exceeds the heat-distortion
  temperature and a tray is loaded, idle or printing (`AMSDryControl.cpp`), yet some raw
  profile values break that rule (TPU idle on every unit, PVA idle on the AMS-HT and
  AMS 3H). The value returned is the one BambuStudio would let a loaded tray start with. It
  also caps the printing column at the softening temperature
  (`min(printing_temp, softening_temp, heat_distortion_temp)`, `AMSDryControl.cpp`);
  no published printing value exceeds [`softening_temp`](drying/index.md#dryingmaterial), so that
  cap changes nothing today. The idle column is not capped at softening: PETG's idle 65 °C
  on the AMS 2 Pro exceeds its 60 °C softening temperature.

- <span id="dryingmaterial-default-duration-hours"></span>`fn default_duration_hours(self, unit: AmsUnitModel, printing: bool) -> Option<u32>` — [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel)

  Vendor default drying duration in whole hours for this material on this unit.

  `None` for a unit BambuStudio publishes no values for, as
  [`default_temp`](drying/index.md#dryingmaterial) does.

- <span id="dryingmaterial-softening-temp"></span>`fn softening_temp(self, unit: AmsUnitModel) -> Option<u32>` — [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel)

  Temperature (°C) at which this material begins to soften, as published for this unit
  (`filament_dev_drying_softening_temperature`).

  Several materials publish a higher value for the AMS 3H and AMS 3P than for the AMS 2 Pro
  and AMS-HT. `None` for a unit BambuStudio publishes no values for.

  **Also what a drying cycle sends as its wire `cooling_temp`** — not the profile's
  similarly named `filament_dev_drying_cooling_temperature`. BambuStudio parses that second
  field (`DevUtilBackend.cpp`) but never sends it: the drying command is built from
  the softening temperature (`AMSDryControl.cpp`). See [`DEFAULT_COMMAND_COOLING_TEMP`](drying/index.md#default-command-cooling-temp)
  for what BambuStudio sends when a tray's filament resolves to no preset at all.

- <span id="dryingmaterial-heat-distortion-temp"></span>`fn heat_distortion_temp(self, unit: AmsUnitModel) -> Option<u32>` — [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel)

  Heat-distortion temperature (°C) as published for this unit
  (`filament_dev_ams_drying_heat_distortion_temperature`).

  `None` for a unit BambuStudio publishes no values for.
  [`Pe`](drying/index.md#dryingmaterial) and [`Pha`](drying/index.md#dryingmaterial) publish no value of their own and inherit 45 °C
  from `fdm_filament_common.json`; BambuStudio reads the merged parent+child config
  (`PresetBundle.cpp`). BambuStudio refuses to start a cycle above this on a
  loaded tray (`AMSDryControl.cpp`), and it is one of the three inputs to the
  cap [`default_temp`](drying/index.md#dryingmaterial) applies
  (`min(printing_temp, softening_temp, heat_distortion_temp)`, `AMSDryControl.cpp`).

- <span id="dryingmaterial-fully-dryable-by"></span>`fn fully_dryable_by(self, unit: AmsUnitModel) -> bool` — [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel)

  Returns true if this unit can dry this material *completely*.

  A `false` here does not mean "don't dry it" — BambuStudio still permits the cycle and
  shows "This filament may not be completely dried" (`AMSDryControl.cpp`). It means
  the cycle will not fully remove the moisture. `false` too for a unit BambuStudio
  publishes no values for.

  [`Ams3H`](telemetry/ams/index.md#amsunitmodel) answers for the unit's drying zones, and
  [`Ams3P`](telemetry/ams/index.md#amsunitmodel) for the optional `ht` module that dries an AMS 3P's
  spools; neither says a particular unit or zone can dry, which
  [`AmsUnit::supports_drying`](telemetry/index.md) does.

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

- <span id="dryingmaterial-generic-filament"></span>`const fn generic_filament(self) -> GenericFilament` — [`GenericFilament`](drying/index.md#genericfilament)

  The generic filament preset BambuStudio writes to a tray of this material.

  Use `generic_filament().spec()` as the [`FilamentSpec`](../mqtt/commands/ams/index.md#filamentspec) for `PrinterClient::set_tray_filament`
  instead of guessing a preset code. See [`GenericFilament`](drying/index.md#genericfilament) for why there is no `setting_id`.

  [`Ppa`](drying/index.md#dryingmaterial) resolves to "Generic PPA-CF" (`GFN97`, material `"PPA-CF"`), the only
  generic PPA profile BambuStudio ships.

#### Trait Implementations

##### `impl Clone for DryingMaterial`

- <span id="dryingmaterial-clone"></span>`fn clone(&self) -> DryingMaterial` — [`DryingMaterial`](drying/index.md#dryingmaterial)

##### `impl Copy for DryingMaterial`

##### `impl Debug for DryingMaterial`

- <span id="dryingmaterial-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for DryingMaterial`

- <span id="dryingmaterial-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for DryingMaterial`

##### `impl PartialEq for DryingMaterial`

- <span id="dryingmaterial-partialeq-eq"></span>`fn eq(&self, other: &DryingMaterial) -> bool` — [`DryingMaterial`](drying/index.md#dryingmaterial)

##### `impl ToString for DryingMaterial`

- <span id="dryingmaterial-tostring-to-string"></span>`fn to_string(&self) -> String`

### `BuzzerMode`

```rust
enum BuzzerMode {
    Silent,
    Alarm,
    Chirp,
}
```

Buzzer alarm/attention chime mode [REF-MQTT-LIFECYCLE]; supported on models with a physical fire alarm buzzer (H2 series).

#### Variants

- **`Silent`**

  Silent/disarmed.

- **`Alarm`**

  Alarm triggered.

- **`Chirp`**

  Beeping attention chime.

#### Implementations

- <span id="buzzermode-code"></span>`const fn code(self) -> i32`

  The `buzzer_ctrl` `mode` code: `0` silent, `1` alarm, `2` chirp.

#### Trait Implementations

##### `impl Clone for BuzzerMode`

- <span id="buzzermode-clone"></span>`fn clone(&self) -> BuzzerMode` — [`BuzzerMode`](control/index.md#buzzermode)

##### `impl Copy for BuzzerMode`

##### `impl Debug for BuzzerMode`

- <span id="buzzermode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for BuzzerMode`

##### `impl Hash for BuzzerMode`

- <span id="buzzermode-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for BuzzerMode`

- <span id="buzzermode-partialeq-eq"></span>`fn eq(&self, other: &BuzzerMode) -> bool` — [`BuzzerMode`](control/index.md#buzzermode)

### `FanTarget`

```rust
enum FanTarget {
    PartCooling,
    Auxiliary,
    ChamberExhaust,
    Auxiliary2,
}
```

Target onboard cooling fans [REF-CLIM-FANS].

#### Variants

- **`PartCooling`**

  Primary part cooling fan (Port 1).

- **`Auxiliary`**

  Primary auxiliary fan (Port 2).
  
  Which side of the printer it sits on depends on the model: left on the X2D, right on the
  P2S and H3C/N10 (BambuStudio `resources/printers/<model_id>.json`, `fan` block).

- **`ChamberExhaust`**

  Chamber exhaust/filtration fan (Port 3).

- **`Auxiliary2`**

  Secondary auxiliary fan (Port 10, supported on X2D and P2S) [REF-CLIM-FANS].
  
  BambuStudio's `DevFan.h` names decoded id 10 `FAN_REMOTE_COOLING_1_IDX`, distinct from
  [`Auxiliary`](control/index.md#fantarget)'s port-2 fan (`FAN_REMOTE_COOLING_0_IDX`, mirrored into
  `big_fan1_speed`). Reads at `device.airduct.parts[id=160].state`.
  
  The side is per model (BambuStudio `resources/printers/<model_id>.json`, `fan` block):
  right on the X2D, left on the P2S and H3C/N10. Port 2 is the opposite side on each.

#### Implementations

- <span id="fantarget-const-all"></span>`const ALL: &'static [FanTarget]`

- <span id="fantarget-write-port"></span>`const fn write_port(self) -> u16`

  The M106 `P` port that drives this fan.

- <span id="fantarget-airduct-part-id"></span>`const fn airduct_part_id(self) -> u32`

  The `device.airduct.parts[].id` this fan reports under: 16, 32, 48 or 160.

  The fan's [`write_port`](control/index.md#fantarget) shifted left 4, the shift BambuStudio's
  `DevFan::ParseV3_0` undoes. A printer that sends no airduct parts reports the first three
  fans only through the `print.*_fan_speed` strings.

- <span id="fantarget-is-supported-by"></span>`fn is_supported_by(self, quirks: &crate::quirks::ModelQuirks) -> bool` — [`ModelQuirks`](../quirks/index.md#modelquirks)

  Whether `quirks` says this model has the fan.

#### Trait Implementations

##### `impl Clone for FanTarget`

- <span id="fantarget-clone"></span>`fn clone(&self) -> FanTarget` — [`FanTarget`](control/index.md#fantarget)

##### `impl Copy for FanTarget`

##### `impl Debug for FanTarget`

- <span id="fantarget-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FanTarget`

##### `impl Hash for FanTarget`

- <span id="fantarget-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for FanTarget`

- <span id="fantarget-partialeq-eq"></span>`fn eq(&self, other: &FanTarget) -> bool` — [`FanTarget`](control/index.md#fantarget)

### `LedNode`

```rust
enum LedNode {
    Chamber,
    Chamber2,
    Work,
}
```

A printer LED fixture addressed by `ledctrl` and reported in `lights_report`.

#### Variants

- **`Chamber`**

  The chamber light (`chamber_light`).

- **`Chamber2`**

  The second chamber light on models with two (`chamber_light2`).

- **`Work`**

  The work light (`work_light`).

#### Implementations

- <span id="lednode-const-all"></span>`const ALL: &'static [LedNode]`

- <span id="lednode-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The value's wire spelling.

#### Trait Implementations

##### `impl Clone for LedNode`

- <span id="lednode-clone"></span>`fn clone(&self) -> LedNode` — [`LedNode`](control/index.md#lednode)

##### `impl Copy for LedNode`

##### `impl Debug for LedNode`

- <span id="lednode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for LedNode`

- <span id="lednode-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for LedNode`

##### `impl FromStr for LedNode`

- <span id="lednode-fromstr-type-err"></span>`type Err = Error`

- <span id="lednode-fromstr-from-str"></span>`fn from_str(s: &str) -> Result<Self, Error>` — [`Error`](../error/index.md#error)

##### `impl Hash for LedNode`

- <span id="lednode-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for LedNode`

- <span id="lednode-partialeq-eq"></span>`fn eq(&self, other: &LedNode) -> bool` — [`LedNode`](control/index.md#lednode)

##### `impl ToString for LedNode`

- <span id="lednode-tostring-to-string"></span>`fn to_string(&self) -> String`

### `LightMode`

```rust
enum LightMode {
    On,
    Off,
    Flashing,
}
```

An LED fixture's mode, as sent in `ledctrl` and reported in `lights_report`.

#### Variants

- **`On`**

  Lit.

- **`Off`**

  Dark.

- **`Flashing`**

  Cycling on a flash timing.

#### Implementations

- <span id="lightmode-const-all"></span>`const ALL: &'static [LightMode]`

- <span id="lightmode-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The value's wire spelling.

#### Trait Implementations

##### `impl Clone for LightMode`

- <span id="lightmode-clone"></span>`fn clone(&self) -> LightMode` — [`LightMode`](control/index.md#lightmode)

##### `impl Copy for LightMode`

##### `impl Debug for LightMode`

- <span id="lightmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for LightMode`

- <span id="lightmode-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for LightMode`

##### `impl FromStr for LightMode`

- <span id="lightmode-fromstr-type-err"></span>`type Err = Error`

- <span id="lightmode-fromstr-from-str"></span>`fn from_str(s: &str) -> Result<Self, Error>` — [`Error`](../error/index.md#error)

##### `impl Hash for LightMode`

- <span id="lightmode-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for LightMode`

- <span id="lightmode-partialeq-eq"></span>`fn eq(&self, other: &LightMode) -> bool` — [`LightMode`](control/index.md#lightmode)

##### `impl ToString for LightMode`

- <span id="lightmode-tostring-to-string"></span>`fn to_string(&self) -> String`

### `PrintSpeed`

```rust
enum PrintSpeed {
    Silent,
    Standard,
    Sport,
    Ludicrous,
}
```

Velocity and acceleration scaling presets for active print jobs [REF-MQTT-LIFECYCLE].

#### Variants

- **`Silent`**

  50% max acceleration and feedrate limits.

- **`Standard`**

  100% nominal feedrate limit.

- **`Sport`**

  124% nominal feedrate limit.

- **`Ludicrous`**

  166% nominal feedrate limit.

#### Implementations

- <span id="printspeed-const-all"></span>`const ALL: &'static [PrintSpeed]`

- <span id="printspeed-from-level"></span>`fn from_level(level: u8) -> Option<Self>`

  Classifies a raw `spd_lvl` telemetry value (`1`-`4`, the same values `print_speed` sends); `None` for an out-of-range level.

- <span id="printspeed-level"></span>`const fn level(self) -> u8`

  The wire level, `1`-`4` — the inverse of [`from_level`](control/index.md#printspeed).

#### Trait Implementations

##### `impl Clone for PrintSpeed`

- <span id="printspeed-clone"></span>`fn clone(&self) -> PrintSpeed` — [`PrintSpeed`](control/index.md#printspeed)

##### `impl Copy for PrintSpeed`

##### `impl Debug for PrintSpeed`

- <span id="printspeed-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PrintSpeed`

##### `impl Hash for PrintSpeed`

- <span id="printspeed-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for PrintSpeed`

- <span id="printspeed-partialeq-eq"></span>`fn eq(&self, other: &PrintSpeed) -> bool` — [`PrintSpeed`](control/index.md#printspeed)

### `PrintStatus`

```rust
enum PrintStatus {
    Idle,
    Preparing,
    Slicing,
    Running,
    Paused,
    Finished,
    Failed,
    Unknown,
}
```

Decoded classification of the printer's high-level `gcode_state` telemetry field.

`Unknown` covers an unrecognized wire value; callers needing to tell that apart from a known
state should inspect the raw `gcode_state` string directly.

#### Variants

- **`Idle`**

  No print job active or loaded (wire: `"IDLE"`).

- **`Preparing`**

  Print preparing to start — homing, bed leveling, or priming, physical
  motion in progress (wire: `"PREPARE"`).

- **`Slicing`**

  A job is in flight and the printer is processing its G-code (wire: `"SLICING"`).
  
  Some firmware reports it briefly between `PREPARE` and `RUNNING` while parsing the
  G-code (bambuddy, `print_scheduler.py` `_ACTIVE_PRINT_STATES`), so motion may already
  have started. It is a busy state: treat it like the other active states when
  deciding whether the printer can accept new work.

- **`Running`**

  Print job actively executing (wire: `"RUNNING"`).

- **`Paused`**

  Print job paused, resumable (wire: `"PAUSE"`).

- **`Finished`**

  Print job completed successfully (wire: `"FINISH"`).

- **`Failed`**

  Print job aborted by an error condition (wire: `"FAILED"`).

- **`Unknown`**

  Unrecognized wire value — see the enum's doc comment.

#### Implementations

- <span id="printstatus-from-gcode-state"></span>`fn from_gcode_state(state: &str) -> Self`

  Classifies a raw `gcode_state` wire value (firmware casing: `"IDLE"`, `"PREPARE"`, `"SLICING"`, `"RUNNING"`, `"PAUSE"`, `"FINISH"`, `"FAILED"` [REF-MQTT-IDLEBUG]).

- <span id="printstatus-as-str"></span>`const fn as_str(self) -> Option<&'static str>`

  The `gcode_state` wire value for this status; `None` for [`Unknown`](control/index.md#printstatus).

- <span id="printstatus-is-busy"></span>`fn is_busy(self) -> bool`

  True while a job is in flight — preparing, slicing, running or paused — so the printer
  shouldn't be given new work or motion that could collide with a part.

  `Unknown` is not busy, so a caller gating on safety must treat a missing status
  (`PrinterClient::print_status() == None`) or `Unknown` as "can't confirm idle" itself.

#### Trait Implementations

##### `impl Clone for PrintStatus`

- <span id="printstatus-clone"></span>`fn clone(&self) -> PrintStatus` — [`PrintStatus`](control/index.md#printstatus)

##### `impl Copy for PrintStatus`

##### `impl Debug for PrintStatus`

- <span id="printstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PrintStatus`

##### `impl Hash for PrintStatus`

- <span id="printstatus-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for PrintStatus`

- <span id="printstatus-partialeq-eq"></span>`fn eq(&self, other: &PrintStatus) -> bool` — [`PrintStatus`](control/index.md#printstatus)

### `AirductFanControl`

```rust
enum AirductFanControl {
    Off,
    Auto,
    Controllable,
}
```

Who controls an airduct fan in the current mode, from [`AirductCollection::fan_control`](telemetry/device/index.md#airductcollection).

#### Variants

- **`Off`**

  The mode holds the fan off; an `M106` to it is ignored.

- **`Auto`**

  The firmware drives the fan in this mode; an `M106` to it is ignored.

- **`Controllable`**

  The user sets the fan's speed.

#### Trait Implementations

##### `impl Clone for AirductFanControl`

- <span id="airductfancontrol-clone"></span>`fn clone(&self) -> AirductFanControl` — [`AirductFanControl`](telemetry/device/index.md#airductfancontrol)

##### `impl Copy for AirductFanControl`

##### `impl Debug for AirductFanControl`

- <span id="airductfancontrol-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AirductFanControl`

##### `impl Hash for AirductFanControl`

- <span id="airductfancontrol-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AirductFanControl`

- <span id="airductfancontrol-partialeq-eq"></span>`fn eq(&self, other: &AirductFanControl) -> bool` — [`AirductFanControl`](telemetry/device/index.md#airductfancontrol)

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

- <span id="amsdryfanstatus-clone"></span>`fn clone(&self) -> AmsDryFanStatus` — [`AmsDryFanStatus`](telemetry/ams/index.md#amsdryfanstatus)

##### `impl Copy for AmsDryFanStatus`

##### `impl Debug for AmsDryFanStatus`

- <span id="amsdryfanstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsDryFanStatus`

##### `impl PartialEq for AmsDryFanStatus`

- <span id="amsdryfanstatus-partialeq-eq"></span>`fn eq(&self, other: &AmsDryFanStatus) -> bool` — [`AmsDryFanStatus`](telemetry/ams/index.md#amsdryfanstatus)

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

- <span id="amsdrystatus-clone"></span>`fn clone(&self) -> AmsDryStatus` — [`AmsDryStatus`](telemetry/ams/index.md#amsdrystatus)

##### `impl Copy for AmsDryStatus`

##### `impl Debug for AmsDryStatus`

- <span id="amsdrystatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsDryStatus`

##### `impl PartialEq for AmsDryStatus`

- <span id="amsdrystatus-partialeq-eq"></span>`fn eq(&self, other: &AmsDryStatus) -> bool` — [`AmsDryStatus`](telemetry/ams/index.md#amsdrystatus)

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

- <span id="amsdrysubstatus-clone"></span>`fn clone(&self) -> AmsDrySubStatus` — [`AmsDrySubStatus`](telemetry/ams/index.md#amsdrysubstatus)

##### `impl Copy for AmsDrySubStatus`

##### `impl Debug for AmsDrySubStatus`

- <span id="amsdrysubstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsDrySubStatus`

##### `impl PartialEq for AmsDrySubStatus`

- <span id="amsdrysubstatus-partialeq-eq"></span>`fn eq(&self, other: &AmsDrySubStatus) -> bool` — [`AmsDrySubStatus`](telemetry/ams/index.md#amsdrysubstatus)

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

- <span id="amsfilamentstep-clone"></span>`fn clone(&self) -> AmsFilamentStep` — [`AmsFilamentStep`](telemetry/ams/index.md#amsfilamentstep)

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

- <span id="amsfilamentstep-partialeq-eq"></span>`fn eq(&self, other: &AmsFilamentStep) -> bool` — [`AmsFilamentStep`](telemetry/ams/index.md#amsfilamentstep)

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

- <span id="amstaskrunstatus-clone"></span>`fn clone(&self) -> AmsTaskRunStatus` — [`AmsTaskRunStatus`](telemetry/ams/index.md#amstaskrunstatus)

##### `impl Copy for AmsTaskRunStatus`

##### `impl Debug for AmsTaskRunStatus`

- <span id="amstaskrunstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsTaskRunStatus`

##### `impl Hash for AmsTaskRunStatus`

- <span id="amstaskrunstatus-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AmsTaskRunStatus`

- <span id="amstaskrunstatus-partialeq-eq"></span>`fn eq(&self, other: &AmsTaskRunStatus) -> bool` — [`AmsTaskRunStatus`](telemetry/ams/index.md#amstaskrunstatus)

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
not known, not as `Idle`; that is `None` on [`AmsTray::print_status`](telemetry/ams/index.md#amstray). BambuStudio's dryer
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

- <span id="amstrayprintstatus-clone"></span>`fn clone(&self) -> AmsTrayPrintStatus` — [`AmsTrayPrintStatus`](telemetry/ams/index.md#amstrayprintstatus)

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

- <span id="amstrayprintstatus-partialeq-eq"></span>`fn eq(&self, other: &AmsTrayPrintStatus) -> bool` — [`AmsTrayPrintStatus`](telemetry/ams/index.md#amstrayprintstatus)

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
  [`AmsUnit::zone_info`](telemetry/ams/index.md#amsunit) and [`AmsUnit::supports_drying`](telemetry/ams/index.md#amsunit).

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
  added unit types before ([`AmsLiteMixed`](telemetry/ams/index.md#amsunitmodel) being the most recent), and
  guessing a capability for one is how a drying command reaches a unit that can't dry. Read
  [`AmsUnit::ams_type`](telemetry/ams/index.md#amsunit) for the raw value when this returns `None`.

- <span id="amsunitmodel-supports-drying"></span>`fn supports_drying(self) -> bool`

  Returns true if this unit has a drying chamber at all.

  True for [`Ams2Pro`](telemetry/ams/index.md#amsunitmodel) and [`AmsHt`](telemetry/ams/index.md#amsunitmodel) only. The original AMS and
  both AMS Lite variants have no heater, so a drying command addressed to one cannot do
  anything. **False for [`Ams3H`](telemetry/ams/index.md#amsunitmodel) and [`Ams3P`](telemetry/ams/index.md#amsunitmodel) because the type
  alone doesn't settle it**: they dry only in a zone with exactly two slots, which
  [`AmsUnit::supports_drying`](telemetry/ams/index.md#amsunit) reads from the reported zones. Confirmed by BambuStudio (`Widgets/AMSItem.hpp`,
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
  [`Ams3H`](telemetry/ams/index.md#amsunitmodel) (nine trays in the H3C capture; bambuddy's `tray_ids.py` agrees),
  `7` for the [`Ams3P`](telemetry/ams/index.md#amsunitmodel) (seven trays in bambuddy's P3C capture, firmware
  01.01.00.00; BambuStudio's `DevDryer.cpp` `s_module_profiles` also gives 7 host slots).
  `None` for [`ExternalSpool`](telemetry/ams/index.md#amsunitmodel) and
  [`AmsLiteMixed`](telemetry/ams/index.md#amsunitmodel): upstream has no static answer for those and falls
  back to the observed tray count (BambuStudio `DevAms::GetSlotCount`), so count
  [`AmsUnit::tray`](telemetry/ams/index.md#amsunit) rather than trusting a number invented here. BambuStudio has no static
  answer for the AMS 3H or AMS 3P either; the 9 and 7 are this crate's, from the captures.

#### Trait Implementations

##### `impl Clone for AmsUnitModel`

- <span id="amsunitmodel-clone"></span>`fn clone(&self) -> AmsUnitModel` — [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel)

##### `impl Copy for AmsUnitModel`

##### `impl Debug for AmsUnitModel`

- <span id="amsunitmodel-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsUnitModel`

##### `impl PartialEq for AmsUnitModel`

- <span id="amsunitmodel-partialeq-eq"></span>`fn eq(&self, other: &AmsUnitModel) -> bool` — [`AmsUnitModel`](telemetry/ams/index.md#amsunitmodel)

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
[`needs_user_action`](telemetry/ams/index.md#dryblockreason).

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
  surface a message. True for [`InsufficientPower`](telemetry/ams/index.md#dryblockreason) and
  [`ExternalPowerRequired`](telemetry/ams/index.md#dryblockreason) (bambuddy's
  `POWER_REASON_CODES = {1, 8}`), for [`FilamentAtOutlet`](telemetry/ams/index.md#dryblockreason)
  (`RETRACT_REASON_CODE = 3`), and for
  [`FilamentAtOutletManualUnload`](telemetry/ams/index.md#dryblockreason), which bambuddy doesn't
  know; every other known reason clears on its own.

  [`Other`](telemetry/ams/index.md#dryblockreason) returns `false` — an unknown reason is reported as transient
  because that is the reading that keeps a caller retrying rather than permanently refusing
  on a code that may be benign.

#### Trait Implementations

##### `impl Clone for DryBlockReason`

- <span id="dryblockreason-clone"></span>`fn clone(&self) -> DryBlockReason` — [`DryBlockReason`](telemetry/ams/index.md#dryblockreason)

##### `impl Copy for DryBlockReason`

##### `impl Debug for DryBlockReason`

- <span id="dryblockreason-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for DryBlockReason`

- <span id="dryblockreason-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for DryBlockReason`

##### `impl PartialEq for DryBlockReason`

- <span id="dryblockreason-partialeq-eq"></span>`fn eq(&self, other: &DryBlockReason) -> bool` — [`DryBlockReason`](telemetry/ams/index.md#dryblockreason)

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

What a unit or zone did with a drying start, from [`AmsUnit::drying_start_result`](telemetry/ams/index.md#amsunit).

#### Variants

- **`Started`**

  The start took effect: the status is [`Checking`](telemetry/ams/index.md#amsdrystatus) or
  [`Drying`](telemetry/ams/index.md#amsdrystatus).

- **`Refused`**

  The unit reports a reason it won't dry, the one most worth showing if there are several.
  
  Never [`AlreadyStarting`](telemetry/ams/index.md#dryblockreason) or
  [`AlreadyDrying`](telemetry/ams/index.md#dryblockreason): after a start those mean that it worked,
  and that the unit can't take another one. That reading is inferred from the names, not from
  a capture.

- **`Pending`**

  Nothing reported yet shows either.
  
  [`Cooling`](telemetry/ams/index.md#amsdrystatus) and [`Stopping`](telemetry/ams/index.md#amsdrystatus) are here
  because they belong to an earlier cycle that is ending. So is every status that isn't a
  start, [`Error`](telemetry/ams/index.md#amsdrystatus) and
  [`HeaterOutOfControl`](telemetry/ams/index.md#amsdrystatus) included: read
  [`AmsUnit::dry_status`](telemetry/ams/index.md#amsunit) for those. P1 firmware reports no reasons at all, so a refused start
  stays here.

#### Trait Implementations

##### `impl Clone for DryingStartResult`

- <span id="dryingstartresult-clone"></span>`fn clone(&self) -> DryingStartResult` — [`DryingStartResult`](telemetry/ams/index.md#dryingstartresult)

##### `impl Copy for DryingStartResult`

##### `impl Debug for DryingStartResult`

- <span id="dryingstartresult-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DryingStartResult`

##### `impl PartialEq for DryingStartResult`

- <span id="dryingstartresult-partialeq-eq"></span>`fn eq(&self, other: &DryingStartResult) -> bool` — [`DryingStartResult`](telemetry/ams/index.md#dryingstartresult)

### `ExtrusionDirection`

```rust
enum ExtrusionDirection {
    Idle,
    Extruding,
    Retracting,
    Unknown,
}
```

An extruder's feed direction, from `device.extruder.info[].info` bits 11-12.

#### Variants

- **`Idle`**

  Not feeding (`0`).

- **`Extruding`**

  Feeding forward (`1`).

- **`Retracting`**

  Feeding backward (`2`).

- **`Unknown`**

  Any other value (`3`).

#### Trait Implementations

##### `impl Clone for ExtrusionDirection`

- <span id="extrusiondirection-clone"></span>`fn clone(&self) -> ExtrusionDirection` — [`ExtrusionDirection`](telemetry/device/index.md#extrusiondirection)

##### `impl Copy for ExtrusionDirection`

##### `impl Debug for ExtrusionDirection`

- <span id="extrusiondirection-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for ExtrusionDirection`

##### `impl PartialEq for ExtrusionDirection`

- <span id="extrusiondirection-partialeq-eq"></span>`fn eq(&self, other: &ExtrusionDirection) -> bool` — [`ExtrusionDirection`](telemetry/device/index.md#extrusiondirection)

### `FilamentEngagement`

```rust
enum FilamentEngagement {
    None,
    Suspect,
    Engaged,
}
```

Whether filament is engaged at a hotend's inlet, from `device.nozzle.info[].stat` bits 6-8.

#### Variants

- **`None`**

  No filament, or a value BambuStudio does not name.

- **`Suspect`**

  Filament may be engaged (`1`).

- **`Engaged`**

  Filament is engaged (`2`).

#### Trait Implementations

##### `impl Clone for FilamentEngagement`

- <span id="filamentengagement-clone"></span>`fn clone(&self) -> FilamentEngagement` — [`FilamentEngagement`](telemetry/device/index.md#filamentengagement)

##### `impl Copy for FilamentEngagement`

##### `impl Debug for FilamentEngagement`

- <span id="filamentengagement-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FilamentEngagement`

##### `impl PartialEq for FilamentEngagement`

- <span id="filamentengagement-partialeq-eq"></span>`fn eq(&self, other: &FilamentEngagement) -> bool` — [`FilamentEngagement`](telemetry/device/index.md#filamentengagement)

### `NozzleFlow`

```rust
enum NozzleFlow {
    Standard,
    HighFlow,
    TpuHighFlow,
    Tpu285,
    E3dHighFlow,
}
```

A hotend's flow type, as BambuStudio's `NozzleFlowType` names it.

#### Variants

- **`Standard`**

  Standard flow (`S_FLOW`).

- **`HighFlow`**

  High flow (`H_FLOW`).

- **`TpuHighFlow`**

  TPU high flow (`U_FLOW`).

- **`Tpu285`**

  TPU285 (`T_FLOW`).

- **`E3dHighFlow`**

  E3D high flow (`E_FLOW`).

#### Implementations

- <span id="nozzleflow-const-hybrid-volume-type"></span>`const HYBRID_VOLUME_TYPE: &'static str`

- <span id="nozzleflow-volume-type"></span>`const fn volume_type(self) -> &'static str`

  The `volume_type` string a slice file writes for this flow.

- <span id="nozzleflow-from-volume-type"></span>`fn from_volume_type(volume_type: &str) -> Option<Self>`

  Decodes a slice file's `volume_type` string, or `None` for one it doesn't know.

  BambuStudio's `DevNozzle::ToNozzleFlowType(const std::string&)`: `Standard`, `High Flow`,
  `TPU High Flow`, `TPU285` and `E3D High Flow`. `Hybrid` and anything else are `None`.

#### Trait Implementations

##### `impl Clone for NozzleFlow`

- <span id="nozzleflow-clone"></span>`fn clone(&self) -> NozzleFlow` — [`NozzleFlow`](telemetry/device/index.md#nozzleflow)

##### `impl Copy for NozzleFlow`

##### `impl Debug for NozzleFlow`

- <span id="nozzleflow-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleFlow`

##### `impl PartialEq for NozzleFlow`

- <span id="nozzleflow-partialeq-eq"></span>`fn eq(&self, other: &NozzleFlow) -> bool` — [`NozzleFlow`](telemetry/device/index.md#nozzleflow)

### `NozzleTool`

```rust
enum NozzleTool {
    Hotend,
    Cutter,
    Laser,
    Fan,
}
```

What a `device.nozzle.info[]` entry is, from its `type`.

#### Variants

- **`Hotend`**

  A hotend.

- **`Cutter`**

  A cutter.

- **`Laser`**

  A laser.

- **`Fan`**

  A fan.

#### Trait Implementations

##### `impl Clone for NozzleTool`

- <span id="nozzletool-clone"></span>`fn clone(&self) -> NozzleTool` — [`NozzleTool`](telemetry/device/index.md#nozzletool)

##### `impl Copy for NozzleTool`

##### `impl Debug for NozzleTool`

- <span id="nozzletool-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleTool`

##### `impl PartialEq for NozzleTool`

- <span id="nozzletool-partialeq-eq"></span>`fn eq(&self, other: &NozzleTool) -> bool` — [`NozzleTool`](telemetry/device/index.md#nozzletool)

### `RackHotendTempState`

```rust
enum RackHotendTempState {
    Idle,
    Heating,
    Keeping,
    Cooling,
}
```

A rack hotend's temperature state, from `device.nozzle.info[].stat` bits 3-4.

#### Variants

- **`Idle`**

  Not heating (`0`).

- **`Heating`**

  Heating up (`1`).

- **`Keeping`**

  Holding its target (`2`).

- **`Cooling`**

  Cooling down (`3`).

#### Trait Implementations

##### `impl Clone for RackHotendTempState`

- <span id="rackhotendtempstate-clone"></span>`fn clone(&self) -> RackHotendTempState` — [`RackHotendTempState`](telemetry/device/index.md#rackhotendtempstate)

##### `impl Copy for RackHotendTempState`

##### `impl Debug for RackHotendTempState`

- <span id="rackhotendtempstate-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackHotendTempState`

##### `impl PartialEq for RackHotendTempState`

- <span id="rackhotendtempstate-partialeq-eq"></span>`fn eq(&self, other: &RackHotendTempState) -> bool` — [`RackHotendTempState`](telemetry/device/index.md#rackhotendtempstate)

### `RackStatus`

```rust
enum RackStatus {
    Unknown,
    Idle,
    HotendCentre,
    ToolheadCentre,
    CalibrateHotendRack,
    WaitHotendHeating,
    CutMaterial,
    UnlockHotend,
    LiftHotendRack,
    PlaceHotend,
    PickHotend,
    LockHotend,
    Move,
    HotendInfoRefresh,
}
```

A hotend rack's operation, from `device.holder.stat`.

BambuStudio's `DevNozzleRack::RackStatus` (`RACK_STATUS_*`, `DevNozzleRack.h`).

#### Variants

- **`Unknown`**

  Absent, `-1`, or out of range.

- **`Idle`**

  Idle (`0`).

- **`HotendCentre`**

  Hotend rack moving to centre (`1`).

- **`ToolheadCentre`**

  Toolhead moving to centre (`2`).

- **`CalibrateHotendRack`**

  Calibrating the hotend rack (`3`).

- **`WaitHotendHeating`**

  Waiting for a hotend to heat (`4`).

- **`CutMaterial`**

  Cutting material (`5`).

- **`UnlockHotend`**

  Unlocking a hotend (`6`).

- **`LiftHotendRack`**

  Lifting the hotend rack (`7`).

- **`PlaceHotend`**

  Placing a hotend (`8`).

- **`PickHotend`**

  Picking a hotend (`9`).

- **`LockHotend`**

  Locking a hotend (`10`).

- **`Move`**

  Moving (`11`).

- **`HotendInfoRefresh`**

  Refreshing hotend information (`12`).

#### Implementations

- <span id="rackstatus-from-wire"></span>`const fn from_wire(code: i32) -> Self`

  Decodes `holder.stat`; `-1` and every value outside `0..=12` are [`RackStatus::Unknown`](telemetry/device/index.md#rackstatus).

#### Trait Implementations

##### `impl Clone for RackStatus`

- <span id="rackstatus-clone"></span>`fn clone(&self) -> RackStatus` — [`RackStatus`](telemetry/device/index.md#rackstatus)

##### `impl Copy for RackStatus`

##### `impl Debug for RackStatus`

- <span id="rackstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackStatus`

##### `impl PartialEq for RackStatus`

- <span id="rackstatus-partialeq-eq"></span>`fn eq(&self, other: &RackStatus) -> bool` — [`RackStatus`](telemetry/device/index.md#rackstatus)

### `RackType`

```rust
enum RackType {
    Ab,
    A,
    B,
    C,
}
```

A hotend rack's type, from `device.holder`.

BambuStudio's `DevNozzleRack::RackType`. `A` and `B` are the racks that are directly
connected, paired with the `ZMULTI_A` (AMS 3H) and `ZMULTI_B` AMS types.

#### Variants

- **`Ab`**

  The AB rack (`0`), which also reads as this when only `info` is present.

- **`A`**

  Rack type A (`1`).

- **`B`**

  Rack type B (`2`).

- **`C`**

  Rack type C (`3`).

#### Trait Implementations

##### `impl Clone for RackType`

- <span id="racktype-clone"></span>`fn clone(&self) -> RackType` — [`RackType`](telemetry/device/index.md#racktype)

##### `impl Copy for RackType`

##### `impl Debug for RackType`

- <span id="racktype-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackType`

##### `impl PartialEq for RackType`

- <span id="racktype-partialeq-eq"></span>`fn eq(&self, other: &RackType) -> bool` — [`RackType`](telemetry/device/index.md#racktype)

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

- <span id="refillorigin-clone"></span>`fn clone(&self) -> RefillOrigin` — [`RefillOrigin`](telemetry/refill/index.md#refillorigin)

##### `impl Copy for RefillOrigin`

##### `impl Debug for RefillOrigin`

- <span id="refillorigin-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillOrigin`

##### `impl PartialEq for RefillOrigin`

- <span id="refillorigin-partialeq-eq"></span>`fn eq(&self, other: &RefillOrigin) -> bool` — [`RefillOrigin`](telemetry/refill/index.md#refillorigin)

### `SdcardState`

```rust
enum SdcardState {
    NoSdcard,
    Normal,
    Abnormal,
    ReadOnly,
}
```

SD-card presence/health state, decoded from a two-bit field (`aux` bits 12–13 or `home_flag` bits 8–9).

Confirmed against BambuStudio's `MachineObject::parse_home_flag`
(`DeviceManager.cpp`: `m_storage->set_sdcard_state(get_flag_bits(flag, 8, 2))`) and
corroborated by pybambu's `const.py`/`models.py` (same bits). The `sdcard`
boolean field can never report a degraded state — only the bit fields distinguish "no card,"
"normal," "abnormal," and "read-only."

#### Variants

- **`NoSdcard`**

  No SD card physically present.

- **`Normal`**

  SD card present and functioning normally.

- **`Abnormal`**

  SD card present but reporting an abnormal/error condition.

- **`ReadOnly`**

  SD card present but mounted read-only.

#### Trait Implementations

##### `impl Clone for SdcardState`

- <span id="sdcardstate-clone"></span>`fn clone(&self) -> SdcardState` — [`SdcardState`](telemetry/report/index.md#sdcardstate)

##### `impl Copy for SdcardState`

##### `impl Debug for SdcardState`

- <span id="sdcardstate-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for SdcardState`

##### `impl Hash for SdcardState`

- <span id="sdcardstate-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for SdcardState`

- <span id="sdcardstate-partialeq-eq"></span>`fn eq(&self, other: &SdcardState) -> bool` — [`SdcardState`](telemetry/report/index.md#sdcardstate)

### `WireTemp`

```rust
enum WireTemp {
    Read(f64),
    Unreadable,
}
```

A temperature that a safety check reads: an unreadable value is kept apart from a missing one.

The float counterpart of [`WireWord`](telemetry/index.md#wireword). An absent key or `null` is `None` on the field. Any other
value that isn't a finite number, as a number or a decimal string, is
[`Unreadable`](telemetry/loose/index.md#wiretemp).

#### Variants

- **`Read`**

  The reported value, in °C.

- **`Unreadable`**

  The key was sent with a value this crate can't read.

#### Implementations

- <span id="wiretemp-value"></span>`const fn value(self) -> Option<f64>`

  The value, or `None` when it was unreadable.

#### Trait Implementations

##### `impl Clone for WireTemp`

- <span id="wiretemp-clone"></span>`fn clone(&self) -> WireTemp` — [`WireTemp`](telemetry/index.md#wiretemp)

##### `impl Copy for WireTemp`

##### `impl Debug for WireTemp`

- <span id="wiretemp-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for WireTemp`

- <span id="wiretemp-partialeq-eq"></span>`fn eq(&self, other: &WireTemp) -> bool` — [`WireTemp`](telemetry/index.md#wiretemp)

##### `impl Serialize for WireTemp`

- <span id="wiretemp-serialize"></span>`fn serialize<S: Serializer>(&self, serializer: S) -> Result<<S as >::Ok, <S as >::Error>`

### `WireWord`

```rust
enum WireWord {
    Read(u32),
    Unreadable,
}
```

A status word or bitmask that a safety check reads: an unreadable value is kept apart from a missing one.

An absent key or `null` is `None` on the field. Any other value that isn't a `u32`, as a number
or a decimal string, is [`Unreadable`](telemetry/loose/index.md#wireword), which the client's guards refuse on
until a readable value replaces it.

#### Variants

- **`Read`**

  The reported value.

- **`Unreadable`**

  The key was sent with a value this crate can't read.

#### Implementations

- <span id="wireword-value"></span>`const fn value(self) -> Option<u32>`

  The value, or `None` when it was unreadable.

#### Trait Implementations

##### `impl Clone for WireWord`

- <span id="wireword-clone"></span>`fn clone(&self) -> WireWord` — [`WireWord`](telemetry/index.md#wireword)

##### `impl Copy for WireWord`

##### `impl Debug for WireWord`

- <span id="wireword-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for WireWord`

##### `impl Hash for WireWord`

- <span id="wireword-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for WireWord`

- <span id="wireword-partialeq-eq"></span>`fn eq(&self, other: &WireWord) -> bool` — [`WireWord`](telemetry/index.md#wireword)

##### `impl Serialize for WireWord`

- <span id="wireword-serialize"></span>`fn serialize<S: Serializer>(&self, serializer: S) -> Result<<S as >::Ok, <S as >::Error>`

### `XcamSensitivity`

```rust
enum XcamSensitivity {
    Low,
    Medium,
    High,
}
```

Sensitivity level attached to an AI failure detector.

Applies only to the four camera-based failure detectors (spaghetti, purge-chute pileup,
nozzle clumping, air printing). Unrelated to skip-objects or to `allow_skip_parts`.

#### Variants

- **`Low`**

  Least eager to halt the print.

- **`Medium`**

  Firmware default on every capture observed so far.

- **`High`**

  Most eager to halt the print.

#### Implementations

- <span id="xcamsensitivity-from-wire"></span>`fn from_wire(level: &str) -> Option<Self>`

  Parses the wire spelling (`"low"`/`"medium"`/`"high"`), case-insensitively.

- <span id="xcamsensitivity-as-str"></span>`fn as_str(&self) -> &'static str`

  Returns the wire spelling BambuStudio uses for this level (`"low"`/`"medium"`/`"high"`),
  which is also its serde form.

#### Trait Implementations

##### `impl Clone for XcamSensitivity`

- <span id="xcamsensitivity-clone"></span>`fn clone(&self) -> XcamSensitivity` — [`XcamSensitivity`](telemetry/xcam/index.md#xcamsensitivity)

##### `impl Copy for XcamSensitivity`

##### `impl Debug for XcamSensitivity`

- <span id="xcamsensitivity-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for XcamSensitivity`

- <span id="xcamsensitivity-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for XcamSensitivity`

##### `impl Eq for XcamSensitivity`

##### `impl PartialEq for XcamSensitivity`

- <span id="xcamsensitivity-partialeq-eq"></span>`fn eq(&self, other: &XcamSensitivity) -> bool` — [`XcamSensitivity`](telemetry/xcam/index.md#xcamsensitivity)

##### `impl Serialize for XcamSensitivity`

- <span id="xcamsensitivity-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `VirtualTray`

```rust
type VirtualTray = AmsTray;
```

External spool holder: `vt_tray` on single-nozzle models, each `vir_slot` entry on IDEX.

Its wire schema is an AMS tray's, so it is the same type, with the same fields, accessors and
merge. `id` is the holder's address (`"254"`/`"255"`), or empty if a push omitted it.


---

## Functions

### `is_developer_mode`

```rust
fn is_developer_mode(fun_hex: &str) -> Option<bool>
```

Evaluates Developer LAN Mode from the `fun` hex string [REF-MQTT-ENV §3.2.1].

Returns `Some(true)` when developer mode is enabled (MQTT signature NOT required),
`Some(false)` when disabled, or `None` if the string carries no hex digits. Bit 29
(`0x20000000`) is the `MQTT_SIGNATURE_REQUIRED` flag — when clear, developer mode is on.
Read with [`hex_bit`](telemetry/index.md#hex-bit), so a `0x` prefix, whitespace or a string longer than 16 digits all work.

### `hex_bit`

```rust
fn hex_bit(hex: &str, bit: u32) -> Option<bool>
```

Reads one bit of an unbounded-length hex capability string (`fun`, `fun2`), LSB-first from the right.

`fun2` "may have infinite length" per BambuStudio's own comment (`DeviceManager.cpp`),
which is why this walks hex digits from the right instead of parsing into an integer — a
string longer than 16 digits would fail that parse outright and report every capability as
absent.

Mirrors `DevUtil::get_flag_bits_no_border` (`DevUtil.cpp`): whitespace, a `0x`/`0X`
prefix and any non-hex characters are ignored, and an index past the end of the string reads
`false` rather than failing. Returns `None` only when no hex digits remain after filtering.

### `unpack_temperature`

```rust
fn unpack_temperature(raw: f64) -> HeaterTemps
```

**Types:** [`HeaterTemps`](../client/index.md#heatertemps)

Resolves a composite-packed temperature into actual and target [REF-THER-DECODE].

Accepts `f64` because the wire sends both integers and floats depending on model. Values
≤ 500 are direct temperatures (target `0`). Values > 500 are composite-packed: upper 16 bits
target, lower 16 bits actual.

Apply it only to the packed fields — `chamber_temper`, [`ExtruderInfo::temp`](telemetry/device/index.md#extruderinfo),
[`BedInfo::temp`](telemetry/device/index.md#bedinfo) and [`CtcInfo::temp`](telemetry/diagnostics/index.md#ctcinfo) — and prefer their `temperatures()` accessors, which
do it for you. The flat `bed_temper`/`nozzle_temper` fields are never packed: a legitimate
reading above 500 there would decode as nonsense.


---

## Constants

### `DEFAULT_COMMAND_COOLING_TEMP`
```rust
const DEFAULT_COMMAND_COOLING_TEMP: u32 = 50u32;
```

Fallback `cooling_temp` BambuStudio sends when a tray's filament has no drying preset
(`AMSDryControl.cpp`, `int cooling_temp = 50;`).

