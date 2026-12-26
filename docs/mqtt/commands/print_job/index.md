*[bambino](../../../index.md) / [mqtt](../../index.md) / [commands](../index.md) / [print_job](index.md)*

---

# Module `print_job`

Print job dispatch (file selection, AMS material mapping, plate/timelapse config).

## Contents

- [Types](#types)
  - [`AutoNozzleMappingPayload`](#autonozzlemappingpayload)
  - [`AutoNozzleMappingReply`](#autonozzlemappingreply)
  - [`AutoNozzleMappingResponse`](#autonozzlemappingresponse)
  - [`AutoNozzleMappingV0Input`](#autonozzlemappingv0input)
  - [`FilamentNozzleInfo`](#filamentnozzleinfo)
  - [`HotendInfo`](#hotendinfo)
  - [`NozzleGroupInfo`](#nozzlegroupinfo)
  - [`NozzleRack`](#nozzlerack)
  - [`PrintJobConfig`](#printjobconfig)
  - [`ProjectFilePayload`](#projectfilepayload)
  - [`AmsMappingTable`](#amsmappingtable)
  - [`AmsSource`](#amssource)
  - [`BedType`](#bedtype)
  - [`CalibrationMode`](#calibrationmode)
  - [`JobFileLocation`](#jobfilelocation)
  - [`NozzleRouting`](#nozzlerouting)
  - [`SlicedFor`](#slicedfor)
  - [`AutoNozzleMappingRequest`](#autonozzlemappingrequest)
  - [`ProjectFileRequest`](#projectfilerequest)
- [Functions](#functions)
  - [`resolve_rack_nozzle_mapping`](#resolve-rack-nozzle-mapping)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`AutoNozzleMappingPayload`](#autonozzlemappingpayload) | struct | Payload of the `get_auto_nozzle_mapping` request, in either of its two versions. |
| [`AutoNozzleMappingReply`](#autonozzlemappingreply) | struct | The `print` object of a `get_auto_nozzle_mapping` reply. |
| [`AutoNozzleMappingResponse`](#autonozzlemappingresponse) | struct | A `get_auto_nozzle_mapping` reply, the whole `print` message. |
| [`AutoNozzleMappingV0Input`](#autonozzlemappingv0input) | struct | What a version 0 `get_auto_nozzle_mapping` request is built from. |
| [`FilamentNozzleInfo`](#filamentnozzleinfo) | struct | One `fila_info` entry of a version 0 request: a filament and one nozzle group it prints with. |
| [`HotendInfo`](#hotendinfo) | struct | One `nozzle_info` entry of a version 0 request: a hotend the printer reports as normal. |
| [`NozzleGroupInfo`](#nozzlegroupinfo) | struct | One `group_info` entry of a version 1 request: a logical nozzle group the slice used. |
| [`NozzleRack`](#nozzlerack) | struct | Tool-changer rack routing for a print job: both inputs [`resolve_rack_nozzle_mapping`](#resolve-rack-nozzle-mapping) needs. |
| [`PrintJobConfig`](#printjobconfig) | struct | Structured configuration for submitting a print job [REF-MQTT-LIFECYCLE]. |
| [`ProjectFilePayload`](#projectfilepayload) | struct | Payload layout to submit and execute a physical `.3mf` print from MicroSD card storage. |
| [`AmsMappingTable`](#amsmappingtable) | enum | Represents the conditional, polymorphic typing needed for the `ams_mapping` key [REF-MQTT-LIFECYCLE]. |
| [`AmsSource`](#amssource) | enum | Where a print job's AMS routing comes from: one mapping form or the other, never both. |
| [`BedType`](#bedtype) | enum | The bed plate type a job sends as `bed_type`. |
| [`CalibrationMode`](#calibrationmode) | enum | Tri-state calibration setting: force every print, skip entirely, or let the firmware decide based on whether the relevant calibration ran recently [REF-MQTT-LIFECYCLE]. |
| [`JobFileLocation`](#jobfilelocation) | enum | Where the printer finds a job's `.3mf`, which decides the start command's `url` [REF-MQTT-LIFECYCLE]. |
| [`NozzleRouting`](#nozzlerouting) | enum | How a print job's `nozzle_mapping` is chosen: the H2C's rack routing, or what the printer's firmware returned. |
| [`SlicedFor`](#slicedfor) | enum | Which printer model a job's `.3mf` was sliced for, as [`PrinterClient::start_print`](../../../client/index.md#printerclient) checks it. |
| [`resolve_rack_nozzle_mapping`](#resolve-rack-nozzle-mapping) | fn | Translates a per-slot extruder mapping into an H2C `nozzle_mapping` of physical nozzle IDs. |
| [`AutoNozzleMappingRequest`](#autonozzlemappingrequest) | type | Asks the printer's firmware which nozzle each filament should use [REF-MQTT-LIFECYCLE]. |
| [`ProjectFileRequest`](#projectfilerequest) | type | Submits a `.3mf` print job from the SD card for execution. |

## Types

### `AutoNozzleMappingPayload`

```rust
struct AutoNozzleMappingPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub version: Option<u32>,
    pub group_info: Option<Vec<NozzleGroupInfo>>,
    pub calibration: Option<i32>,
    pub extrude_cali_manual_mode: Option<i32>,
    pub filament_seq: Option<Vec<i32>>,
    pub ams_mapping: Option<Vec<i32>>,
    pub fila_info: Option<Vec<FilamentNozzleInfo>>,
    pub nozzle_info: Option<Vec<HotendInfo>>,
}
```

Payload of the `get_auto_nozzle_mapping` request, in either of its two versions.

Version 1 sends `version` and `group_info`; version 0 sends the rest and no `version`. Build
it with [`AutoNozzleMappingRequest::v1`](#autonozzlemappingrequest) or [`AutoNozzleMappingRequest::v0`](#autonozzlemappingrequest). Single-source
(BambuStudio's `DevNozzleMappingCtrl`, `DeviceCore/DevMappingNozzle.cpp`) and unverified on
hardware.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"get_auto_nozzle_mapping"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`version`**: `Option<u32>`

  `1` for a version 1 request, absent for version 0.

- **`group_info`**: `Option<Vec<NozzleGroupInfo>>`

  Version 1: one entry per distinct nozzle group of the slice.

- **`calibration`**: `Option<i32>`

  Version 0: the job's flow calibration, `0` off, `1` on, `2` auto.

- **`extrude_cali_manual_mode`**: `Option<i32>`

  Version 0: the job's `extrude_cali_manual_mode`, or BambuStudio's default `0` (profiles shared by type) when the job sets none.

- **`filament_seq`**: `Option<Vec<i32>>`

  Version 0: the position in the change sequence each filament first appears at, indexed by
  1-based filament id, `-1` for one that doesn't; `[-1]` for no sequence.

- **`ams_mapping`**: `Option<Vec<i32>>`

  Version 0: 33 entries indexed by 1-based filament id, `(ams_id << 8) | slot_id` for a matched filament, `-1` for an unmatched one and `65535` for an index no filament uses.

- **`fila_info`**: `Option<Vec<FilamentNozzleInfo>>`

  Version 0: one entry per filament and nozzle group it prints with.

- **`nozzle_info`**: `Option<Vec<HotendInfo>>`

  Version 0: the printer's hotends that report normal, carriage first, then rack.

#### Trait Implementations

##### `impl Clone for AutoNozzleMappingPayload`

- <span id="autonozzlemappingpayload-clone"></span>`fn clone(&self) -> AutoNozzleMappingPayload` — [`AutoNozzleMappingPayload`](#autonozzlemappingpayload)

##### `impl Debug for AutoNozzleMappingPayload`

- <span id="autonozzlemappingpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for AutoNozzleMappingPayload`

- <span id="autonozzlemappingpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AutoNozzleMappingReply`

```rust
struct AutoNozzleMappingReply {
    pub command: String,
    pub sequence_id: String,
    pub result: Option<String>,
    pub reason: Option<String>,
    pub errno: Option<i32>,
    pub kind: Option<String>,
    pub version: Option<i32>,
    pub mapping: Option<Vec<i32>>,
}
```

The `print` object of a `get_auto_nozzle_mapping` reply.

BambuStudio's `ParseAutoNozzleMapping` also reads `detail`, which is left out here.

#### Fields

- **`command`**: `String`

  Wire command name, `"get_auto_nozzle_mapping"`.

- **`sequence_id`**: `String`

  The request's `sequence_id`, which pairs the reply with it.

- **`result`**: `Option<String>`

  The verdict; `"fail"` and `"failed"` are refusals, which BambuStudio also treats as blocking.

- **`reason`**: `Option<String>`

  The printer's free-text reason for a refusal.

- **`errno`**: `Option<i32>`

  The printer's per-command error code.

- **`kind`**: `Option<String>`

  The reply's `type`.

- **`version`**: `Option<i32>`

  The version the reply answers.

- **`mapping`**: `Option<Vec<i32>>`

  The nozzle position of each filament index; absent on a refusal.

#### Implementations

- <span id="autonozzlemappingreply-from-reply"></span>`fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>>` — [`Error`](../../../error/index.md#error)

  Reads a `get_auto_nozzle_mapping` reply out of a report-topic payload.

  Works on the payload of a `TelemetryEvent::Command` message and of a
  `TelemetryEvent::Unknown` one alike.

  - `None`: the payload is not a reply to this command (another or no `command`, or not JSON).
  - `Some(Err(Error::Serialization(_)))`: it names this command but doesn't parse.
  - `Some(Ok(_))`: parsed.

  The `sequence_id` is not checked; matching a reply to a request is the command handle's job.
  Turn the reply into the mapping with [`into_mapping`](#autonozzlemappingreply).

- <span id="autonozzlemappingreply-into-mapping"></span>`fn into_mapping(self) -> Result<Option<Vec<i32>>, Error>` — [`Error`](../../../error/index.md#error)

  Decides what the printer's answer means for the job: the nozzle position of each filament index, or no mapping.

  `Ok(None)` for a reply with no `mapping` or an empty one, logged at `warn`: the job then
  goes without one.

  # Errors

  [`Error::ProtocolViolation`](../../../error/index.md#error) when the printer answers `result` `"fail"` or `"failed"`,
  carrying its `reason` and `errno`.

- <span id="autonozzlemappingreply-is-failure"></span>`fn is_failure(&self) -> bool`

  Whether `result` is one of the refusals BambuStudio blocks Send on, `"fail"` or `"failed"`.

#### Trait Implementations

##### `impl Clone for AutoNozzleMappingReply`

- <span id="autonozzlemappingreply-clone"></span>`fn clone(&self) -> AutoNozzleMappingReply` — [`AutoNozzleMappingReply`](#autonozzlemappingreply)

##### `impl Debug for AutoNozzleMappingReply`

- <span id="autonozzlemappingreply-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for AutoNozzleMappingReply`

- <span id="autonozzlemappingreply-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AutoNozzleMappingReply`

### `AutoNozzleMappingResponse`

```rust
struct AutoNozzleMappingResponse {
    pub print: AutoNozzleMappingReply,
}
```

A `get_auto_nozzle_mapping` reply, the whole `print` message.

#### Fields

- **`print`**: `AutoNozzleMappingReply`

  The reply's `print` object.

#### Trait Implementations

##### `impl Clone for AutoNozzleMappingResponse`

- <span id="autonozzlemappingresponse-clone"></span>`fn clone(&self) -> AutoNozzleMappingResponse` — [`AutoNozzleMappingResponse`](#autonozzlemappingresponse)

##### `impl Debug for AutoNozzleMappingResponse`

- <span id="autonozzlemappingresponse-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for AutoNozzleMappingResponse`

- <span id="autonozzlemappingresponse-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for AutoNozzleMappingResponse`

### `AutoNozzleMappingV0Input<'a>`

```rust
struct AutoNozzleMappingV0Input<'a> {
    pub job: &'a PrintJobConfig,
    pub plate: &'a crate::ftps::project::PlateFilaments,
    pub filament_sequence: &'a [u32],
    pub ams: &'a crate::ams::AmsMappingResult,
    pub ams_report: Option<&'a crate::types::telemetry::AmsStatusReport>,
    pub external_spools: &'a [crate::types::telemetry::VirtualTray],
    pub nozzles: Option<&'a crate::types::telemetry::NozzleCollection>,
}
```

What a version 0 `get_auto_nozzle_mapping` request is built from.

Every field is data the caller already holds, so [`AutoNozzleMappingRequest::v0`](#autonozzlemappingrequest) does no I/O.

#### Fields

- **`job`**: `&'a PrintJobConfig`

  The job the mapping is for, which supplies the flow calibration and PA switch.

- **`plate`**: `&'a crate::ftps::project::PlateFilaments`

  The plate's filaments and `<nozzle>` elements.

- **`filament_sequence`**: `&'a [u32]`

  The plate's filament change order, 1-based, from
  [`ProjectRead::filament_sequence`](../../../ftps/project/index.md).

- **`ams`**: `&'a crate::ams::AmsMappingResult`

  The AMS mapping [`derive_ams_mapping`](../../../client/index.md#printerclient) found.

- **`ams_report`**: `Option<&'a crate::types::telemetry::AmsStatusReport>`

  The cached AMS telemetry, which supplies the matched trays' preset and colour.

- **`external_spools`**: `&'a [crate::types::telemetry::VirtualTray]`

  The cached external spools (`vir_slot`).

- **`nozzles`**: `Option<&'a crate::types::telemetry::NozzleCollection>`

  The cached `device.nozzle` telemetry, which supplies `nozzle_info`.

#### Trait Implementations

##### `impl Clone for AutoNozzleMappingV0Input<'a>`

- <span id="autonozzlemappingv0input-clone"></span>`fn clone(&self) -> AutoNozzleMappingV0Input<'a>` — [`AutoNozzleMappingV0Input`](#autonozzlemappingv0input)

##### `impl Copy for AutoNozzleMappingV0Input<'a>`

##### `impl Debug for AutoNozzleMappingV0Input<'a>`

- <span id="autonozzlemappingv0input-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `FilamentNozzleInfo`

```rust
struct FilamentNozzleInfo {
    pub id: u32,
    pub direction: u8,
    pub group: u32,
    pub nozzle_d: String,
    pub nozzle_v: String,
    pub cate: String,
    pub color: String,
}
```

One `fila_info` entry of a version 0 request: a filament and one nozzle group it prints with.

#### Fields

- **`id`**: `u32`

  The project filament id, 1-based.

- **`direction`**: `u8`

  `1` for a nozzle on the left extruder, `2` otherwise.

- **`group`**: `u32`

  The nozzle's group id.

- **`nozzle_d`**: `String`

  The nozzle diameter with two decimals, such as `"0.40"`.

- **`nozzle_v`**: `String`

  The nozzle's flow, `"Standard"`, `"High Flow"`, `"TPU High Flow"`, `"TPU285"` or `"E3D High Flow"`; empty for a mixed one.

- **`cate`**: `String`

  The `tray_info_idx` of the tray the filament matched, else the filament's own.

- **`color`**: `String`

  The matched tray's `tray_color`; empty when the filament matched none.

#### Trait Implementations

##### `impl Clone for FilamentNozzleInfo`

- <span id="filamentnozzleinfo-clone"></span>`fn clone(&self) -> FilamentNozzleInfo` — [`FilamentNozzleInfo`](#filamentnozzleinfo)

##### `impl Debug for FilamentNozzleInfo`

- <span id="filamentnozzleinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for FilamentNozzleInfo`

- <span id="filamentnozzleinfo-partialeq-eq"></span>`fn eq(&self, other: &FilamentNozzleInfo) -> bool` — [`FilamentNozzleInfo`](#filamentnozzleinfo)

##### `impl Serialize for FilamentNozzleInfo`

- <span id="filamentnozzleinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `HotendInfo`

```rust
struct HotendInfo {
    pub pos: i32,
    pub nozzle_d: String,
    pub nozzle_v: String,
    pub wear: f32,
    pub cate: String,
    pub color: String,
}
```

One `nozzle_info` entry of a version 0 request: a hotend the printer reports as normal.

#### Fields

- **`pos`**: `i32`

  The hotend's position: its carriage index, or `0x10` above its rack dock.

- **`nozzle_d`**: `String`

  The diameter with two decimals.

- **`nozzle_v`**: `String`

  The flow, as in [`FilamentNozzleInfo::nozzle_v`](#filamentnozzleinfo); empty when the hotend reports none.

- **`wear`**: `f32`

  The wear value.

- **`cate`**: `String`

  The `fila_id` of the filament in the hotend.

- **`color`**: `String`

  The `color_m` of the filament in the hotend.

#### Trait Implementations

##### `impl Clone for HotendInfo`

- <span id="hotendinfo-clone"></span>`fn clone(&self) -> HotendInfo` — [`HotendInfo`](#hotendinfo)

##### `impl Debug for HotendInfo`

- <span id="hotendinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for HotendInfo`

- <span id="hotendinfo-partialeq-eq"></span>`fn eq(&self, other: &HotendInfo) -> bool` — [`HotendInfo`](#hotendinfo)

##### `impl Serialize for HotendInfo`

- <span id="hotendinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleGroupInfo`

```rust
struct NozzleGroupInfo {
    pub id: u32,
    pub ext: u32,
    pub dia: f64,
    pub vol: &'static str,
}
```

One `group_info` entry of a version 1 request: a logical nozzle group the slice used.

#### Fields

- **`id`**: `u32`

  The group id, a `<nozzle>`'s `id`.

- **`ext`**: `u32`

  The extruder, the file's 1-based `extruder_id`.

- **`dia`**: `f64`

  The nozzle diameter in mm.

- **`vol`**: `&'static str`

  The flow: `"Standard"`, `"High Flow"`, `"TPU Flow"` (BambuStudio's spelling) or `"E3D High Flow"`.

#### Trait Implementations

##### `impl Clone for NozzleGroupInfo`

- <span id="nozzlegroupinfo-clone"></span>`fn clone(&self) -> NozzleGroupInfo` — [`NozzleGroupInfo`](#nozzlegroupinfo)

##### `impl Debug for NozzleGroupInfo`

- <span id="nozzlegroupinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for NozzleGroupInfo`

- <span id="nozzlegroupinfo-partialeq-eq"></span>`fn eq(&self, other: &NozzleGroupInfo) -> bool` — [`NozzleGroupInfo`](#nozzlegroupinfo)

##### `impl Serialize for NozzleGroupInfo`

- <span id="nozzlegroupinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleRack`

```rust
struct NozzleRack {
    pub slot_extruders: Vec<i32>,
    pub rack_nozzle_id: i32,
}
```

Tool-changer rack routing for a print job: both inputs [`resolve_rack_nozzle_mapping`](#resolve-rack-nozzle-mapping) needs.

#### Fields

- **`slot_extruders`**: `Vec<i32>`

  Extruder index per filament slot, negative for unprinted slots.

- **`rack_nozzle_id`**: `i32`

  Physical nozzle ID of the rack position the printer currently reports as live, in the
  model's [`rack_nozzle_ids`](../../../quirks/index.md#modelquirks) (`16..=21` on an
  H2C, `16..=24` on an H3C). The caller must supply this because
  the mounted hotend can change between slicing and dispatch, and bambino does not model
  rack telemetry.

#### Trait Implementations

##### `impl Clone for NozzleRack`

- <span id="nozzlerack-clone"></span>`fn clone(&self) -> NozzleRack` — [`NozzleRack`](#nozzlerack)

##### `impl Debug for NozzleRack`

- <span id="nozzlerack-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleRack`

##### `impl PartialEq for NozzleRack`

- <span id="nozzlerack-partialeq-eq"></span>`fn eq(&self, other: &NozzleRack) -> bool` — [`NozzleRack`](#nozzlerack)

### `PrintJobConfig`

```rust
struct PrintJobConfig {
    pub job_filename: String,
    pub plate_gcode_path: String,
    pub subtask_name: String,
    pub raw_subtask_id: Option<u64>,
    pub bed_type: BedType,
    pub bed_leveling: CalibrationMode,
    pub run_flow_calibration: CalibrationMode,
    pub run_vibration_compensation: CalibrationMode,
    pub timelapse: bool,
    pub layer_inspect: bool,
    pub nozzle_offset_cali: Option<CalibrationMode>,
    pub ams: Option<AmsSource>,
    pub nozzle_routing: Option<NozzleRouting>,
    pub pa_profile_shared_by_type: Option<bool>,
    pub file_location: JobFileLocation,
    pub sliced_for: SlicedFor,
    // [REDACTED: Private Fields]
}
```

Structured configuration for submitting a print job [REF-MQTT-LIFECYCLE].

Replaces the positional parameter list on `start_print()` with named fields and sensible
defaults for calibration flags.

#### Fields

- **`job_filename`**: `String`

  Filename of the `.3mf` file (e.g. "job.3mf"), on the card unless [`file_location`](#printjobconfig) says otherwise.

- **`plate_gcode_path`**: `String`

  Sliced plate gcode path inside the `.3mf` (e.g. "Metadata/plate_1.gcode").

- **`subtask_name`**: `String`

  User-friendly label for the print queue task.
  
  [`PrintJobConfig::new`](#printjobconfig) derives it from `job_filename`; set it with
  [`subtask_name`](#printjobconfig).

- **`raw_subtask_id`**: `Option<u64>`

  The tracking identifier shared by `subtask_id`, `project_id` and `task_id`, before clamping (see `ClampedTaskId`).
  
  `None` (the default) uses the start request's own sequence id, which is fresh per
  submission. Set it with [`subtask_id`](#printjobconfig). It stays an unclamped `u64`
  until `ProjectFileRequest::from_config` converts it.

- **`bed_type`**: `BedType`

  The bed plate type sent as `bed_type`; [`BedType::Auto`](#bedtype) by default.
  
  What BambuStudio sends for a file already on the printer is the bed type of the plate
  open in its own project (`PrintJob::process`, `curr_plate->get_bed_type(true)` when
  `plate_data.is_valid` is false), not the file's, so `Auto` is the default. A caller that
  wants the file's plate type reads it from the file with
  [`ProjectRead::bed_type`](../../../ftps/project/index.md) (from
  [`PrinterClient::read_project`](../../../client/index.md#printerclient) or
  [`read_print_dialog`](../../../client/index.md#printerclient)). The file records
  it in `Metadata/model_settings.config` per plate (`bed_type`, only when the plate
  overrides) or `Metadata/project_settings.config` (`curr_bed_type`), BambuStudio
  `_add_model_config_file_to_archive` (`bbs_3mf.cpp`); [`BedType::from_slicer_name`](#bedtype) parses
  the spelling. **What the firmware does with each value is not verified on hardware.**

- **`bed_leveling`**: `CalibrationMode`

  Whether to run automatic bed leveling before the print.

- **`run_flow_calibration`**: `CalibrationMode`

  Whether to run dynamic flow calibration before the print.

- **`run_vibration_compensation`**: `CalibrationMode`

  Whether to run vibration compensation calibration before the print. Defaults to `Off`
  on every model, matching BambuStudio, which always sends `false` (see
  `reference/03_mqtt_telemetry.md`, "Default (`vibration_cali`)"). No tri-state companion
  field exists on the wire for this one, so `Auto` serializes identically to `Off` via
  `as_wire_bool()`.

- **`timelapse`**: `bool`

  Whether timelapse capture is enabled.
  
  Opt-in: `false` by default on every model, regardless of what BambuStudio does.

- **`layer_inspect`**: `bool`

  Whether to run first-layer inspection during the print.

- **`nozzle_offset_cali`**: `Option<CalibrationMode>`

  Nozzle-offset calibration before the print; `None` sends `Auto` where the model supports it.
  
  A model with one nozzle always gets `Off`, whatever is set here.

- **`ams`**: `Option<AmsSource>`

  AMS routing, set by [`with_ams`](#printjobconfig), [`with_ams_mapping2`](#printjobconfig) or [`with_ams_mapping_result`](#printjobconfig).
  
  `None` is a job with no mapping, which `start_print` refuses unless
  [`external_spool`](#printjobconfig) chose the external spool: that job is sent with
  `use_ams: false`.

- **`nozzle_routing`**: `Option<NozzleRouting>`

  Tool-changer nozzle routing, set via [`PrintJobConfig::with_nozzle_rack`](#printjobconfig) or [`PrintJobConfig::with_nozzle_mapping`](#printjobconfig).
  
  Only consulted on a model whose quirks report `has_nozzle_rack`.

- **`pa_profile_shared_by_type`**: `Option<bool>`

  BambuStudio's per-job "Nozzles and filaments of the same type share the same PA profile" switch; `None` sends nothing.
  
  Set it with [`pa_profile_sharing`](#printjobconfig), which describes the wire
  encoding and its sources.

- **`file_location`**: `JobFileLocation`

  Where the printer finds the file; [`JobFileLocation::Card`](#jobfilelocation) unless
  [`from_internal_storage`](#printjobconfig) was called.

- **`sliced_for`**: `SlicedFor`

  The printer model the file was sliced for, which
  [`start_print`](../../../client/index.md#printerclient) checks against the printer's own.
  
  [`SlicedFor::NotSupplied`](#slicedfor) until [`sliced_for`](#printjobconfig) or
  [`model_unchecked`](#printjobconfig) is called. While it is `NotSupplied`,
  `start_print` reads the file's `slice_info.config` through the port-6000 file tunnel where
  the printer serves it, over FTPS (a read of the whole file) where it doesn't, and refuses
  when the read fails. A caller can instead read a local copy with
  [`read_project`](../../../ftps/project/index.md) or override. The tunnel lookup
  is not verified on hardware (#637), nor is the FTPS read's timing (#717).

#### Implementations

- <span id="printjobconfig-new"></span>`fn new(job_filename: &str, plate_gcode_path: &str) -> Self`

  Builds a job config for a file and plate, with the defaults below.

  Bed leveling and flow calibration are on, first-layer inspection is on, **timelapse
  recording is off** (opt in with [`timelapse`](#printjobconfig)), vibration compensation is
  off, there is no AMS mapping, and nozzle-offset calibration is `Auto` on a model with more than one nozzle (the printer
  runs it only if the offsets weren't calibrated recently) and off on the others.

  For a file already on the printer, the three values a job needs besides its name and
  plate default as follows (`reference/03_mqtt_telemetry.md`, "Defaults for a file already
  on the printer"):

  - `subtask_name` is `job_filename` without a trailing `.gcode.3mf`, else without a
    trailing `.3mf`, as BambuStudio derives it. Override with
    [`subtask_name`](#printjobconfig).
  - the task id is the start request's own sequence id. Override with
    [`subtask_id`](#printjobconfig).
  - `bed_type` is [`BedType::Auto`](#bedtype). Override with [`bed_type`](#printjobconfig).

  **A config with no mapping is refused by `start_print`.** A job sliced for AMS slots and
  sent with `use_ams: false` prints from the external spool, and BambuStudio keeps Send
  disabled until a mapping is valid. Pass the mapping through
  [`with_ams_mapping_result`](#printjobconfig) (a
  [`derive_ams_mapping`](../../../client/index.md#printerclient) result),
  [`with_ams_mapping2`](#printjobconfig) or [`with_ams`](#printjobconfig), or choose
  the external spool explicitly with [`external_spool`](#printjobconfig). Read the
  plate's filaments for a derived mapping with
  [`ProjectRead::plate_filaments`](../../../ftps/project/index.md). See
  `reference/05_materials_ams.md`, "Choosing a Mapping When the User Is Not Asked".

  The job is for a file at the card root unless the location is changed:
  `start_print` refuses a folder path here; see [`JobFileLocation::Card`](#jobfilelocation).

- <span id="printjobconfig-for-file"></span>`fn for_file(file: &PrinterFile, plate_gcode_path: &str) -> Result<Self, Error>` — [`PrinterFile`](../../../client/index.md#printerfile), [`Error`](../../../error/index.md#error)

  Builds a job config for a file the printer listed, deriving where the printer finds it from the listing.

  Takes the defaults of [`new`](#printjobconfig). The file's own address decides the rest:

  - A card file listed over FTPS (a P1 or A1, or any printer without the file tunnel) is
    [`JobFileLocation::CardPath`](#jobfilelocation), with `job_filename` the listed path. It sends
    `url: "file://<card mount><path>"`, so on a P1S `/cache/x.3mf` is
    `file:///sdcard/cache/x.3mf` and `/x.3mf` is `file:///sdcard/x.3mf` (measured, #765).
    On a model whose card mount isn't known it sends `ftp://<path without its leading />`,
    which reaches only the card root, so `start_print` refuses a file in a folder there.
  - A file the file tunnel listed, on the card or internal storage, sends
    `url: "file://<listed path>"` ([`JobFileLocation::DevicePath`](#jobfilelocation), unverified on hardware);
    `job_filename` is the listed absolute path.

  `file` is the base name in both cases, as BambuStudio sends it. `start_print`'s model
  lookup finds the file by its listed address, not its name, so two files with one name in
  different folders can't be mixed up.

  # Errors

  [`Error::InvalidArgument`](../../../error/index.md#error) for a file whose url the crate can't vouch for: one whose name
  isn't a `.3mf`, a card path that isn't
  absolute, or a tunnel listing that gave no absolute `path`.

- <span id="printjobconfig-subtask-name"></span>`fn subtask_name(self, name: &str) -> Self`

  Sets the print queue task's label, replacing the one [`new`](#printjobconfig) derived from the file name.

- <span id="printjobconfig-subtask-id"></span>`fn subtask_id(self, id: u64) -> Self`

  Sets the identifier shared by the job's `subtask_id`, `project_id` and `task_id`, instead of the request's own sequence id.

  It must be fresh per submission: bambuddy mints one per start and reuses it for all three
  because the firmware continues a task whose id repeats (bambuddy #1042/#1011). Clamped to
  the 32-bit signed range when the request is built.

- <span id="printjobconfig-bed-type"></span>`fn bed_type(self, bed_type: BedType) -> Self` — [`BedType`](#bedtype)

  Sets the bed plate type the job sends; see [`bed_type`](#printjobconfig) for what the default is and why.

- <span id="printjobconfig-external-spool"></span>`fn external_spool(self) -> Self`

  Chooses to print from the external spool, with no AMS mapping (`use_ams: false`).

  The explicit opt-in [`start_print`](../../../client/index.md#printerclient) requires
  when a job has no mapping. BambuStudio on a printer without an AMS maps each filament to
  the external spool explicitly. Replaces any mapping set before it.

- <span id="printjobconfig-with-ams-mapping-result"></span>`fn with_ams_mapping_result(self, result: AmsMappingResult) -> Self` — [`AmsMappingResult`](../../../ams/auto_map/index.md#amsmappingresult)

  Takes the mapping of a [`derive_ams_mapping`](../../../client/index.md#printerclient) result and remembers which filaments it left unmatched.

  Sends what [`with_ams_mapping2`](#printjobconfig) would send for the same
  `mapping2`. [`start_print`](../../../client/index.md#printerclient) refuses the job
  while any filament is unmatched, with no override: BambuStudio's send refuses a mapping
  that doesn't place every filament on a tray the printer reports
  (`DevMappingUtil::is_valid_mapping_result`, `DeviceCore/DevMapping.cpp`). A mapping the
  user chose by hand goes through [`with_ams_mapping2`](#printjobconfig).

  Replaces any other mapping, and any [`external_spool`](#printjobconfig) choice.

- <span id="printjobconfig-require-matching-materials"></span>`fn require_matching_materials(self, filaments: PlateFilaments) -> Self` — [`PlateFilaments`](../../../ftps/project/index.md#platefilaments)

  Makes [`start_print`](../../../client/index.md#printerclient) refuse a mapping that feeds one of `filaments` from a tray that can't print it.

  `filaments` is the plate this job prints, from
  [`ProjectRead::plate_filaments`](../../../ftps/project/index.md), from
  [`read_project`](../../../ftps/project/index.md) or
  [`PrinterClient::read_project`](../../../client/index.md#printerclient); its
  [`plate`](../../../ftps/project/slice_info/index.md#platefilaments) must be the one `plate_gcode_path` names, or `start_print`
  refuses with [`Error::InvalidArgument`](../../../error/index.md#error). After its other mapping checks `start_print` runs
  [`check_ams_mapping`](../../../client/index.md#printerclient)'s comparison and
  refuses with [`Error::MappingMismatch`](../../../error/index.md#error) on a blocking finding (an unmapped filament, a tray
  the printer doesn't report, an empty tray, a tray of another material), publishing
  nothing. The warnings (an external spool of another type, one spool shared by several
  kinds of filament, a flat channel that names no single tray) are sent and come back in
  `PrintStarted::findings`.

  Without this, a mismatching mapping is sent.

- <span id="printjobconfig-sliced-for"></span>`fn sliced_for(self, printer_model_id: Option<String>) -> Self`

  Supplies the printer type id the file was sliced for, so [`start_print`](../../../client/index.md#printerclient) can refuse a file for another model.

  `Some(id)` is the file's `printer_model_id`, from
  [`ProjectRead::sliced_for`](../../../ftps/project/index.md) or
  `PrinterFile::sliced_for`. `None` says the file
  was read and records no id, which is refused like a mismatch. See [`SlicedFor`](#slicedfor).

- <span id="printjobconfig-model-unchecked"></span>`fn model_unchecked(self) -> Self`

  Sends the job even when the file was sliced for another model, or records none.

  A job that never calls [`sliced_for`](#printjobconfig) doesn't need this:
  [`start_print`](../../../client/index.md#printerclient) reads the id from the printer
  itself, through the file tunnel where the printer serves it and over FTPS on one without
  (P1 and A1 series). Call this only when that read fails and no local copy is at hand for
  [`read_project`](../../../ftps/project/index.md), or for a model you know accepts
  the file though BambuStudio doesn't list it.

  **Don't add this casually.** A file's start G-code is written for the model it was sliced
  for. An A1 file started on a P1S turned the soft endstops off and commanded X -48.2, 66 mm
  past anything the P1S's own start G-code commands, and the printer made loud grinding
  noises (#657). Use it only when the printer's own model really accepts the file.

- <span id="printjobconfig-from-internal-storage"></span>`fn from_internal_storage(self) -> Self`

  Prints `job_filename` from internal storage, where [`FileTunnelClient::upload`](../../../file_tunnel/index.md) to `emmc` put it, instead of from the card.

  Sends `url: "brtc://emmc/<job_filename>"`; see [`JobFileLocation::InternalStorage`](#jobfilelocation).

- <span id="printjobconfig-with-ams"></span>`fn with_ams(self, mapping: Vec<i32>) -> Self`

  Enables AMS and sets the flat slot-mapping array (`ams_mapping`).

  Values outside the documented flat channel space are folded to `-1` with a `log::warn!`.
  The space is `0..=15` standard AMS, `28..=36` AMS 3H, `37..=43` AMS 3P, `128..=135`
  AMS-HT, and `-1` unmapped. Firmware rejects out-of-range values (254/255 in particular)
  with a visible error (`0700_8012`/`07FF_8012`; `reference/05_materials_ams.md`, "External
  Spool Flat-Mapping Restrictions").

  A rack printer's external input `247..=253` is kept here. `from_config` keeps it only
  on a model that has that input, and sends `-1` elsewhere (#698).
  The `with_ams_mapping2`-derived path
  already sanitizes via `flat_channel_id_for_entry`; this mirrors it for the raw path
  (issue #56).

  This is a convenience, not the enforcement point: `ams` is a public field, so
  `ProjectFileRequest::from_config` re-runs the same sanitization at serialization time
  (issue #120). Bypassing this builder cannot produce an out-of-range flat channel on the
  wire.

  A flat mapping has no unit, so `start_print` can't confirm that its channels name reported
  trays. To cover every filament and its material, use
  [`require_matching_materials`](#printjobconfig), or call
  [`check_ams_mapping`](../../../client/index.md#printerclient) first; both resolve a
  flat channel to its tray where it names one.

  At most 32 entries are sent. Unmapped entries past the 32nd are cut, and `start_print`
  refuses a mapping that names a tray there.

  Replaces any mapping set by [`with_ams_mapping2`](#printjobconfig).

- <span id="printjobconfig-with-ams-mapping2"></span>`fn with_ams_mapping2(self, mapping2: Vec<AmsMapping2Entry>) -> Self` — [`AmsMapping2Entry`](../../../ams/mapping/index.md#amsmapping2entry)

  Enables AMS with structured per-nozzle sub-mappings (`ams_mapping2`); the flat array is
  derived from them.

  This is the hand-picked path, and it gets only three checks:
  [`start_print`](../../../client/index.md#printerclient) refuses a mapping with nothing
  mapped, one naming a tray the printer doesn't report, or one naming a tray past the 32nd
  entry (unmapped entries past it are cut). **An entry left
  [`UNMAPPED`](../../../ams/mapping/index.md#amsmapping2entry) is sent**: it can't be told from a filament index
  the plate doesn't use, so you are responsible for mapping every filament the plate uses,
  each to a tray of the file's material. [`require_matching_materials`](#printjobconfig)
  makes `start_print` check both, and
  [`check_ams_mapping`](../../../client/index.md#printerclient) reports them without
  sending.
  For a [`derive_ams_mapping`](../../../client/index.md#printerclient) result use
  [`with_ams_mapping_result`](#printjobconfig), which is refused while any
  filament is unmatched.

  Replaces any mapping set by [`with_ams`](#printjobconfig).

- <span id="printjobconfig-bed-leveling"></span>`fn bed_leveling(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](#calibrationmode)

  Enables or disables automatic bed leveling for this job.

- <span id="printjobconfig-flow-calibration"></span>`fn flow_calibration(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](#calibrationmode)

  Enables or disables flow calibration for this job.

  This is the printer's automatic flow dynamics (pressure advance) calibration. Whether the
  printer runs it is `Capabilities::pa_calibration_support`;
  the field is sent either way, as before that answer existed. `CalibrationMode::Auto` is
  narrower: [`PrinterClient::start_print`](../../../client/index.md#printerclient) refuses
  it unless `Capabilities::pa_calibration_auto_support`
  allows it.

  With calibration Off, each slot's manually set K-value (PA profile) applies instead; see
  [`pa_profile_sharing`](#printjobconfig) for which ones.

- <span id="printjobconfig-vibration-compensation"></span>`fn vibration_compensation(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](#calibrationmode)

  Enables or disables vibration compensation calibration for this job. No tri-state
  companion field exists on the wire for this one, so `CalibrationMode::Auto` serializes
  identically to `Off`.

- <span id="printjobconfig-timelapse"></span>`fn timelapse(self, enabled: bool) -> Self`

  Enables or disables timelapse capture for this job.

  Opt-in: off by default on every model, regardless of what BambuStudio does. Note that
  BambuStudio forces it off on a bed-slinger (A1, A1 mini, A2L) unless the printer reports
  `Capabilities::timelapse_memory_support`.
  This doesn't check.

- <span id="printjobconfig-layer-inspect"></span>`fn layer_inspect(self, enabled: bool) -> Self`

  Enables or disables first-layer inspection for this job.

- <span id="printjobconfig-with-nozzle-rack"></span>`fn with_nozzle_rack(self, slot_extruders: Vec<i32>, rack_nozzle_id: i32, model: PrinterModel) -> Result<Self, Error>` — [`PrinterModel`](../../../models/index.md#printermodel), [`Error`](../../../error/index.md#error)

  Supplies the tool-changer rack routing for this job (H2C only).

  `slot_extruders` is one extruder index per filament slot (negative = slot not printed);
  `rack_nozzle_id` is the physical ID of the live rack position, checked against `model`'s
  [`rack_nozzle_ids`](../../../quirks/index.md#modelquirks). See
  [`resolve_rack_nozzle_mapping`](#resolve-rack-nozzle-mapping) for how they combine and when the resulting
  `nozzle_mapping` is deliberately omitted. Ignored entirely on non-rack models, where
  `rack_nozzle_id` is not checked.

  # Errors

  - [`Error::InvalidArgument`](../../../error/index.md#error) when `model` has a rack and `rack_nozzle_id` is outside its
    dock ids, rather than silently sending no mapping.
  - [`Error::InvalidArgument`](../../../error/index.md#error) on a rack with no fixed hotend (H3C, P3C), where each hotend
    feeds its own slots and one rack nozzle can't route the job: see
    [`resolve_rack_nozzle_mapping`](#resolve-rack-nozzle-mapping). Ask the printer instead with
    [`PrinterClient::get_auto_nozzle_mapping`](../../../client/index.md#printerclient)
    and pass the reply to [`with_nozzle_mapping`](#printjobconfig).

  Replaces any mapping set by [`with_nozzle_mapping`](#printjobconfig).

- <span id="printjobconfig-with-nozzle-mapping"></span>`fn with_nozzle_mapping(self, mapping: Vec<i32>) -> Self`

  Supplies the `nozzle_mapping` the printer's firmware chose, from [`PrinterClient::get_auto_nozzle_mapping`](../../../client/index.md#printerclient).

  `mapping` is the reply's `mapping`, one nozzle position per filament index, and is sent
  as it is. Only the first 32 entries are kept, BambuStudio's `MAX_PHYSICAL_FILAMENT_COUNT`
  cap in `SelectMachineDialog::on_send_print`. It is sent only to a model with a nozzle rack
  ([`has_nozzle_rack`](../../../quirks/index.md#modelquirks)), and an empty one sends
  none, which leaves the choice to the firmware.

  Single-source (BambuStudio) and unverified on hardware.

  Replaces any routing set by [`with_nozzle_rack`](#printjobconfig).

- <span id="printjobconfig-pa-profile-sharing"></span>`fn pa_profile_sharing(self, shared_by_type: bool) -> Self`

  Sets BambuStudio's per-job PA profile switch, sent as `extrude_cali_manual_mode`.

  It decides which manually set K-values apply when flow dynamics calibration is Off
  (Bambu Lab wiki, *Flow Dynamics Calibration*, the H2C section):

  * `true` (the switch on, BambuStudio's default): a slot's K-value applies when the slot's
    filament *type* and the bound nozzle *type* match its PA profile.
  * `false`: only when the filament and nozzle are exactly the ones in the profile.

  The wiki introduces it for the H2C's multi-nozzle rack, where the nozzle a slot prints
  with isn't known when its profile is chosen. BambuStudio's Send dialog labels it
  "Nozzles and filaments of the same type share the same PA profile", sends `0` when on and
  `1` when off (`SelectMachineDialog`, `m_pa_value_switch`), and shows it only when flow
  dynamics calibration is off and the printer reports `fun2` bit 3.

  The key is `extrude_cali_manual_mode`: BambuStudio puts it under that name in a `print`
  command (`DevNozzleMappingCtrl::CtrlGetAutoNozzleMappingV0`) and bambuddy sends it in
  every `project_file` as a constant `0` (`bambu_mqtt.py`). BambuStudio's own
  `project_file` is assembled by its closed-source plugin, so its name there is inferred.

  [`PrinterClient::start_print`](../../../client/index.md#printerclient) refuses a job
  that sets this unless
  `pa_mode_support` allows it.

- <span id="printjobconfig-nozzle-offset-calibration"></span>`fn nozzle_offset_calibration(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](#calibrationmode)

  Overrides the model's default nozzle-offset-calibration behavior for this job.

  An H3C refuses a job that uses several hotends when this is `Off` (HMS `0502-4014`,
  `reference/03_mqtt_telemetry.md`, "Nozzle Offset Calibration Flag").

#### Trait Implementations

##### `impl Clone for PrintJobConfig`

- <span id="printjobconfig-clone"></span>`fn clone(&self) -> PrintJobConfig` — [`PrintJobConfig`](#printjobconfig)

##### `impl Debug for PrintJobConfig`

- <span id="printjobconfig-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `ProjectFilePayload`

```rust
struct ProjectFilePayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub param: String,
    pub subtask_name: String,
    pub subtask_id: String,
    pub flow_cali: bool,
    pub profile_id: &'static str,
    pub project_id: String,
    pub task_id: String,
    pub file: String,
    pub url: String,
    pub timelapse: bool,
    pub bed_type: String,
    pub bed_leveling: bool,
    pub auto_bed_leveling: i32,
    pub extrude_cali_flag: i32,
    pub nozzle_offset_cali: i32,
    pub vibration_cali: bool,
    pub nozzle_mapping: Option<Vec<i32>>,
    pub layer_inspect: bool,
    pub use_ams: bool,
    pub ams_mapping: AmsMappingTable,
    pub ams_mapping2: Option<Vec<crate::ams::mapping::AmsMapping2Entry>>,
    pub extrude_cali_manual_mode: Option<i32>,
}
```

Payload layout to submit and execute a physical `.3mf` print from MicroSD card storage.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"project_file"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`param`**: `String`

  Target file path of the internal sliced plate payload (e.g. "Metadata/plate_1.gcode").

- **`subtask_name`**: `String`

  User-friendly label associated with the print queue task.

- **`subtask_id`**: `String`

  Unique 32-bit tracking identifier (Clamped to prevent overflow lockups).

- **`flow_cali`**: `bool`

  Dynamic flow (pressure advance) calibration flag, duplicating `extrude_cali_flag` under
  its own key. bambuddy cites a real production incident (#1478) where a
  consumer relying on the wrong one of these two calibration flags silently skipped
  calibration — both are sent so no observer can pick the wrong field.

- **`profile_id`**: `&'static str`

  Slicer preset profile ID. Always `"0"` — confirmed against bambuddy and pybambu, both
  of which hardcode this value; no observed non-zero case.

- **`project_id`**: `String`

  Per-submission project tracking ID. Set equal to `subtask_id` — bambuddy's
  `send_start_print_command` (`bambu_mqtt.py`) mints one fresh ID per
  submission and reuses it for `subtask_id`/`project_id`/`task_id` alike; bambino's
  `subtask_id` already carries the same "fresh per submission" contract via its own doc
  comment, so reusing it here satisfies the same invariant bambuddy's fix relies on
  (avoiding the task-continuation firmware bug, #1042/#1011) without inventing a second
  ID-minting mechanism.

- **`task_id`**: `String`

  Per-submission task tracking ID. See `project_id`'s doc comment — same value, same
  reasoning.

- **`file`**: `String`

  The job's `.3mf` file name (e.g., "job.3mf"); `url` says where it is stored.

- **`url`**: `String`

  Where the printer finds the file: `ftp://<name>` at the card root, `file://<path>` at a path, or `brtc://emmc/<name>` on internal storage ([`JobFileLocation`](#jobfilelocation)) [REF-MQTT-LIFECYCLE].

- **`timelapse`**: `bool`

  Whether timelapse capture is enabled for this job.

- **`bed_type`**: `String`

  Bed plate type used for the print; see [`PrintJobConfig::bed_type`](#printjobconfig) for the values.

- **`bed_leveling`**: `bool`

  Whether to run automatic bed leveling before the print. `true` only for `CalibrationMode::On`
  — `Auto` is carried by the companion `auto_bed_leveling` int, not by setting this `true`.

- **`auto_bed_leveling`**: `i32`

  Tri-state companion to `bed_leveling`: `0`=off, `1`=on, `2`=auto (skip if leveled recently).
  bed_leveling itself must stay a strict JSON bool on every model — real captures showed
  integer-encoding it disrupts flow calibration on H2S (see reference/03_mqtt_telemetry.md);
  this separate int field is how BambuStudio expresses Auto instead
  (`bambu_networking.hpp`'s `auto_bed_leveling` member, confirmed against bambuddy's wire capture).

- **`extrude_cali_flag`**: `i32`

  Controls dynamic flow calibration: `0`=off, `1`=on, `2`=auto (skip if calibrated recently).

- **`nozzle_offset_cali`**: `i32`

  Active nozzle offset verification flag (Used primarily on IDEX and tool-changers):
  `0`=off, `1`=on, `2`=auto (skip if calibrated recently).

- **`vibration_cali`**: `bool`

  Whether vibration compensation calibration ran as part of this job.

- **`nozzle_mapping`**: `Option<Vec<i32>>`

  Physical nozzle ID per filament slot on tool-changer models, `-1` for unprinted slots.
  
  Omitted from the wire entirely when `None`, which is the case for every non-rack model and
  for a rack model whose routing could not be resolved with confidence — firmware then picks
  the nozzle itself. See [`resolve_rack_nozzle_mapping`](#resolve-rack-nozzle-mapping) for why omission beats guessing.

- **`layer_inspect`**: `bool`

  Whether layer inspection (first-layer scan) ran as part of this job.

- **`use_ams`**: `bool`

  Triggers physical AMS multiplexer material routing. Must strictly be serialized as a boolean.

- **`ams_mapping`**: `AmsMappingTable`

  Polymorphic representation enforcing empty strings on external spools vs integer arrays on standard channels.

- **`ams_mapping2`**: `Option<Vec<crate::ams::mapping::AmsMapping2Entry>>`

  Structured sub-mappings for advanced material and multi-AMS routing.

- **`extrude_cali_manual_mode`**: `Option<i32>`

  PA profile switch: `0` = same-type nozzles and filaments share one PA profile, `1` = they don't.
  
  Omitted unless [`PrintJobConfig::pa_profile_sharing`](#printjobconfig) set it.

#### Trait Implementations

##### `impl Clone for ProjectFilePayload`

- <span id="projectfilepayload-clone"></span>`fn clone(&self) -> ProjectFilePayload` — [`ProjectFilePayload`](#projectfilepayload)

##### `impl Debug for ProjectFilePayload`

- <span id="projectfilepayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for ProjectFilePayload`

- <span id="projectfilepayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsMappingTable`

```rust
enum AmsMappingTable {
    Inactive,
    Active(Vec<i32>),
}
```

Represents the conditional, polymorphic typing needed for the `ams_mapping` key [REF-MQTT-LIFECYCLE].

**The Polymorphic Mapping Rule:**
* When `use_ams` is `false` (external spool mode), the key must serialize to an empty string `""`.
* When `use_ams` is `true` (AMS active mode), the key must serialize as an integer array (e.g. `[0, -1, 1]`).

#### Variants

- **`Inactive`**

  External-spool mode: serializes to an empty string.

- **`Active`**

  AMS active mode: serializes to an integer slot-mapping array.

#### Trait Implementations

##### `impl Clone for AmsMappingTable`

- <span id="amsmappingtable-clone"></span>`fn clone(&self) -> AmsMappingTable` — [`AmsMappingTable`](#amsmappingtable)

##### `impl Debug for AmsMappingTable`

- <span id="amsmappingtable-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsMappingTable`

##### `impl PartialEq for AmsMappingTable`

- <span id="amsmappingtable-partialeq-eq"></span>`fn eq(&self, other: &AmsMappingTable) -> bool` — [`AmsMappingTable`](#amsmappingtable)

##### `impl Serialize for AmsMappingTable`

- <span id="amsmappingtable-serialize"></span>`fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<<S as >::Ok, <S as >::Error>`

### `AmsSource`

```rust
enum AmsSource {
    Flat(Vec<i32>),
    Structured(Vec<crate::ams::mapping::AmsMapping2Entry>),
}
```

Where a print job's AMS routing comes from: one mapping form or the other, never both.

#### Variants

- **`Flat`**

  A flat `ams_mapping` channel array (one entry per project filament, `-1` = unmapped).
  No `ams_mapping2` is sent.

- **`Structured`**

  Structured `ams_mapping2` entries. The flat array is derived from them, so the two
  wire arrays always agree index for index [REF-AMS-MAP].

#### Trait Implementations

##### `impl Clone for AmsSource`

- <span id="amssource-clone"></span>`fn clone(&self) -> AmsSource` — [`AmsSource`](#amssource)

##### `impl Debug for AmsSource`

- <span id="amssource-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsSource`

##### `impl PartialEq for AmsSource`

- <span id="amssource-partialeq-eq"></span>`fn eq(&self, other: &AmsSource) -> bool` — [`AmsSource`](#amssource)

### `BedType`

```rust
enum BedType {
    Auto,
    CoolPlate,
    EngineeringPlate,
    HighTempPlate,
    TexturedPeiPlate,
    SupertackPlate,
    Effect3dPlate,
}
```

The bed plate type a job sends as `bed_type`.

The wire strings are BambuStudio's `bed_type_to_gcode_string` (`libslic3r/PrintConfig.hpp`).
[`Auto`](#bedtype) is what bambuddy's `start_print` and ha-bambulab's `PRINT_PROJECT_FILE`
(`pybambu/commands.py`) send to every model. What the firmware does with each value is not
verified on hardware.

#### Variants

- **`Auto`**

  `"auto"`: the printer uses the plate it has.

- **`CoolPlate`**

  `"cool_plate"`.

- **`EngineeringPlate`**

  `"eng_plate"`.

- **`HighTempPlate`**

  `"hot_plate"`, the smooth PEI plate.

- **`TexturedPeiPlate`**

  `"textured_plate"`.

- **`SupertackPlate`**

  `"supertack_plate"`.

- **`Effect3dPlate`**

  `"3d_effect_plate"`.

#### Implementations

- <span id="bedtype-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The string the `project_file` command carries as `bed_type`.

- <span id="bedtype-from-slicer-name"></span>`fn from_slicer_name(name: &str) -> Option<Self>`

  Parses the slicer's config spelling of a bed type, as a `.3mf` records it.

  The names are BambuStudio's `s_keys_map_BedType` (`PrintConfig.cpp`): `"Cool Plate"`,
  `"Engineering Plate"`, `"High Temp Plate"`, `"Textured PEI Plate"`,
  `"Supertack Plate"` and `"3D Effect Plate"`. `"Default Plate"` and any other name is
  `None`.

#### Trait Implementations

##### `impl Clone for BedType`

- <span id="bedtype-clone"></span>`fn clone(&self) -> BedType` — [`BedType`](#bedtype)

##### `impl Copy for BedType`

##### `impl Debug for BedType`

- <span id="bedtype-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for BedType`

- <span id="bedtype-default"></span>`fn default() -> BedType` — [`BedType`](#bedtype)

##### `impl Eq for BedType`

##### `impl Hash for BedType`

- <span id="bedtype-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for BedType`

- <span id="bedtype-partialeq-eq"></span>`fn eq(&self, other: &BedType) -> bool` — [`BedType`](#bedtype)

### `CalibrationMode`

```rust
enum CalibrationMode {
    Off,
    On,
    Auto,
}
```

Tri-state calibration setting: force every print, skip entirely, or let the firmware decide
based on whether the relevant calibration ran recently [REF-MQTT-LIFECYCLE].

Mirrors BambuStudio's own `getValueInt()` encoding for these fields (confirmed in
`bambu_networking.hpp`'s `auto_bed_leveling` member and `SelectMachine.cpp`'s
`ops_auto`-driven checkboxes): `Off` = 0, `On` = 1, `Auto` = 2 (skip if not needed recently).

#### Variants

- **`Off`**

  Never run this calibration.

- **`On`**

  Always run this calibration.

- **`Auto`**

  Let the firmware run it only if it wasn't done recently.

#### Trait Implementations

##### `impl Clone for CalibrationMode`

- <span id="calibrationmode-clone"></span>`fn clone(&self) -> CalibrationMode` — [`CalibrationMode`](#calibrationmode)

##### `impl Copy for CalibrationMode`

##### `impl Debug for CalibrationMode`

- <span id="calibrationmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for CalibrationMode`

- <span id="calibrationmode-default"></span>`fn default() -> CalibrationMode` — [`CalibrationMode`](#calibrationmode)

##### `impl Eq for CalibrationMode`

##### `impl PartialEq for CalibrationMode`

- <span id="calibrationmode-partialeq-eq"></span>`fn eq(&self, other: &CalibrationMode) -> bool` — [`CalibrationMode`](#calibrationmode)

### `JobFileLocation`

```rust
enum JobFileLocation {
    Card,
    InternalStorage,
    DevicePath(crate::client::StorageKind),
    CardPath,
}
```

Where the printer finds a job's `.3mf`, which decides the start command's `url` [REF-MQTT-LIFECYCLE].

#### Variants

- **`Card`**

  At the root of the SD card or USB stick, uploaded over FTPS: `ftp://<name>`.
  
  `start_print` refuses a name in a folder. [`PrintJobConfig::for_file`](#printjobconfig) starts a folder
  file listed through the file tunnel, or over FTPS on a model whose card mount is known.

- **`InternalStorage`**

  On internal storage, uploaded through the port-6000 file tunnel to `emmc`: `brtc://emmc/<name>`.
  
  The URL Bambu's own plugin sends after a tunnel upload to internal storage
  (open-bamboo-networking capture on a P2S), and the dispatch URL bambuddy records for H2,
  P2S and X2D jobs sent there (`print_storage.py`). Not yet sent by bambino to a printer.

- **`DevicePath`**

  A file the printer's file system listed through the file tunnel, on the given storage: `file://<absolute path>`.
  
  [`PrintJobConfig::for_file`](#printjobconfig) sets it, and `job_filename` then holds the listed absolute
  path (`/media/usb0/x.3mf`, `/userdata/model/history/x.gcode.3mf`), so the url is
  `file:///media/usb0/x.3mf`. BambuStudio's "Print" on a file in the device file system
  (`MediaFilePanel.cpp`, an `F_MODEL` file) strips the leading `/` from the listed path and
  runs `SelectMachineDialog` as `from_sdcard_view`; the network plugin rebuilds the url as
  `file://` + `/` + that path (open-bamboo-networking `print_job_naming.cpp`
  `build_file_url`, used by `Agent::run_sdcard_print_job`). That project's
  `research/08.08-print-abi.md`, "URL schemes for model location", records
  `file:///media/usb0/cache/<name>` captured on a secured X2D ("open exactly that file,
  typical for Print from Device"), and bambuddy's `_capture_report_project_file`
  (`bambu_mqtt.py`) saw an H2S screen start echo `file:///userdata/model/history/<name>.gcode.3mf`.
  **Unverified on bambino's own hardware: no printer with the file tunnel was available.**
  The storage decides which tunnel label `start_print`'s model lookup lists.

- **`CardPath`**

  A card file at the absolute path an FTPS listing gave (`/cache/x.3mf`): `file://<card mount><path>`.
  
  [`PrintJobConfig::for_file`](#printjobconfig) sets it for a file listed over FTPS, with `job_filename` the
  listed path. The card's mount point is the model's
  [`card_mount_path`](../../../quirks/index.md#modelquirks), so on a P1S the url is
  `file:///sdcard/cache/x.3mf`. Measured on a P1S (`01.10.00.00`, #765): that form starts
  a file in `/cache` and one at the root, while `ftp://cache/x.3mf` and `ftp:///cache/x.3mf`
  raise `0500_4003` or `0500_C010` seconds after a `success` ack, because `ftp://` reaches
  only the card root. On a model without a known mount the url falls back to
  `ftp://<path>`, which is right only for a root file, so
  [`start_print`](../../../client/index.md#printerclient) refuses a file in a folder there.

#### Trait Implementations

##### `impl Clone for JobFileLocation`

- <span id="jobfilelocation-clone"></span>`fn clone(&self) -> JobFileLocation` — [`JobFileLocation`](#jobfilelocation)

##### `impl Copy for JobFileLocation`

##### `impl Debug for JobFileLocation`

- <span id="jobfilelocation-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for JobFileLocation`

- <span id="jobfilelocation-default"></span>`fn default() -> JobFileLocation` — [`JobFileLocation`](#jobfilelocation)

##### `impl Eq for JobFileLocation`

##### `impl PartialEq for JobFileLocation`

- <span id="jobfilelocation-partialeq-eq"></span>`fn eq(&self, other: &JobFileLocation) -> bool` — [`JobFileLocation`](#jobfilelocation)

### `NozzleRouting`

```rust
enum NozzleRouting {
    Rack(NozzleRack),
    Firmware(Vec<i32>),
}
```

How a print job's `nozzle_mapping` is chosen: the H2C's rack routing, or what the printer's firmware returned.

Set by [`PrintJobConfig::with_nozzle_rack`](#printjobconfig) or [`PrintJobConfig::with_nozzle_mapping`](#printjobconfig); the
last of the two called wins.

#### Variants

- **`Rack`**

  The H2C's rack routing, resolved by [`resolve_rack_nozzle_mapping`](#resolve-rack-nozzle-mapping).

- **`Firmware`**

  A `mapping` the firmware returned for `get_auto_nozzle_mapping`, sent as `nozzle_mapping`
  as it is, on a model with a nozzle rack.
  
  From [`PrinterClient::get_auto_nozzle_mapping`](../../../client/index.md#printerclient).

#### Trait Implementations

##### `impl Clone for NozzleRouting`

- <span id="nozzlerouting-clone"></span>`fn clone(&self) -> NozzleRouting` — [`NozzleRouting`](#nozzlerouting)

##### `impl Debug for NozzleRouting`

- <span id="nozzlerouting-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleRouting`

##### `impl PartialEq for NozzleRouting`

- <span id="nozzlerouting-partialeq-eq"></span>`fn eq(&self, other: &NozzleRouting) -> bool` — [`NozzleRouting`](#nozzlerouting)

### `SlicedFor`

```rust
enum SlicedFor {
    NotSupplied,
    Model(Option<String>),
    Unchecked,
}
```

Which printer model a job's `.3mf` was sliced for, as [`PrinterClient::start_print`](../../../client/index.md#printerclient) checks it.

A slicer writes the printer type id into the file (`printer_model_id` in
`Metadata/slice_info.config`), and a file sliced for another model carries that model's start
G-code. An A1 file started on a P1S commanded X -48.2 with the soft endstops off, where the
P1S's own start G-code never goes below X 18, and the printer made loud grinding noises
(#657; the carriage hitting the frame is inferred, not observed). BambuStudio blocks that
send (`SelectMachineDialog::is_blocking_printing`,
`SelectMachine.cpp`), for a fresh slice and for a file already on the printer, whose plate
`printer_model_id` it fetches through the file tunnel; bambino refuses where Studio blocks.

Read the id with [`ProjectRead::sliced_for`](../../../ftps/project/index.md)
from [`read_project`](../../../ftps/project/index.md), or take
`PrinterFile::sliced_for` from
[`PrinterClient::upload_file`](../../../client/index.md#printerclient), and pass it to
[`PrintJobConfig::sliced_for`](#printjobconfig).

#### Variants

- **`NotSupplied`**

  The caller gave no model for the file, so [`start_print`](../../../client/index.md#printerclient)
  looks it up on the printer. The default.
  
  BambuStudio checks a file already on the printer by fetching its `slice_info.config`
  through the file tunnel, and `start_print` does the same on a printer that serves the
  tunnel (needs `.with_file_tunnel()`): it lists the models on the file's storage, finds
  `job_filename`, and reads that member. A printer without the tunnel (P1 and A1 series)
  streams the card file over FTPS instead: the model named at the front of the file
  answers when a supported model carries that name, and otherwise, since FTPS has no
  `REST`, the file is read until `slice_info.config` has passed, about a full download. Any failure of either read is refused with [`Error::ModelMismatch`](../../../error/index.md#error), and
  the caller then supplies the id or overrides with [`PrintJobConfig::model_unchecked`](#printjobconfig).
  Supplying the id skips the read. **The tunnel lookup is not verified on hardware
  (#637), nor is the FTPS read's timing (#717).**

- **`Model`**

  The file's own `printer_model_id`, or `None` for a sliced file that records none.
  
  `Some(id)` is refused unless the printer's model accepts it
  ([`ModelQuirks::accepts_sliced_for`](../../../quirks/index.md#modelquirks)),
  and `None` is refused outright: a file that doesn't say what it was sliced for can't be
  told from a mismatched one.

- **`Unchecked`**

  The caller overrode the check, so the job is sent with a `log::warn!`.
  
  See [`PrintJobConfig::model_unchecked`](#printjobconfig) before using it.

#### Trait Implementations

##### `impl Clone for SlicedFor`

- <span id="slicedfor-clone"></span>`fn clone(&self) -> SlicedFor` — [`SlicedFor`](#slicedfor)

##### `impl Debug for SlicedFor`

- <span id="slicedfor-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for SlicedFor`

- <span id="slicedfor-default"></span>`fn default() -> SlicedFor` — [`SlicedFor`](#slicedfor)

##### `impl Eq for SlicedFor`

##### `impl PartialEq for SlicedFor`

- <span id="slicedfor-partialeq-eq"></span>`fn eq(&self, other: &SlicedFor) -> bool` — [`SlicedFor`](#slicedfor)

### `AutoNozzleMappingRequest`

```rust
type AutoNozzleMappingRequest = super::Print<AutoNozzleMappingPayload>;
```

Asks the printer's firmware which nozzle each filament should use [REF-MQTT-LIFECYCLE].

Single-source (BambuStudio) and unverified on hardware: no reply was ever captured. In
`ACK_CORRELATED_COMMANDS` on BambuStudio's reply matching alone. The reply is the answer:
decode it with [`AutoNozzleMappingReply::from_reply`](#autonozzlemappingreply), not the event's outcome.
[`PrinterClient::get_auto_nozzle_mapping`](../../../client/index.md#printerclient)
matches it by `sequence_id`.

### `ProjectFileRequest`

```rust
type ProjectFileRequest = super::Print<ProjectFilePayload>;
```

Submits a `.3mf` print job from the SD card for execution.


---

## Functions

### `resolve_rack_nozzle_mapping`

```rust
fn resolve_rack_nozzle_mapping(slot_extruders: &[i32], rack_nozzle_id: i32, layout: crate::quirks::NozzleLayout) -> Option<Vec<i32>>
```

**Types:** [`NozzleLayout`](../../../quirks/index.md#nozzlelayout)

Translates a per-slot extruder mapping into an H2C `nozzle_mapping` of physical nozzle IDs.

`slot_extruders` holds one extruder index per filament slot, with any negative value meaning
"this slot is not printed". `rack_nozzle_id` is the physical ID of the rack position the
printer currently reports as live, which only the caller can know — the mounted hotend can
change between slicing and dispatch.

Returns a 32-slot vector of physical IDs (the fixed wire length), or `None` when it cannot
be resolved with confidence. **`None` means "omit the field entirely" and is the deliberate
failure mode, not an error path.** Omitting it returns the firmware to its own nozzle pick,
which is merely suboptimal; a *wrong* physical ID makes the printer level with one nozzle and
print with another millimetres off the bed. Upstream reached that failure twice, so this
declines rather than guesses when any of the following holds:

- the slot list is empty, or longer than the wire format carries;
- `layout` is not a [`NozzleLayout::Rack`](../../../quirks/index.md#nozzlelayout) with a fixed hotend (the H2C), or `rack_nozzle_id`
  is outside its dock ids. A rack with no fixed hotend (H3C, P3C) binds each hotend to its own
  slots, so one caller-given rack nozzle can't route its filaments. BambuStudio sends those
  printers only the mapping their firmware returns for `get_auto_nozzle_mapping`
  (`DevNozzleMappingCtrl`, `DeviceCore/DevMappingNozzle.cpp`), and no mapping when it has none
  (`SelectMachineDialog::on_send_print`). bambino's equivalent is
  [`PrinterClient::get_auto_nozzle_mapping`](../../../client/index.md#printerclient)
  with [`PrintJobConfig::with_nozzle_mapping`](#printjobconfig);
- no slot actually needs the rack — BambuStudio omits `nozzle_mapping` for a fixed-hotend-only
  plate, so this matches rather than naming a nozzle it need not name;
- a slot names a carriage an H2C does not have, meaning the file was mapped for another
  machine and forwarding the value raw would name a physical nozzle by a foreign index.

# The two namespaces

Extruder indices and physical nozzle IDs overlap numerically and mean different things. On an
H2C the *fixed* hotend is extruder index `1` and physical ID `1`; the *rack* is extruder index
`0` and physical IDs `16..=21`. Passing an index where an ID belongs is the entire bug class
this function exists to prevent.

`layout` is the model's [`NozzleLayout`](../../../quirks/index.md#nozzlelayout), which sets the dock range
([`NozzleLayout::rack_nozzle_ids`]: `16..=21` on an H2C).

**Unverified on hardware here** — no H2C is available. Every value above is taken from
bambuddy's hardware-measured constants; see `reference/03_mqtt_telemetry.md` for the
measurements and the two corrections upstream made to them.

