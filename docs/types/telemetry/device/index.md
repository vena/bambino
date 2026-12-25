*[bambino](../../../index.md) / [types](../../index.md) / [telemetry](../index.md) / [device](index.md)*

---

# Module `device`

Device-level hardware telemetry (extruders, nozzles, bed, fans, airduct, CTC, cameras).

## Contents

- [Types](#types)
  - [`AirPurifierTelemetry`](#airpurifiertelemetry)
  - [`AirductCollection`](#airductcollection)
  - [`AirductModeListEntry`](#airductmodelistentry)
  - [`AirductPart`](#airductpart)
  - [`BedInfo`](#bedinfo)
  - [`BedTelemetry`](#bedtelemetry)
  - [`CamTelemetry`](#camtelemetry)
  - [`DeviceTelemetry`](#devicetelemetry)
  - [`ExtToolTelemetry`](#exttooltelemetry)
  - [`ExtruderCollection`](#extrudercollection)
  - [`ExtruderInfo`](#extruderinfo)
  - [`HolderTelemetry`](#holdertelemetry)
  - [`HtDryerTelemetry`](#htdryertelemetry)
  - [`NozzleCollection`](#nozzlecollection)
  - [`NozzleInfo`](#nozzleinfo)
  - [`AirductFanControl`](#airductfancontrol)
  - [`ExtrusionDirection`](#extrusiondirection)
  - [`FilamentEngagement`](#filamentengagement)
  - [`NozzleFlow`](#nozzleflow)
  - [`NozzleTool`](#nozzletool)
  - [`RackHotendTempState`](#rackhotendtempstate)
  - [`RackStatus`](#rackstatus)
  - [`RackType`](#racktype)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`AirPurifierTelemetry`](#airpurifiertelemetry) | struct | Air purifier (APS) state from `device.aps`, per BambuStudio's `DevAirPurifier.cpp`. |
| [`AirductCollection`](#airductcollection) | struct | Climate parts collection nested within `device` parameters. |
| [`AirductModeListEntry`](#airductmodelistentry) | struct | Entry in the airduct mode availability list reported by the printer. |
| [`AirductPart`](#airductpart) | struct | Represents an individual auxiliary routing component. |
| [`BedInfo`](#bedinfo) | struct | Bed info segment with composite-packed temperature. |
| [`BedTelemetry`](#bedtelemetry) | struct | Bed telemetry sub-object from `device.bed` on new-protocol printers. |
| [`CamTelemetry`](#camtelemetry) | struct | Timelapse storage counters from `device.cam`, per BambuStudio's `DevStorage::ParseV1_0`. |
| [`DeviceTelemetry`](#devicetelemetry) | struct | Device hardware state properties containing physical tooling descriptions. |
| [`ExtToolTelemetry`](#exttooltelemetry) | struct | Laser/cutter external tool telemetry from `device.ext_tool`. |
| [`ExtruderCollection`](#extrudercollection) | struct | IDEX extruder collection from `device.extruder` [REF-THER-DECODE §Dual-Extruder]. |
| [`ExtruderInfo`](#extruderinfo) | struct | Per-extruder thermal and routing state for IDEX platforms. |
| [`HolderTelemetry`](#holdertelemetry) | struct | Hotend rack state from `device.holder`, per BambuStudio's `DevNozzleRack::ParseRackInfoV1_0`. |
| [`HtDryerTelemetry`](#htdryertelemetry) | struct | Optional `ht` drying module state from `device.ht`, per BambuStudio's `DevHtDryerModule::ParseV1_0` (`DevDryer.cpp`). |
| [`NozzleCollection`](#nozzlecollection) | struct | Wrap block holding nozzle characteristics. |
| [`NozzleInfo`](#nozzleinfo) | struct | Dynamic extruder nozzle details. |
| [`AirductFanControl`](#airductfancontrol) | enum | Who controls an airduct fan in the current mode, from [`AirductCollection::fan_control`](#airductcollection). |
| [`ExtrusionDirection`](#extrusiondirection) | enum | An extruder's feed direction, from `device.extruder.info[].info` bits 11-12. |
| [`FilamentEngagement`](#filamentengagement) | enum | Whether filament is engaged at a hotend's inlet, from `device.nozzle.info[].stat` bits 6-8. |
| [`NozzleFlow`](#nozzleflow) | enum | A hotend's flow type, as BambuStudio's `NozzleFlowType` names it. |
| [`NozzleTool`](#nozzletool) | enum | What a `device.nozzle.info[]` entry is, from its `type`. |
| [`RackHotendTempState`](#rackhotendtempstate) | enum | A rack hotend's temperature state, from `device.nozzle.info[].stat` bits 3-4. |
| [`RackStatus`](#rackstatus) | enum | A hotend rack's operation, from `device.holder.stat`. |
| [`RackType`](#racktype) | enum | A hotend rack's type, from `device.holder`. |

## Types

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

  Gear code (`gear`); decode with [`AirPurifierTelemetry::purifier_gear`](#airpurifiertelemetry).

- **`rpm`**: `Option<i32>`

  Fan speed (`rpm`).

#### Implementations

- <span id="airpurifiertelemetry-purifier-gear"></span>`fn purifier_gear(&self) -> Option<PurifierGear>` — [`PurifierGear`](../../../mqtt/commands/hardware/index.md#purifiergear)

  The reported gear as a [`PurifierGear`](../../../mqtt/commands/hardware/index.md#purifiergear); `None` when absent or not a code BambuStudio defines.

#### Trait Implementations

##### `impl Clone for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-clone"></span>`fn clone(&self) -> AirPurifierTelemetry` — [`AirPurifierTelemetry`](#airpurifiertelemetry)

##### `impl Debug for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-default"></span>`fn default() -> AirPurifierTelemetry` — [`AirPurifierTelemetry`](#airpurifiertelemetry)

##### `impl Deserialize<'de> for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AirPurifierTelemetry`

##### `impl Eq for AirPurifierTelemetry`

##### `impl PartialEq for AirPurifierTelemetry`

- <span id="airpurifiertelemetry-partialeq-eq"></span>`fn eq(&self, other: &AirPurifierTelemetry) -> bool` — [`AirPurifierTelemetry`](#airpurifiertelemetry)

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

- <span id="airductcollection-fan-control"></span>`fn fan_control(&self, id: u32) -> Option<AirductFanControl>` — [`AirductFanControl`](#airductfancontrol)

  Who controls the fan reported as part `id` in the current `modeCur`.

  Follows BambuStudio's `FanControlNew::update_mode` (`Widgets/FanControl.cpp`): a fan in
  the current mode's `off` list is [`Off`](#airductfancontrol), one absent from its
  `ctrl` list is [`Auto`](#airductfancontrol), any other is
  [`Controllable`](#airductfancontrol), and a negative `modeCur` leaves every
  fan controllable. An absent list counts as empty, as in Studio. Ids are compared by fan
  port (`id >> 4`), the shift `DevFan::ParseV3_0` applies to both `parts[].id` and the lists.

  `None` when `modeCur` is unknown or no `modeList` entry matches it: this crate does not
  guess there, where Studio would default the fan to Auto.

  `PrinterClient::set_fan_speed` does not check this; an `M106` to an `Off` or `Auto` fan
  is ignored by the firmware.

#### Trait Implementations

##### `impl Clone for AirductCollection`

- <span id="airductcollection-clone"></span>`fn clone(&self) -> AirductCollection` — [`AirductCollection`](#airductcollection)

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

  Raw part ids (as in [`AirductPart::id`](#airductpart)) whose fan the user controls in this mode.
  
  A fan in neither this list nor [`off`](#airductmodelistentry) runs under firmware control. Read
  through [`AirductCollection::fan_control`](#airductcollection).

- **`off`**: `Option<Vec<u32>>`

  Raw part ids whose fan this mode holds off. Read through [`AirductCollection::fan_control`](#airductcollection).

#### Trait Implementations

##### `impl Clone for AirductModeListEntry`

- <span id="airductmodelistentry-clone"></span>`fn clone(&self) -> AirductModeListEntry` — [`AirductModeListEntry`](#airductmodelistentry)

##### `impl Debug for AirductModeListEntry`

- <span id="airductmodelistentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for AirductModeListEntry`

- <span id="airductmodelistentry-default"></span>`fn default() -> AirductModeListEntry` — [`AirductModeListEntry`](#airductmodelistentry)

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

- <span id="airductpart-clone"></span>`fn clone(&self) -> AirductPart` — [`AirductPart`](#airductpart)

##### `impl Debug for AirductPart`

- <span id="airductpart-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for AirductPart`

- <span id="airductpart-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AirductPart`

##### `impl Serialize for AirductPart`

- <span id="airductpart-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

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

- <span id="bedinfo-temperatures"></span>`fn temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../../../client/index.md#heatertemps)

  The bed's temperatures unpacked from `temp`; `None` when it is absent.

#### Trait Implementations

##### `impl Clone for BedInfo`

- <span id="bedinfo-clone"></span>`fn clone(&self) -> BedInfo` — [`BedInfo`](#bedinfo)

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

- <span id="bedtelemetry-clone"></span>`fn clone(&self) -> BedTelemetry` — [`BedTelemetry`](#bedtelemetry)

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

- <span id="camtelemetry-clone"></span>`fn clone(&self) -> CamTelemetry` — [`CamTelemetry`](#camtelemetry)

##### `impl Debug for CamTelemetry`

- <span id="camtelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for CamTelemetry`

- <span id="camtelemetry-default"></span>`fn default() -> CamTelemetry` — [`CamTelemetry`](#camtelemetry)

##### `impl Deserialize<'de> for CamTelemetry`

- <span id="camtelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for CamTelemetry`

##### `impl Eq for CamTelemetry`

##### `impl PartialEq for CamTelemetry`

- <span id="camtelemetry-partialeq-eq"></span>`fn eq(&self, other: &CamTelemetry) -> bool` — [`CamTelemetry`](#camtelemetry)

##### `impl Serialize for CamTelemetry`

- <span id="camtelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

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

- <span id="devicetelemetry-clone"></span>`fn clone(&self) -> DeviceTelemetry` — [`DeviceTelemetry`](#devicetelemetry)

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

- <span id="exttooltelemetry-clone"></span>`fn clone(&self) -> ExtToolTelemetry` — [`ExtToolTelemetry`](#exttooltelemetry)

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

  The active extruder's index from the `state` bitmask, matching [`ExtruderInfo::id`](#extruderinfo).

  `None` when `state` is absent, or while the printer is switching extruders.
  [`is_switching_extruders`](#extrudercollection) tells the two apart. For an
  absent `state`, BambuStudio keeps its default of extruder 0 (`m_current_extder_id`).

- <span id="extrudercollection-is-switching-extruders"></span>`fn is_switching_extruders(&self) -> bool`

  Whether the printer is switching extruders, so that none is active.

  The active index then reads `0xF`. BambuStudio's `DevExtderSystem::GetExtderById`
  returns no extruder for it and logs "the extruder maybe changing".

- <span id="extrudercollection-extruder-count"></span>`fn extruder_count(&self) -> u8`

  Returns the extruder count extracted from the `state` bitmask.

#### Trait Implementations

##### `impl Clone for ExtruderCollection`

- <span id="extrudercollection-clone"></span>`fn clone(&self) -> ExtruderCollection` — [`ExtruderCollection`](#extrudercollection)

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

  Composite-packed temperature; decode with [`temperatures()`](#extruderinfo).

- **`snow`**: `Option<u32>`

  Current AMS slot routing (confirmed against BambuStudio's `ExtderSystemParser::ParseV2_0`, `DevExtruderSystem.cpp`): low 8 bits (0–7) = slot_id, next 8 bits (8–15) = ams_id. A slot byte of `0xff` (including `0xFFFF`) means unmapped — see [`current_ams_slot()`](#extruderinfo).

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

- <span id="extruderinfo-extrusion-direction"></span>`fn extrusion_direction(&self) -> Option<ExtrusionDirection>` — [`ExtrusionDirection`](#extrusiondirection)

  Which way the extruder is feeding, from `info` bits 11-12; `None` when `info` is absent.

  BambuStudio's `decode_extrusion_direction` (`DeviceCore/DevExtruderSystem.cpp`).

- <span id="extruderinfo-temperatures"></span>`fn temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../../../client/index.md#heatertemps)

  Unpacks the composite `temp`; `None` when it is absent.

- <span id="extruderinfo-current-ams-slot"></span>`fn current_ams_slot(&self) -> Option<(u8, u8)>`

  Currently routed `(ams_id, slot_id)`, decoded from `snow` — the preferred source for
  resolving which physical tray is feeding this extruder right now, confirmed
  against BambuStudio's `ExtderSystemParser::ParseV2_0` (`DevExtruderSystem.cpp`), which
  decodes `snow` directly with no extruder-map inversion needed.

- <span id="extruderinfo-previous-ams-slot"></span>`fn previous_ams_slot(&self) -> Option<(u8, u8)>`

  Previously routed `(ams_id, slot_id)`, decoded from `spre`. See
  [`ExtruderInfo::current_ams_slot`](#extruderinfo)'s doc comment for the shared bit layout.

- <span id="extruderinfo-target-ams-slot"></span>`fn target_ams_slot(&self) -> Option<(u8, u8)>`

  Target `(ams_id, slot_id)` for an in-progress filament change, decoded from `star`. See
  [`ExtruderInfo::current_ams_slot`](#extruderinfo)'s doc comment for the shared bit layout.

#### Trait Implementations

##### `impl Clone for ExtruderInfo`

- <span id="extruderinfo-clone"></span>`fn clone(&self) -> ExtruderInfo` — [`ExtruderInfo`](#extruderinfo)

##### `impl Debug for ExtruderInfo`

- <span id="extruderinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for ExtruderInfo`

- <span id="extruderinfo-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for ExtruderInfo`

##### `impl Serialize for ExtruderInfo`

- <span id="extruderinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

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

  Rack status code (`stat`): `-1` unknown, else `0..=12`; read it through [`status`](#holdertelemetry).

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

- <span id="holdertelemetry-status"></span>`fn status(&self) -> RackStatus` — [`RackStatus`](#rackstatus)

  The rack's operation; [`RackStatus::Unknown`](#rackstatus) when `stat` is absent or out of range.

- <span id="holdertelemetry-rack-type"></span>`fn rack_type(&self) -> Option<RackType>` — [`RackType`](#racktype)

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

- <span id="holdertelemetry-clone"></span>`fn clone(&self) -> HolderTelemetry` — [`HolderTelemetry`](#holdertelemetry)

##### `impl Debug for HolderTelemetry`

- <span id="holdertelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for HolderTelemetry`

- <span id="holdertelemetry-default"></span>`fn default() -> HolderTelemetry` — [`HolderTelemetry`](#holdertelemetry)

##### `impl Deserialize<'de> for HolderTelemetry`

- <span id="holdertelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for HolderTelemetry`

##### `impl Eq for HolderTelemetry`

##### `impl PartialEq for HolderTelemetry`

- <span id="holdertelemetry-partialeq-eq"></span>`fn eq(&self, other: &HolderTelemetry) -> bool` — [`HolderTelemetry`](#holdertelemetry)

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

  Why the module will not dry (`forbid_reason`), as [`DryBlockReason`](../ams/index.md#dryblockreason) codes; see
  [`HtDryerTelemetry::forbid_reasons`](#htdryertelemetry).

- **`filament`**: `Option<String>`

  Filament type being dried (`filament`).

#### Implementations

- <span id="htdryertelemetry-power-adapter-connected"></span>`fn power_adapter_connected(&self) -> Option<bool>`

  Whether the module's power adapter is connected (`state` bits 0-1 equal `1`).

- <span id="htdryertelemetry-dry-status"></span>`fn dry_status(&self) -> Option<AmsDryStatus>` — [`AmsDryStatus`](../ams/index.md#amsdrystatus)

  Drying status from `state` bits 2-5.

- <span id="htdryertelemetry-damper-open"></span>`fn damper_open(&self) -> Option<bool>`

  Whether the damper is open (`state` bit 6).

- <span id="htdryertelemetry-dry-sub-status"></span>`fn dry_sub_status(&self) -> Option<AmsDrySubStatus>` — [`AmsDrySubStatus`](../ams/index.md#amsdrysubstatus)

  Drying sub-status from `state` bits 7-8.

- <span id="htdryertelemetry-forbid-reasons"></span>`fn forbid_reasons(&self) -> Option<Vec<DryBlockReason>>` — [`DryBlockReason`](../ams/index.md#dryblockreason)

  Decodes [`forbid_reason`](#htdryertelemetry) into typed reasons, in reported order.

#### Trait Implementations

##### `impl Clone for HtDryerTelemetry`

- <span id="htdryertelemetry-clone"></span>`fn clone(&self) -> HtDryerTelemetry` — [`HtDryerTelemetry`](#htdryertelemetry)

##### `impl Debug for HtDryerTelemetry`

- <span id="htdryertelemetry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for HtDryerTelemetry`

- <span id="htdryertelemetry-default"></span>`fn default() -> HtDryerTelemetry` — [`HtDryerTelemetry`](#htdryertelemetry)

##### `impl Deserialize<'de> for HtDryerTelemetry`

- <span id="htdryertelemetry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for HtDryerTelemetry`

##### `impl PartialEq for HtDryerTelemetry`

- <span id="htdryertelemetry-partialeq-eq"></span>`fn eq(&self, other: &HtDryerTelemetry) -> bool` — [`HtDryerTelemetry`](#htdryertelemetry)

##### `impl Serialize for HtDryerTelemetry`

- <span id="htdryertelemetry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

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

  Bitmask of hotends whose tool is connected, indexed by [`NozzleInfo::addr_id`](#nozzleinfo) (`hc`).
  
  BambuStudio reads it into `DevNozzle::m_hc_state` (`DevNozzleSystemParser::ParseV2_0`).
  Read it through [`is_tool_lost_in_holder`](#nozzlecollection).

#### Implementations

- <span id="nozzlecollection-is-present"></span>`fn is_present(&self, nozzle: &NozzleInfo) -> Option<bool>` — [`NozzleInfo`](#nozzleinfo)

  Whether `nozzle` is physically present, from `exist` indexed by [`NozzleInfo::id`](#nozzleinfo).

  `None` when `exist` is absent or unreadable. BambuStudio's `DevNozzle::m_is_exist` then keeps its
  default of present; this accessor leaves that choice to the caller.

  Don't infer presence from the entry itself. A serial of `"N/A"` with no temperature
  rating also describes a fitted hotend without a chip, such as the H2C's fixed left one
  (id 1), and [`NozzleInfo::diameter`](#nozzleinfo) and [`stat`](https://docs.rs/libc/latest/libc/unix/bsd/apple/struct.stat.html) don't state it either.

- <span id="nozzlecollection-is-tool-lost-in-holder"></span>`fn is_tool_lost_in_holder(&self, nozzle: &NozzleInfo) -> bool` — [`NozzleInfo`](#nozzleinfo)

  Whether `nozzle`'s tool is connected but its hotend is gone (`hc` bit set, `exist` bit clear).

  BambuStudio's `DevNozzle::IsToolLostInHolder` is `m_hc_state && !m_is_exist`, and both
  default to `true` when the push omits `hc`, `addr_id` or `exist`. This returns `false` in
  those cases instead, so a push that never carried the rack fields cannot report a lost tool.

- <span id="nozzlecollection-filament-engagement-of"></span>`fn filament_engagement_of(&self, nozzle: &NozzleInfo) -> FilamentEngagement` — [`NozzleInfo`](#nozzleinfo), [`FilamentEngagement`](#filamentengagement)

  `nozzle`'s filament engagement, `None` for a hotend that is not present.

  Applies BambuStudio's `DevNozzle::GetFilamentEngagementStatus` rule that an empty
  position reads [`FilamentEngagement::None`](#filamentengagement). With `exist` absent the hotend counts as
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
  bitmask. See [`is_being_read`](#nozzlecollection).

- <span id="nozzlecollection-is-being-read"></span>`fn is_being_read(&self, nozzle: &NozzleInfo) -> bool` — [`NozzleInfo`](#nozzleinfo)

  Whether `nozzle` is being read: the target byte is `0xFF` or its position id.

  BambuStudio's `DevicePageHotendSlotStateResolver::ResolveOpState`.

#### Trait Implementations

##### `impl Clone for NozzleCollection`

- <span id="nozzlecollection-clone"></span>`fn clone(&self) -> NozzleCollection` — [`NozzleCollection`](#nozzlecollection)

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
  0–3) is the slot index within the rack — see [`NozzleInfo::is_rack_stored()`](#nozzleinfo).

- **`diameter`**: `Option<f32>`

  Nozzle orifice diameter in millimeters (e.g. 0.4).
  
  **Can be stale.** An empty hotend is still reported in `nozzle_info`, carrying the
  diameter of the nozzle it last held — measured on an idle H2C, where an unoccupied
  position read `diameter: 0.4` alongside `max_temp: 0` and serial `"N/A"`. Establish
  presence with [`NozzleCollection::is_present()`](#nozzlecollection) before trusting this.

- **`tm`**: `Option<u32>`

  Target maximum temperature (Standard Platform abbreviated representation). Each of the
  four values below has two wire spellings; read them through [`max_temp_c`](#nozzleinfo),
  [`serial`](#nozzleinfo), [`filament_colour`](#nozzleinfo) and
  [`filament_id`](#nozzleinfo), which fall back from one to the other.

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
  occupied and empty alike — use [`NozzleCollection::is_present()`](#nozzlecollection) instead.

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
  = no slot. Read it through [`current_ams_slot`](#nozzleinfo).
  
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
  follows: see [`MappingNozzles`](../../../ams/auto_map/index.md#mappingnozzles). BambuStudio reads it as an integer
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
  [`temperatures`](#nozzleinfo).

- **`c_t`**: `Option<u32>`

  Hotend switch count (`c_t`): how many times this hotend has been swapped in.

#### Implementations

- <span id="nozzleinfo-temperatures"></span>`fn temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](../../../client/index.md#heatertemps)

  The hotend's current and target temperature, unpacked from [`temp`](#nozzleinfo).

  BambuStudio's `DevNozzleSystemParser::ParseV2_0` splits it into 16-bit halves with no
  threshold, unlike [`unpack_temperature`](../index.md#unpack-temperature), which treats a value up to 500 as an actual
  reading only. The two agree for any real reading, since a non-zero target puts the raw
  value above 65535.

- <span id="nozzleinfo-switch-count"></span>`fn switch_count(&self) -> Option<u32>`

  How many times this hotend has been swapped in, from [`c_t`](#nozzleinfo).

- <span id="nozzleinfo-rack-temperature-state"></span>`fn rack_temperature_state(&self) -> Option<RackHotendTempState>` — [`RackHotendTempState`](#rackhotendtempstate)

  The rack hotend's temperature state, `stat` bits 3-4; `None` when `stat` is absent.

  BambuStudio reads it only when the rack is directly connected
  ([`HolderTelemetry::is_direct_connected`](#holdertelemetry)) and ignores it otherwise, so gate on that.

- <span id="nozzleinfo-filament-engagement"></span>`fn filament_engagement(&self) -> FilamentEngagement` — [`FilamentEngagement`](#filamentengagement)

  Filament engagement at the inlet, `stat` bits 6-8; [`FilamentEngagement::None`](#filamentengagement) when `stat` is absent.

  BambuStudio's `DevNozzle::GetFilamentEngagementStatus` also reports none for a hotend that
  is not present; use [`NozzleCollection::filament_engagement_of`](#nozzlecollection) for that.

- <span id="nozzleinfo-current-ams-slot"></span>`fn current_ams_slot(&self) -> Option<(u8, u8)>`

  Currently routed `(ams_id, slot_id)`, decoded from [`snow`](#nozzleinfo).

  Same layout and `0xFF` rule as [`ExtruderInfo::current_ams_slot`](#extruderinfo); BambuStudio's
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

- <span id="nozzleinfo-tool"></span>`fn tool(&self) -> Option<NozzleTool>` — [`NozzleTool`](#nozzletool)

  What kind of tool this entry is, decoded from [`nozzle_type`](#nozzleinfo), or `None`
  when the type is absent or not recognised as a tool.

  BambuStudio's `s_parse_nozzle_type` (`DevNozzleSystem.cpp`): a legacy material name or
  `"N/A"` is a hotend; a code of four or more characters is a hotend for `H`, a cutter for
  `C`, a laser for `L` and a fan for `F`, and no tool for any other letter. A shorter
  unrecognised string is no tool.

- <span id="nozzleinfo-flow"></span>`fn flow(&self) -> Option<NozzleFlow>` — [`NozzleFlow`](#nozzleflow)

  The flow type, decoded from [`nozzle_type`](#nozzleinfo), or `None` when it has none.

  BambuStudio's `s_parse_nozzle_type` never resets its flow, which starts as standard, so a
  legacy material name, an `H` code with an unknown flow letter and a short unrecognised
  string are all [`NozzleFlow::Standard`](#nozzleflow). Only `"N/A"`, a code of four or more characters
  that doesn't start with `H`, and an absent type have none.

- <span id="nozzleinfo-effective-diameter"></span>`fn effective_diameter(&self) -> f32`

  The orifice diameter in mm that BambuStudio uses: a `-<diameter>` suffix of an `H` code
  (`"HS01-0.6"`, rounded to 0.1), else [`diameter`](#nozzleinfo), else `0.0`.

- <span id="nozzleinfo-has-filament-at-inlet"></span>`fn has_filament_at_inlet(&self) -> bool`

  Whether filament is engaged at this hotend's inlet, decoded from [`stat`](#nozzleinfo).

  BambuStudio sets `HasFilamentAtNozzleInlet` on a directly connected rack when `stat` is
  present and bit 5 is set or bits 6 to 8 are not zero (`DevNozzleSystemParser::ParseV2_0`).
  With no `stat` it is `false`.

#### Trait Implementations

##### `impl Clone for NozzleInfo`

- <span id="nozzleinfo-clone"></span>`fn clone(&self) -> NozzleInfo` — [`NozzleInfo`](#nozzleinfo)

##### `impl Debug for NozzleInfo`

- <span id="nozzleinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for NozzleInfo`

- <span id="nozzleinfo-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for NozzleInfo`

##### `impl Serialize for NozzleInfo`

- <span id="nozzleinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AirductFanControl`

```rust
enum AirductFanControl {
    Off,
    Auto,
    Controllable,
}
```

Who controls an airduct fan in the current mode, from [`AirductCollection::fan_control`](#airductcollection).

#### Variants

- **`Off`**

  The mode holds the fan off; an `M106` to it is ignored.

- **`Auto`**

  The firmware drives the fan in this mode; an `M106` to it is ignored.

- **`Controllable`**

  The user sets the fan's speed.

#### Trait Implementations

##### `impl Clone for AirductFanControl`

- <span id="airductfancontrol-clone"></span>`fn clone(&self) -> AirductFanControl` — [`AirductFanControl`](#airductfancontrol)

##### `impl Copy for AirductFanControl`

##### `impl Debug for AirductFanControl`

- <span id="airductfancontrol-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AirductFanControl`

##### `impl Hash for AirductFanControl`

- <span id="airductfancontrol-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AirductFanControl`

- <span id="airductfancontrol-partialeq-eq"></span>`fn eq(&self, other: &AirductFanControl) -> bool` — [`AirductFanControl`](#airductfancontrol)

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

- <span id="extrusiondirection-clone"></span>`fn clone(&self) -> ExtrusionDirection` — [`ExtrusionDirection`](#extrusiondirection)

##### `impl Copy for ExtrusionDirection`

##### `impl Debug for ExtrusionDirection`

- <span id="extrusiondirection-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for ExtrusionDirection`

##### `impl PartialEq for ExtrusionDirection`

- <span id="extrusiondirection-partialeq-eq"></span>`fn eq(&self, other: &ExtrusionDirection) -> bool` — [`ExtrusionDirection`](#extrusiondirection)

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

- <span id="filamentengagement-clone"></span>`fn clone(&self) -> FilamentEngagement` — [`FilamentEngagement`](#filamentengagement)

##### `impl Copy for FilamentEngagement`

##### `impl Debug for FilamentEngagement`

- <span id="filamentengagement-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FilamentEngagement`

##### `impl PartialEq for FilamentEngagement`

- <span id="filamentengagement-partialeq-eq"></span>`fn eq(&self, other: &FilamentEngagement) -> bool` — [`FilamentEngagement`](#filamentengagement)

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

- <span id="nozzleflow-clone"></span>`fn clone(&self) -> NozzleFlow` — [`NozzleFlow`](#nozzleflow)

##### `impl Copy for NozzleFlow`

##### `impl Debug for NozzleFlow`

- <span id="nozzleflow-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleFlow`

##### `impl PartialEq for NozzleFlow`

- <span id="nozzleflow-partialeq-eq"></span>`fn eq(&self, other: &NozzleFlow) -> bool` — [`NozzleFlow`](#nozzleflow)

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

- <span id="nozzletool-clone"></span>`fn clone(&self) -> NozzleTool` — [`NozzleTool`](#nozzletool)

##### `impl Copy for NozzleTool`

##### `impl Debug for NozzleTool`

- <span id="nozzletool-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleTool`

##### `impl PartialEq for NozzleTool`

- <span id="nozzletool-partialeq-eq"></span>`fn eq(&self, other: &NozzleTool) -> bool` — [`NozzleTool`](#nozzletool)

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

- <span id="rackhotendtempstate-clone"></span>`fn clone(&self) -> RackHotendTempState` — [`RackHotendTempState`](#rackhotendtempstate)

##### `impl Copy for RackHotendTempState`

##### `impl Debug for RackHotendTempState`

- <span id="rackhotendtempstate-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackHotendTempState`

##### `impl PartialEq for RackHotendTempState`

- <span id="rackhotendtempstate-partialeq-eq"></span>`fn eq(&self, other: &RackHotendTempState) -> bool` — [`RackHotendTempState`](#rackhotendtempstate)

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

  Decodes `holder.stat`; `-1` and every value outside `0..=12` are [`RackStatus::Unknown`](#rackstatus).

#### Trait Implementations

##### `impl Clone for RackStatus`

- <span id="rackstatus-clone"></span>`fn clone(&self) -> RackStatus` — [`RackStatus`](#rackstatus)

##### `impl Copy for RackStatus`

##### `impl Debug for RackStatus`

- <span id="rackstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackStatus`

##### `impl PartialEq for RackStatus`

- <span id="rackstatus-partialeq-eq"></span>`fn eq(&self, other: &RackStatus) -> bool` — [`RackStatus`](#rackstatus)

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

- <span id="racktype-clone"></span>`fn clone(&self) -> RackType` — [`RackType`](#racktype)

##### `impl Copy for RackType`

##### `impl Debug for RackType`

- <span id="racktype-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackType`

##### `impl PartialEq for RackType`

- <span id="racktype-partialeq-eq"></span>`fn eq(&self, other: &RackType) -> bool` — [`RackType`](#racktype)

