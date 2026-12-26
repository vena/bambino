*[bambino](../../index.md) / [mqtt](../index.md) / [commands](index.md)*

---

# Module `commands`

# MQTT Command Payloads & Serialization Builders

Provides the concrete data structures and serialization wrappers required to control
physical Bambu Lab printers over MQTTS Port 8883 [REF-MQTT-LIFECYCLE].

Handles complex polymorphic rules such as the string-vs-array mapping schemas for the
`ams_mapping` parameter, and enforces safety bounds on task identities.

## Architectural Alignment
* **Polymorphic Mapping Rules [REF-MQTT-LIFECYCLE]:** Handles conditional typing for
  material mappings, where inactive AMS sessions must present as empty strings while active
  sessions require integer arrays.
* **Task-ID Overflow Prevention [REF-MQTT-ENV]:** Clamps all generated sequence identifiers
  to 32-bit signed integer limits to prevent memory allocation overflows on hardware boards.

## Contents

- [Modules](#modules)
  - [`ams`](ams/index.md)
  - [`camera`](#camera)
  - [`control`](control/index.md)
  - [`gcode`](gcode/index.md)
  - [`hardware`](hardware/index.md)
  - [`print_job`](print_job/index.md)
  - [`rack`](rack/index.md)
  - [`status`](status/index.md)
- [Types](#types)
  - [`Camera`](#camera)
  - [`ClampedTaskId`](#clampedtaskid)
  - [`Info`](#info)
  - [`Print`](#print)
  - [`Pushing`](#pushing)
  - [`System`](#system)
  - [`Xcam`](#xcam)
- [Functions](#functions)
- [Constants](#constants)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`ams`](ams/index.md) | mod | AMS-related MQTT command payloads (filament change, drying, RFID scan, settings). |
| [`camera`](#camera) | mod | Multi-camera commands, published under the `camera` envelope rather than `print`. |
| [`control`](control/index.md) | mod | Print lifecycle commands (pause, resume, stop, speed, skip objects, calibration). |
| [`gcode`](gcode/index.md) | mod | G-code dispatch command payload. |
| [`hardware`](hardware/index.md) | mod | Hardware control commands (LEDs, fans, airduct mode, buzzer, `print_option` settings). |
| [`print_job`](print_job/index.md) | mod | Print job dispatch (file selection, AMS material mapping, plate/timelapse config). |
| [`rack`](rack/index.md) | mod | Hotend rack control commands (`nozzle_exchange`, `nozzle_holder_ctrl`, `nozzle_info_confirm`, `holder_nozzle_refresh`). |
| [`status`](status/index.md) | mod | Status query commands (pushall, get_version, get_access_code). |
| [`Camera`](#camera) | struct | The `camera` namespace envelope a command payload is published in. |
| [`ClampedTaskId`](#clampedtaskid) | struct | A task or sequence id already reduced into the range firmware accepts (below `i32::MAX`). |
| [`Info`](#info) | struct | The `info` namespace envelope a command payload is published in. |
| [`Print`](#print) | struct | The `print` namespace envelope a command payload is published in. |
| [`Pushing`](#pushing) | struct | The `pushing` namespace envelope a command payload is published in. |
| [`System`](#system) | struct | The `system` namespace envelope a command payload is published in. |
| [`Xcam`](#xcam) | struct | The `xcam` namespace envelope a command payload is published in. |

## Modules

- [`ams`](ams/index.md) — AMS-related MQTT command payloads (filament change, drying, RFID scan, settings).
- [`camera`](camera/index.md) — Multi-camera commands, published under the `camera` envelope rather than `print`.
- [`control`](control/index.md) — Print lifecycle commands (pause, resume, stop, speed, skip objects, calibration).
- [`gcode`](gcode/index.md) — G-code dispatch command payload.
- [`hardware`](hardware/index.md) — Hardware control commands (LEDs, fans, airduct mode, buzzer, `print_option` settings).
- [`print_job`](print_job/index.md) — Print job dispatch (file selection, AMS material mapping, plate/timelapse config).
- [`rack`](rack/index.md) — Hotend rack control commands (`nozzle_exchange`, `nozzle_holder_ctrl`, `nozzle_info_confirm`,
- [`status`](status/index.md) — Status query commands (pushall, get_version, get_access_code).


---

## Types

### `ChangeTemps`

```rust
struct ChangeTemps {
    pub current: i32,
    pub target: i32,
}
```

The nozzle temperatures an `ams_change_filament` carries, °C; `-1` lets the firmware decide.

#### Fields

- **`current`**: `i32`

  Current nozzle temperature (`curr_temp`).

- **`target`**: `i32`

  Target nozzle temperature (`tar_temp`).

#### Implementations

- <span id="changetemps-const-firmware"></span>`const FIRMWARE: Self`

#### Trait Implementations

##### `impl Clone for ChangeTemps`

- <span id="changetemps-clone"></span>`fn clone(&self) -> ChangeTemps` — [`ChangeTemps`](ams/index.md#changetemps)

##### `impl Copy for ChangeTemps`

##### `impl Debug for ChangeTemps`

- <span id="changetemps-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for ChangeTemps`

##### `impl Hash for ChangeTemps`

- <span id="changetemps-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for ChangeTemps`

- <span id="changetemps-partialeq-eq"></span>`fn eq(&self, other: &ChangeTemps) -> bool` — [`ChangeTemps`](ams/index.md#changetemps)

### `DryingParams`

```rust
struct DryingParams {
    pub filament: String,
    pub temp: u32,
    pub duration_hours: u32,
    pub humidity: u32,
    pub rotate_tray: bool,
    pub cooling_temp: u32,
    pub close_power_conflict: bool,
    pub zone_id: u8,
}
```

Everything a drying-cycle start carries besides the unit and the mode.

`Default` is the all-zero/empty set BambuStudio sends to stop a cycle; a start needs at
least `temp` and `duration_hours`.

#### Fields

- **`filament`**: `String`

  Filament material type being dried (e.g. "PA-CF").

- **`temp`**: `u32`

  Drying temperature (°C).

- **`duration_hours`**: `u32`

  Drying duration in whole hours.

- **`humidity`**: `u32`

  Target humidity (0 = firmware default / no target).

- **`rotate_tray`**: `bool`

  Whether to periodically rotate the tray during drying.

- **`cooling_temp`**: `u32`

  Cooling temperature applied after the cycle; BambuStudio sends the filament's
  softening temperature here.

- **`close_power_conflict`**: `bool`

  Whether to override the AMS unit's power-conflict interlock.

- **`zone_id`**: `u8`

  The zone to dry on a unit with several (the AMS 3H); `0` otherwise, as BambuStudio sends.

#### Trait Implementations

##### `impl Clone for DryingParams`

- <span id="dryingparams-clone"></span>`fn clone(&self) -> DryingParams` — [`DryingParams`](ams/index.md#dryingparams)

##### `impl Debug for DryingParams`

- <span id="dryingparams-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for DryingParams`

- <span id="dryingparams-default"></span>`fn default() -> DryingParams` — [`DryingParams`](ams/index.md#dryingparams)

##### `impl Eq for DryingParams`

##### `impl PartialEq for DryingParams`

- <span id="dryingparams-partialeq-eq"></span>`fn eq(&self, other: &DryingParams) -> bool` — [`DryingParams`](ams/index.md#dryingparams)

### `FilamentSpec<'a>`

```rust
struct FilamentSpec<'a> {
    pub preset: &'a str,
    pub material: &'a str,
    pub nozzle_temp_min: u32,
    pub nozzle_temp_max: u32,
}
```

The description an `ams_filament_setting` can't do without.

Required by [`AmsFilamentSettingRequest::new`]: sending the command without them writes an
empty material with a 0–0 °C nozzle window to the tray, and the printer acks it as success.

#### Fields

- **`preset`**: `&'a str`

  **Short-format** filament preset code, e.g. `"GFA01"` — see
  [`AmsFilamentSettingPayload::tray_info_idx`](ams/index.md#amsfilamentsettingpayload).

- **`material`**: `&'a str`

  Material type, e.g. `"PLA"`.

- **`nozzle_temp_min`**: `u32`

  Minimum safe nozzle temperature, °C.

- **`nozzle_temp_max`**: `u32`

  Maximum safe nozzle temperature, °C.

#### Trait Implementations

##### `impl Clone for FilamentSpec<'a>`

- <span id="filamentspec-clone"></span>`fn clone(&self) -> FilamentSpec<'a>` — [`FilamentSpec`](ams/index.md#filamentspec)

##### `impl Copy for FilamentSpec<'a>`

##### `impl Debug for FilamentSpec<'a>`

- <span id="filamentspec-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FilamentSpec<'a>`

##### `impl PartialEq for FilamentSpec<'a>`

- <span id="filamentspec-partialeq-eq"></span>`fn eq(&self, other: &FilamentSpec<'a>) -> bool` — [`FilamentSpec`](ams/index.md#filamentspec)

### `MultiSlotChangeEntry`

```rust
struct MultiSlotChangeEntry {
    pub ams_id: i32,
    pub slot_id: i32,
}
```

One slot of a [`MultiSlotAmsChangeFilamentRequest`](ams/index.md#multislotamschangefilamentrequest)'s `request_array`.

#### Fields

- **`ams_id`**: `i32`

  Wire AMS unit id.

- **`slot_id`**: `i32`

  Slot as encoded for the direction: the plain slot on a load; on an unload `255 - slot` for a
  rack unit and the `255` sentinel for any other.

#### Trait Implementations

##### `impl Clone for MultiSlotChangeEntry`

- <span id="multislotchangeentry-clone"></span>`fn clone(&self) -> MultiSlotChangeEntry` — [`MultiSlotChangeEntry`](ams/index.md#multislotchangeentry)

##### `impl Copy for MultiSlotChangeEntry`

##### `impl Debug for MultiSlotChangeEntry`

- <span id="multislotchangeentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for MultiSlotChangeEntry`

##### `impl PartialEq for MultiSlotChangeEntry`

- <span id="multislotchangeentry-partialeq-eq"></span>`fn eq(&self, other: &MultiSlotChangeEntry) -> bool` — [`MultiSlotChangeEntry`](ams/index.md#multislotchangeentry)

##### `impl Serialize for MultiSlotChangeEntry`

- <span id="multislotchangeentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillBlocked`

```rust
struct RefillBlocked {
    pub pos: i64,
    pub block: i64,
}
```

One entry of a query reply's `blocked` array.

#### Fields

- **`pos`**: `i64`

  The packed slot, `(ams_id << 8) | slot_id`.

- **`block`**: `i64`

  The block code; `0` means available.

#### Trait Implementations

##### `impl Clone for RefillBlocked`

- <span id="refillblocked-clone"></span>`fn clone(&self) -> RefillBlocked` — [`RefillBlocked`](ams/index.md#refillblocked)

##### `impl Copy for RefillBlocked`

##### `impl Debug for RefillBlocked`

- <span id="refillblocked-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for RefillBlocked`

- <span id="refillblocked-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillBlocked`

##### `impl Eq for RefillBlocked`

##### `impl PartialEq for RefillBlocked`

- <span id="refillblocked-partialeq-eq"></span>`fn eq(&self, other: &RefillBlocked) -> bool` — [`RefillBlocked`](ams/index.md#refillblocked)

### `RefillPayload`

```rust
struct RefillPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub version: i32,
    pub refill_command: i32,
    pub group_tag: Option<String>,
    pub pos: Option<RefillPos>,
    pub to_pos: Option<u16>,
    pub as_head: Option<bool>,
}
```

Reads or edits the AMS refill groups, whichever the `refill_command` selects.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"refill"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire, which pairs the reply with it.

- **`version`**: `i32`

  `0`, or `1` for the one-shot group edit.

- **`refill_command`**: `i32`

  `1` reset, `3` edit, `5` query, `6` query next.

- **`group_tag`**: `Option<String>`

  The group to reset (reset only).

- **`pos`**: `Option<RefillPos>`

  The slot to move (edit), or the group's other members (version 1 edit).

- **`to_pos`**: `Option<u16>`

  The slot to link `pos` to (edit), the group's head (version 1 edit), or the slot picked so far (query next).

- **`as_head`**: `Option<bool>`

  Whether `pos` becomes the chain's head (edit only).

#### Trait Implementations

##### `impl Clone for RefillPayload`

- <span id="refillpayload-clone"></span>`fn clone(&self) -> RefillPayload` — [`RefillPayload`](ams/index.md#refillpayload)

##### `impl Debug for RefillPayload`

- <span id="refillpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for RefillPayload`

- <span id="refillpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillQueryResult`

```rust
struct RefillQueryResult {
    pub result: RefillResult,
    pub blocked: Vec<RefillQuerySlot>,
}
```

What a query or query-next reply says, decoded.

Only slots the printer reported as blocked are listed; every other slot is available.
BambuStudio seeds its own result with every slot of the AMS units it knows and drops a
`blocked` entry for a slot outside them; this type has no such list, so it keeps every entry.

#### Fields

- **`result`**: `RefillResult`

  The reply's verdict, [`RefillResult::Success`](ams/index.md#refillresult) or [`RefillResult::SuccessWithWarning`](ams/index.md#refillresult).

- **`blocked`**: `Vec<RefillQuerySlot>`

  The blocked slots.

#### Implementations

- <span id="refillqueryresult-blocks-of"></span>`fn blocks_of(&self, slot: RefillSlot) -> &[RefillBlockCode]` — [`RefillSlot`](../../types/telemetry/refill/index.md#refillslot), [`RefillBlockCode`](ams/index.md#refillblockcode)

  The reasons `slot` is blocked, empty when it is available.

  An A2L-attached AMS Lite is found by either id, `6` or its physical `16`.

#### Trait Implementations

##### `impl Clone for RefillQueryResult`

- <span id="refillqueryresult-clone"></span>`fn clone(&self) -> RefillQueryResult` — [`RefillQueryResult`](ams/index.md#refillqueryresult)

##### `impl Debug for RefillQueryResult`

- <span id="refillqueryresult-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillQueryResult`

##### `impl PartialEq for RefillQueryResult`

- <span id="refillqueryresult-partialeq-eq"></span>`fn eq(&self, other: &RefillQueryResult) -> bool` — [`RefillQueryResult`](ams/index.md#refillqueryresult)

### `RefillQuerySlot`

```rust
struct RefillQuerySlot {
    pub slot: crate::types::telemetry::RefillSlot,
    pub blocks: Vec<RefillBlockCode>,
}
```

A slot a query reported as blocked, with every distinct reason the printer gave.

#### Fields

- **`slot`**: `crate::types::telemetry::RefillSlot`

  The slot, the A2L-attached AMS Lite normalized to id `6`.

- **`blocks`**: `Vec<RefillBlockCode>`

  The reasons, in the order reported.

#### Implementations

- <span id="refillqueryslot-level"></span>`fn level(&self) -> RefillBlockLevel` — [`RefillBlockLevel`](ams/index.md#refillblocklevel)

  The most severe level among the reasons.

#### Trait Implementations

##### `impl Clone for RefillQuerySlot`

- <span id="refillqueryslot-clone"></span>`fn clone(&self) -> RefillQuerySlot` — [`RefillQuerySlot`](ams/index.md#refillqueryslot)

##### `impl Debug for RefillQuerySlot`

- <span id="refillqueryslot-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillQuerySlot`

##### `impl PartialEq for RefillQuerySlot`

- <span id="refillqueryslot-partialeq-eq"></span>`fn eq(&self, other: &RefillQuerySlot) -> bool` — [`RefillQuerySlot`](ams/index.md#refillqueryslot)

### `RefillReply`

```rust
struct RefillReply {
    pub command: String,
    pub sequence_id: String,
    pub refill_command: Option<i32>,
    pub result: Option<i32>,
    pub blocked: Vec<RefillBlocked>,
}
```

The `print` object of a `refill` reply.

#### Fields

- **`command`**: `String`

  Wire command name, `"refill"`.

- **`sequence_id`**: `String`

  The request's `sequence_id`, which pairs the reply with it.

- **`refill_command`**: `Option<i32>`

  The `refill_command` the reply answers; BambuStudio requires `5` or `6` before reading a query's `blocked`.

- **`result`**: `Option<i32>`

  The integer verdict; decode it with [`result_code`](ams/index.md#refillreply).
  
  Read through the crate's permissive integer reader, which also takes a decimal string;
  BambuStudio accepts only a JSON integer.

- **`blocked`**: `Vec<RefillBlocked>`

  A query's blocked slots; an entry that isn't an object with integer `pos` and `block` is dropped, as BambuStudio does.

#### Implementations

- <span id="refillreply-from-reply"></span>`fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>>` — [`Error`](../../error/index.md#error)

  Reads a `refill` reply out of a report-topic payload.

  Works on the payload of a `TelemetryEvent::Command` message and of a
  `TelemetryEvent::Unknown` one alike. The event's `CommandOutcome` is not this reply's
  verdict: `result` is an integer, which the outcome decoder doesn't read. Decide with
  [`verdict`](ams/index.md#refillreply) or [`query_verdict`](ams/index.md#refillreply).

  - `None`: the payload is not a reply to this command (another or no `command`, or not JSON).
  - `Some(Err(Error::Serialization(_)))`: it names this command but doesn't parse.
  - `Some(Ok(_))`: parsed.

  The `sequence_id` is not checked; matching a reply to a request is the command handle's job.

- <span id="refillreply-verdict"></span>`fn verdict(&self) -> Result<RefillResult, Error>` — [`RefillResult`](ams/index.md#refillresult), [`Error`](../../error/index.md#error)

  Decodes an edit reply's `result`, failing for a refusal or a code BambuStudio doesn't know.

  # Errors

  [`Error::ProtocolViolation`](../../error/index.md#error) for a refusal, an unknown code or a reply with no integer
  `result`.

- <span id="refillreply-query-verdict"></span>`fn query_verdict(&self) -> Result<RefillQueryResult, Error>` — [`RefillQueryResult`](ams/index.md#refillqueryresult), [`Error`](../../error/index.md#error)

  Decodes a query reply, refusing a failed one or one that doesn't answer a query.

  # Errors

  As [`verdict`](ams/index.md#refillreply), plus [`Error::ProtocolViolation`](../../error/index.md#error) when the reply isn't a
  query result (its `refill_command` isn't `5` or `6`).

- <span id="refillreply-result-code"></span>`fn result_code(&self) -> Option<RefillResult>` — [`RefillResult`](ams/index.md#refillresult)

  The decoded `result`, `None` when it is absent or a code BambuStudio doesn't know.

- <span id="refillreply-query-result"></span>`fn query_result(&self) -> Option<RefillQueryResult>` — [`RefillQueryResult`](ams/index.md#refillqueryresult)

  Decodes a query or query-next reply's `blocked` array, as BambuStudio's `ParseQueryResult` does.

  `None` unless `refill_command` is `5` or `6` and `result` is a success. An entry with a
  `pos` outside `0..=65535` or a `block` of `0` or outside `i32` is dropped.

#### Trait Implementations

##### `impl Clone for RefillReply`

- <span id="refillreply-clone"></span>`fn clone(&self) -> RefillReply` — [`RefillReply`](ams/index.md#refillreply)

##### `impl Debug for RefillReply`

- <span id="refillreply-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for RefillReply`

- <span id="refillreply-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillReply`

### `RefillResponse`

```rust
struct RefillResponse {
    pub print: RefillReply,
}
```

A `refill` reply, the whole `print` message.

#### Fields

- **`print`**: `RefillReply`

  The reply's `print` object.

#### Trait Implementations

##### `impl Clone for RefillResponse`

- <span id="refillresponse-clone"></span>`fn clone(&self) -> RefillResponse` — [`RefillResponse`](ams/index.md#refillresponse)

##### `impl Debug for RefillResponse`

- <span id="refillresponse-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for RefillResponse`

- <span id="refillresponse-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillResponse`

### `TrayFilamentDetails<'a>`

```rust
struct TrayFilamentDetails<'a> {
    pub color: Option<&'a str>,
    pub sub_brands: Option<&'a str>,
    pub setting_id: Option<&'a str>,
}
```

The optional parts of an `ams_filament_setting`, each applied only when `Some`.

Passed to `PrinterClient::set_tray_filament` beside the required [`FilamentSpec`](ams/index.md#filamentspec). Each field
maps to the [`AmsFilamentSettingRequest`](ams/index.md#amsfilamentsettingrequest) builder of the same meaning:

* `color` is [`with_color`](ams/index.md#amsfilamentsettingrequest), or
  [`with_color_list`](ams/index.md#amsfilamentsettingrequest) on a printer that reports
  `fun2` bit 23, so it is normalized and an invalid value is an error.
* `sub_brands` is [`with_sub_brands`](ams/index.md#amsfilamentsettingrequest).
* `setting_id` is [`with_setting_id`](ams/index.md#amsfilamentsettingrequest).

#### Fields

- **`color`**: `Option<&'a str>`

  Tray colour as `RRGGBB` or `RRGGBBAA` hex, optionally `#`-prefixed.

- **`sub_brands`**: `Option<&'a str>`

  Sub-brand label; the default is `"{material} Basic"`.

- **`setting_id`**: `Option<&'a str>`

  Long-form preset identifier, e.g. `"GFSL05_07"` or a `"PF"`-prefixed id.

#### Trait Implementations

##### `impl Clone for TrayFilamentDetails<'a>`

- <span id="trayfilamentdetails-clone"></span>`fn clone(&self) -> TrayFilamentDetails<'a>` — [`TrayFilamentDetails`](ams/index.md#trayfilamentdetails)

##### `impl Copy for TrayFilamentDetails<'a>`

##### `impl Debug for TrayFilamentDetails<'a>`

- <span id="trayfilamentdetails-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for TrayFilamentDetails<'a>`

- <span id="trayfilamentdetails-default"></span>`fn default() -> TrayFilamentDetails<'a>` — [`TrayFilamentDetails`](ams/index.md#trayfilamentdetails)

##### `impl Eq for TrayFilamentDetails<'a>`

##### `impl PartialEq for TrayFilamentDetails<'a>`

- <span id="trayfilamentdetails-partialeq-eq"></span>`fn eq(&self, other: &TrayFilamentDetails<'a>) -> bool` — [`TrayFilamentDetails`](ams/index.md#trayfilamentdetails)

### `FlashTiming`

```rust
struct FlashTiming {
    pub on_ms: u32,
    pub off_ms: u32,
    pub loops: u32,
    pub interval_ms: u32,
}
```

Flash cycle timing for [`LedCtrlRequest::new_flashing`](hardware/index.md#ledctrlrequest); every field is in milliseconds except `loops`.

#### Fields

- **`on_ms`**: `u32`

  Time lit per cycle, in ms.

- **`off_ms`**: `u32`

  Time dark per cycle, in ms.

- **`loops`**: `u32`

  Number of cycles.

- **`interval_ms`**: `u32`

  Pause between cycles, in ms.

#### Trait Implementations

##### `impl Clone for FlashTiming`

- <span id="flashtiming-clone"></span>`fn clone(&self) -> FlashTiming` — [`FlashTiming`](hardware/index.md#flashtiming)

##### `impl Copy for FlashTiming`

##### `impl Debug for FlashTiming`

- <span id="flashtiming-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for FlashTiming`

- <span id="flashtiming-default"></span>`fn default() -> FlashTiming` — [`FlashTiming`](hardware/index.md#flashtiming)

##### `impl Eq for FlashTiming`

##### `impl Hash for FlashTiming`

- <span id="flashtiming-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for FlashTiming`

- <span id="flashtiming-partialeq-eq"></span>`fn eq(&self, other: &FlashTiming) -> bool` — [`FlashTiming`](hardware/index.md#flashtiming)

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
it with [`AutoNozzleMappingRequest::v1`](print_job/index.md#autonozzlemappingrequest) or [`AutoNozzleMappingRequest::v0`](print_job/index.md#autonozzlemappingrequest). Single-source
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

- <span id="autonozzlemappingpayload-clone"></span>`fn clone(&self) -> AutoNozzleMappingPayload` — [`AutoNozzleMappingPayload`](print_job/index.md#autonozzlemappingpayload)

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

- <span id="autonozzlemappingreply-from-reply"></span>`fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>>` — [`Error`](../../error/index.md#error)

  Reads a `get_auto_nozzle_mapping` reply out of a report-topic payload.

  Works on the payload of a `TelemetryEvent::Command` message and of a
  `TelemetryEvent::Unknown` one alike.

  - `None`: the payload is not a reply to this command (another or no `command`, or not JSON).
  - `Some(Err(Error::Serialization(_)))`: it names this command but doesn't parse.
  - `Some(Ok(_))`: parsed.

  The `sequence_id` is not checked; matching a reply to a request is the command handle's job.
  Turn the reply into the mapping with [`into_mapping`](print_job/index.md#autonozzlemappingreply).

- <span id="autonozzlemappingreply-into-mapping"></span>`fn into_mapping(self) -> Result<Option<Vec<i32>>, Error>` — [`Error`](../../error/index.md#error)

  Decides what the printer's answer means for the job: the nozzle position of each filament index, or no mapping.

  `Ok(None)` for a reply with no `mapping` or an empty one, logged at `warn`: the job then
  goes without one.

  # Errors

  [`Error::ProtocolViolation`](../../error/index.md#error) when the printer answers `result` `"fail"` or `"failed"`,
  carrying its `reason` and `errno`.

- <span id="autonozzlemappingreply-is-failure"></span>`fn is_failure(&self) -> bool`

  Whether `result` is one of the refusals BambuStudio blocks Send on, `"fail"` or `"failed"`.

#### Trait Implementations

##### `impl Clone for AutoNozzleMappingReply`

- <span id="autonozzlemappingreply-clone"></span>`fn clone(&self) -> AutoNozzleMappingReply` — [`AutoNozzleMappingReply`](print_job/index.md#autonozzlemappingreply)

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

- <span id="autonozzlemappingresponse-clone"></span>`fn clone(&self) -> AutoNozzleMappingResponse` — [`AutoNozzleMappingResponse`](print_job/index.md#autonozzlemappingresponse)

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

Every field is data the caller already holds, so [`AutoNozzleMappingRequest::v0`](print_job/index.md#autonozzlemappingrequest) does no I/O.

#### Fields

- **`job`**: `&'a PrintJobConfig`

  The job the mapping is for, which supplies the flow calibration and PA switch.

- **`plate`**: `&'a crate::ftps::project::PlateFilaments`

  The plate's filaments and `<nozzle>` elements.

- **`filament_sequence`**: `&'a [u32]`

  The plate's filament change order, 1-based, from
  [`ProjectRead::filament_sequence`](../../ftps/project/index.md).

- **`ams`**: `&'a crate::ams::AmsMappingResult`

  The AMS mapping [`derive_ams_mapping`](../../client/index.md#printerclient) found.

- **`ams_report`**: `Option<&'a crate::types::telemetry::AmsStatusReport>`

  The cached AMS telemetry, which supplies the matched trays' preset and colour.

- **`external_spools`**: `&'a [crate::types::telemetry::VirtualTray]`

  The cached external spools (`vir_slot`).

- **`nozzles`**: `Option<&'a crate::types::telemetry::NozzleCollection>`

  The cached `device.nozzle` telemetry, which supplies `nozzle_info`.

#### Trait Implementations

##### `impl Clone for AutoNozzleMappingV0Input<'a>`

- <span id="autonozzlemappingv0input-clone"></span>`fn clone(&self) -> AutoNozzleMappingV0Input<'a>` — [`AutoNozzleMappingV0Input`](print_job/index.md#autonozzlemappingv0input)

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

- <span id="filamentnozzleinfo-clone"></span>`fn clone(&self) -> FilamentNozzleInfo` — [`FilamentNozzleInfo`](print_job/index.md#filamentnozzleinfo)

##### `impl Debug for FilamentNozzleInfo`

- <span id="filamentnozzleinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for FilamentNozzleInfo`

- <span id="filamentnozzleinfo-partialeq-eq"></span>`fn eq(&self, other: &FilamentNozzleInfo) -> bool` — [`FilamentNozzleInfo`](print_job/index.md#filamentnozzleinfo)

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

  The flow, as in [`FilamentNozzleInfo::nozzle_v`](print_job/index.md#filamentnozzleinfo); empty when the hotend reports none.

- **`wear`**: `f32`

  The wear value.

- **`cate`**: `String`

  The `fila_id` of the filament in the hotend.

- **`color`**: `String`

  The `color_m` of the filament in the hotend.

#### Trait Implementations

##### `impl Clone for HotendInfo`

- <span id="hotendinfo-clone"></span>`fn clone(&self) -> HotendInfo` — [`HotendInfo`](print_job/index.md#hotendinfo)

##### `impl Debug for HotendInfo`

- <span id="hotendinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for HotendInfo`

- <span id="hotendinfo-partialeq-eq"></span>`fn eq(&self, other: &HotendInfo) -> bool` — [`HotendInfo`](print_job/index.md#hotendinfo)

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

- <span id="nozzlegroupinfo-clone"></span>`fn clone(&self) -> NozzleGroupInfo` — [`NozzleGroupInfo`](print_job/index.md#nozzlegroupinfo)

##### `impl Debug for NozzleGroupInfo`

- <span id="nozzlegroupinfo-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for NozzleGroupInfo`

- <span id="nozzlegroupinfo-partialeq-eq"></span>`fn eq(&self, other: &NozzleGroupInfo) -> bool` — [`NozzleGroupInfo`](print_job/index.md#nozzlegroupinfo)

##### `impl Serialize for NozzleGroupInfo`

- <span id="nozzlegroupinfo-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleRack`

```rust
struct NozzleRack {
    pub slot_extruders: Vec<i32>,
    pub rack_nozzle_id: i32,
}
```

Tool-changer rack routing for a print job: both inputs [`resolve_rack_nozzle_mapping`](print_job/index.md#resolve-rack-nozzle-mapping) needs.

#### Fields

- **`slot_extruders`**: `Vec<i32>`

  Extruder index per filament slot, negative for unprinted slots.

- **`rack_nozzle_id`**: `i32`

  Physical nozzle ID of the rack position the printer currently reports as live, in the
  model's [`rack_nozzle_ids`](../../quirks/index.md#modelquirks) (`16..=21` on an
  H2C, `16..=24` on an H3C). The caller must supply this because
  the mounted hotend can change between slicing and dispatch, and bambino does not model
  rack telemetry.

#### Trait Implementations

##### `impl Clone for NozzleRack`

- <span id="nozzlerack-clone"></span>`fn clone(&self) -> NozzleRack` — [`NozzleRack`](print_job/index.md#nozzlerack)

##### `impl Debug for NozzleRack`

- <span id="nozzlerack-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleRack`

##### `impl PartialEq for NozzleRack`

- <span id="nozzlerack-partialeq-eq"></span>`fn eq(&self, other: &NozzleRack) -> bool` — [`NozzleRack`](print_job/index.md#nozzlerack)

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

  Filename of the `.3mf` file (e.g. "job.3mf"), on the card unless [`file_location`](print_job/index.md#printjobconfig) says otherwise.

- **`plate_gcode_path`**: `String`

  Sliced plate gcode path inside the `.3mf` (e.g. "Metadata/plate_1.gcode").

- **`subtask_name`**: `String`

  User-friendly label for the print queue task.
  
  [`PrintJobConfig::new`](print_job/index.md#printjobconfig) derives it from `job_filename`; set it with
  [`subtask_name`](print_job/index.md#printjobconfig).

- **`raw_subtask_id`**: `Option<u64>`

  The tracking identifier shared by `subtask_id`, `project_id` and `task_id`, before clamping (see `ClampedTaskId`).
  
  `None` (the default) uses the start request's own sequence id, which is fresh per
  submission. Set it with [`subtask_id`](print_job/index.md#printjobconfig). It stays an unclamped `u64`
  until `ProjectFileRequest::from_config` converts it.

- **`bed_type`**: `BedType`

  The bed plate type sent as `bed_type`; [`BedType::Auto`](print_job/index.md#bedtype) by default.
  
  What BambuStudio sends for a file already on the printer is the bed type of the plate
  open in its own project (`PrintJob::process`, `curr_plate->get_bed_type(true)` when
  `plate_data.is_valid` is false), not the file's, so `Auto` is the default. A caller that
  wants the file's plate type reads it from the file with
  [`ProjectRead::bed_type`](../../ftps/project/index.md) (from
  [`PrinterClient::read_project`](../../client/index.md#printerclient) or
  [`read_print_dialog`](../../client/index.md#printerclient)). The file records
  it in `Metadata/model_settings.config` per plate (`bed_type`, only when the plate
  overrides) or `Metadata/project_settings.config` (`curr_bed_type`), BambuStudio
  `_add_model_config_file_to_archive` (`bbs_3mf.cpp`); [`BedType::from_slicer_name`](print_job/index.md#bedtype) parses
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

  AMS routing, set by [`with_ams`](print_job/index.md#printjobconfig), [`with_ams_mapping2`](print_job/index.md#printjobconfig) or [`with_ams_mapping_result`](print_job/index.md#printjobconfig).
  
  `None` is a job with no mapping, which `start_print` refuses unless
  [`external_spool`](print_job/index.md#printjobconfig) chose the external spool: that job is sent with
  `use_ams: false`.

- **`nozzle_routing`**: `Option<NozzleRouting>`

  Tool-changer nozzle routing, set via [`PrintJobConfig::with_nozzle_rack`](print_job/index.md#printjobconfig) or [`PrintJobConfig::with_nozzle_mapping`](print_job/index.md#printjobconfig).
  
  Only consulted on a model whose quirks report `has_nozzle_rack`.

- **`pa_profile_shared_by_type`**: `Option<bool>`

  BambuStudio's per-job "Nozzles and filaments of the same type share the same PA profile" switch; `None` sends nothing.
  
  Set it with [`pa_profile_sharing`](print_job/index.md#printjobconfig), which describes the wire
  encoding and its sources.

- **`file_location`**: `JobFileLocation`

  Where the printer finds the file; [`JobFileLocation::Card`](print_job/index.md#jobfilelocation) unless
  [`from_internal_storage`](print_job/index.md#printjobconfig) was called.

- **`sliced_for`**: `SlicedFor`

  The printer model the file was sliced for, which
  [`start_print`](../../client/index.md#printerclient) checks against the printer's own.
  
  [`SlicedFor::NotSupplied`](print_job/index.md#slicedfor) until [`sliced_for`](print_job/index.md#printjobconfig) or
  [`model_unchecked`](print_job/index.md#printjobconfig) is called. While it is `NotSupplied`,
  `start_print` reads the file's `slice_info.config` through the port-6000 file tunnel where
  the printer serves it, over FTPS (a read of the whole file) where it doesn't, and refuses
  when the read fails. A caller can instead read a local copy with
  [`read_project`](../../ftps/project/index.md) or override. The tunnel lookup
  is not verified on hardware (#637), nor is the FTPS read's timing (#717).

#### Implementations

- <span id="printjobconfig-new"></span>`fn new(job_filename: &str, plate_gcode_path: &str) -> Self`

  Builds a job config for a file and plate, with the defaults below.

  Bed leveling and flow calibration are on, first-layer inspection is on, **timelapse
  recording is off** (opt in with [`timelapse`](print_job/index.md#printjobconfig)), vibration compensation is
  off, there is no AMS mapping, and nozzle-offset calibration is `Auto` on a model with more than one nozzle (the printer
  runs it only if the offsets weren't calibrated recently) and off on the others.

  For a file already on the printer, the three values a job needs besides its name and
  plate default as follows (`reference/03_mqtt_telemetry.md`, "Defaults for a file already
  on the printer"):

  - `subtask_name` is `job_filename` without a trailing `.gcode.3mf`, else without a
    trailing `.3mf`, as BambuStudio derives it. Override with
    [`subtask_name`](print_job/index.md#printjobconfig).
  - the task id is the start request's own sequence id. Override with
    [`subtask_id`](print_job/index.md#printjobconfig).
  - `bed_type` is [`BedType::Auto`](print_job/index.md#bedtype). Override with [`bed_type`](print_job/index.md#printjobconfig).

  **A config with no mapping is refused by `start_print`.** A job sliced for AMS slots and
  sent with `use_ams: false` prints from the external spool, and BambuStudio keeps Send
  disabled until a mapping is valid. Pass the mapping through
  [`with_ams_mapping_result`](print_job/index.md#printjobconfig) (a
  [`derive_ams_mapping`](../../client/index.md#printerclient) result),
  [`with_ams_mapping2`](print_job/index.md#printjobconfig) or [`with_ams`](print_job/index.md#printjobconfig), or choose
  the external spool explicitly with [`external_spool`](print_job/index.md#printjobconfig). Read the
  plate's filaments for a derived mapping with
  [`ProjectRead::plate_filaments`](../../ftps/project/index.md). See
  `reference/05_materials_ams.md`, "Choosing a Mapping When the User Is Not Asked".

  The job is for a file at the card root unless the location is changed:
  `start_print` refuses a folder path here; see [`JobFileLocation::Card`](print_job/index.md#jobfilelocation).

- <span id="printjobconfig-for-file"></span>`fn for_file(file: &PrinterFile, plate_gcode_path: &str) -> Result<Self, Error>` — [`PrinterFile`](../../client/index.md#printerfile), [`Error`](../../error/index.md#error)

  Builds a job config for a file the printer listed, deriving where the printer finds it from the listing.

  Takes the defaults of [`new`](print_job/index.md#printjobconfig). The file's own address decides the rest:

  - A card file listed over FTPS (a P1 or A1, or any printer without the file tunnel) is
    [`JobFileLocation::CardPath`](print_job/index.md#jobfilelocation), with `job_filename` the listed path. It sends
    `url: "file://<card mount><path>"`, so on a P1S `/cache/x.3mf` is
    `file:///sdcard/cache/x.3mf` and `/x.3mf` is `file:///sdcard/x.3mf` (measured, #765).
    On a model whose card mount isn't known it sends `ftp://<path without its leading />`,
    which reaches only the card root, so `start_print` refuses a file in a folder there.
  - A file the file tunnel listed, on the card or internal storage, sends
    `url: "file://<listed path>"` ([`JobFileLocation::DevicePath`](print_job/index.md#jobfilelocation), unverified on hardware);
    `job_filename` is the listed absolute path.

  `file` is the base name in both cases, as BambuStudio sends it. `start_print`'s model
  lookup finds the file by its listed address, not its name, so two files with one name in
  different folders can't be mixed up.

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) for a file whose url the crate can't vouch for: one whose name
  isn't a `.3mf`, a card path that isn't
  absolute, or a tunnel listing that gave no absolute `path`.

- <span id="printjobconfig-subtask-name"></span>`fn subtask_name(self, name: &str) -> Self`

  Sets the print queue task's label, replacing the one [`new`](print_job/index.md#printjobconfig) derived from the file name.

- <span id="printjobconfig-subtask-id"></span>`fn subtask_id(self, id: u64) -> Self`

  Sets the identifier shared by the job's `subtask_id`, `project_id` and `task_id`, instead of the request's own sequence id.

  It must be fresh per submission: bambuddy mints one per start and reuses it for all three
  because the firmware continues a task whose id repeats (bambuddy #1042/#1011). Clamped to
  the 32-bit signed range when the request is built.

- <span id="printjobconfig-bed-type"></span>`fn bed_type(self, bed_type: BedType) -> Self` — [`BedType`](print_job/index.md#bedtype)

  Sets the bed plate type the job sends; see [`bed_type`](print_job/index.md#printjobconfig) for what the default is and why.

- <span id="printjobconfig-external-spool"></span>`fn external_spool(self) -> Self`

  Chooses to print from the external spool, with no AMS mapping (`use_ams: false`).

  The explicit opt-in [`start_print`](../../client/index.md#printerclient) requires
  when a job has no mapping. BambuStudio on a printer without an AMS maps each filament to
  the external spool explicitly. Replaces any mapping set before it.

- <span id="printjobconfig-with-ams-mapping-result"></span>`fn with_ams_mapping_result(self, result: AmsMappingResult) -> Self` — [`AmsMappingResult`](../../ams/auto_map/index.md#amsmappingresult)

  Takes the mapping of a [`derive_ams_mapping`](../../client/index.md#printerclient) result and remembers which filaments it left unmatched.

  Sends what [`with_ams_mapping2`](print_job/index.md#printjobconfig) would send for the same
  `mapping2`. [`start_print`](../../client/index.md#printerclient) refuses the job
  while any filament is unmatched, with no override: BambuStudio's send refuses a mapping
  that doesn't place every filament on a tray the printer reports
  (`DevMappingUtil::is_valid_mapping_result`, `DeviceCore/DevMapping.cpp`). A mapping the
  user chose by hand goes through [`with_ams_mapping2`](print_job/index.md#printjobconfig).

  Replaces any other mapping, and any [`external_spool`](print_job/index.md#printjobconfig) choice.

- <span id="printjobconfig-require-matching-materials"></span>`fn require_matching_materials(self, filaments: PlateFilaments) -> Self` — [`PlateFilaments`](../../ftps/project/index.md#platefilaments)

  Makes [`start_print`](../../client/index.md#printerclient) refuse a mapping that feeds one of `filaments` from a tray that can't print it.

  `filaments` is the plate this job prints, from
  [`ProjectRead::plate_filaments`](../../ftps/project/index.md), from
  [`read_project`](../../ftps/project/index.md) or
  [`PrinterClient::read_project`](../../client/index.md#printerclient); its
  [`plate`](../../ftps/project/slice_info/index.md#platefilaments) must be the one `plate_gcode_path` names, or `start_print`
  refuses with [`Error::InvalidArgument`](../../error/index.md#error). After its other mapping checks `start_print` runs
  [`check_ams_mapping`](../../client/index.md#printerclient)'s comparison and
  refuses with [`Error::MappingMismatch`](../../error/index.md#error) on a blocking finding (an unmapped filament, a tray
  the printer doesn't report, an empty tray, a tray of another material), publishing
  nothing. The warnings (an external spool of another type, one spool shared by several
  kinds of filament, a flat channel that names no single tray) are sent and come back in
  `PrintStarted::findings`.

  Without this, a mismatching mapping is sent.

- <span id="printjobconfig-sliced-for"></span>`fn sliced_for(self, printer_model_id: Option<String>) -> Self`

  Supplies the printer type id the file was sliced for, so [`start_print`](../../client/index.md#printerclient) can refuse a file for another model.

  `Some(id)` is the file's `printer_model_id`, from
  [`ProjectRead::sliced_for`](../../ftps/project/index.md) or
  `PrinterFile::sliced_for`. `None` says the file
  was read and records no id, which is refused like a mismatch. See [`SlicedFor`](print_job/index.md#slicedfor).

- <span id="printjobconfig-model-unchecked"></span>`fn model_unchecked(self) -> Self`

  Sends the job even when the file was sliced for another model, or records none.

  A job that never calls [`sliced_for`](print_job/index.md#printjobconfig) doesn't need this:
  [`start_print`](../../client/index.md#printerclient) reads the id from the printer
  itself, through the file tunnel where the printer serves it and over FTPS on one without
  (P1 and A1 series). Call this only when that read fails and no local copy is at hand for
  [`read_project`](../../ftps/project/index.md), or for a model you know accepts
  the file though BambuStudio doesn't list it.

  **Don't add this casually.** A file's start G-code is written for the model it was sliced
  for. An A1 file started on a P1S turned the soft endstops off and commanded X -48.2, 66 mm
  past anything the P1S's own start G-code commands, and the printer made loud grinding
  noises (#657). Use it only when the printer's own model really accepts the file.

- <span id="printjobconfig-from-internal-storage"></span>`fn from_internal_storage(self) -> Self`

  Prints `job_filename` from internal storage, where [`FileTunnelClient::upload`](../../file_tunnel/index.md) to `emmc` put it, instead of from the card.

  Sends `url: "brtc://emmc/<job_filename>"`; see [`JobFileLocation::InternalStorage`](print_job/index.md#jobfilelocation).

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
  [`require_matching_materials`](print_job/index.md#printjobconfig), or call
  [`check_ams_mapping`](../../client/index.md#printerclient) first; both resolve a
  flat channel to its tray where it names one.

  At most 32 entries are sent. Unmapped entries past the 32nd are cut, and `start_print`
  refuses a mapping that names a tray there.

  Replaces any mapping set by [`with_ams_mapping2`](print_job/index.md#printjobconfig).

- <span id="printjobconfig-with-ams-mapping2"></span>`fn with_ams_mapping2(self, mapping2: Vec<AmsMapping2Entry>) -> Self` — [`AmsMapping2Entry`](../../ams/mapping/index.md#amsmapping2entry)

  Enables AMS with structured per-nozzle sub-mappings (`ams_mapping2`); the flat array is
  derived from them.

  This is the hand-picked path, and it gets only three checks:
  [`start_print`](../../client/index.md#printerclient) refuses a mapping with nothing
  mapped, one naming a tray the printer doesn't report, or one naming a tray past the 32nd
  entry (unmapped entries past it are cut). **An entry left
  [`UNMAPPED`](../../ams/mapping/index.md#amsmapping2entry) is sent**: it can't be told from a filament index
  the plate doesn't use, so you are responsible for mapping every filament the plate uses,
  each to a tray of the file's material. [`require_matching_materials`](print_job/index.md#printjobconfig)
  makes `start_print` check both, and
  [`check_ams_mapping`](../../client/index.md#printerclient) reports them without
  sending.
  For a [`derive_ams_mapping`](../../client/index.md#printerclient) result use
  [`with_ams_mapping_result`](print_job/index.md#printjobconfig), which is refused while any
  filament is unmatched.

  Replaces any mapping set by [`with_ams`](print_job/index.md#printjobconfig).

- <span id="printjobconfig-bed-leveling"></span>`fn bed_leveling(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](print_job/index.md#calibrationmode)

  Enables or disables automatic bed leveling for this job.

- <span id="printjobconfig-flow-calibration"></span>`fn flow_calibration(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](print_job/index.md#calibrationmode)

  Enables or disables flow calibration for this job.

  This is the printer's automatic flow dynamics (pressure advance) calibration. Whether the
  printer runs it is `Capabilities::pa_calibration_support`;
  the field is sent either way, as before that answer existed. `CalibrationMode::Auto` is
  narrower: [`PrinterClient::start_print`](../../client/index.md#printerclient) refuses
  it unless `Capabilities::pa_calibration_auto_support`
  allows it.

  With calibration Off, each slot's manually set K-value (PA profile) applies instead; see
  [`pa_profile_sharing`](print_job/index.md#printjobconfig) for which ones.

- <span id="printjobconfig-vibration-compensation"></span>`fn vibration_compensation(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](print_job/index.md#calibrationmode)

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

- <span id="printjobconfig-with-nozzle-rack"></span>`fn with_nozzle_rack(self, slot_extruders: Vec<i32>, rack_nozzle_id: i32, model: PrinterModel) -> Result<Self, Error>` — [`PrinterModel`](../../models/index.md#printermodel), [`Error`](../../error/index.md#error)

  Supplies the tool-changer rack routing for this job (H2C only).

  `slot_extruders` is one extruder index per filament slot (negative = slot not printed);
  `rack_nozzle_id` is the physical ID of the live rack position, checked against `model`'s
  [`rack_nozzle_ids`](../../quirks/index.md#modelquirks). See
  [`resolve_rack_nozzle_mapping`](print_job/index.md#resolve-rack-nozzle-mapping) for how they combine and when the resulting
  `nozzle_mapping` is deliberately omitted. Ignored entirely on non-rack models, where
  `rack_nozzle_id` is not checked.

  # Errors

  - [`Error::InvalidArgument`](../../error/index.md#error) when `model` has a rack and `rack_nozzle_id` is outside its
    dock ids, rather than silently sending no mapping.
  - [`Error::InvalidArgument`](../../error/index.md#error) on a rack with no fixed hotend (H3C, P3C), where each hotend
    feeds its own slots and one rack nozzle can't route the job: see
    [`resolve_rack_nozzle_mapping`](print_job/index.md#resolve-rack-nozzle-mapping). Ask the printer instead with
    [`PrinterClient::get_auto_nozzle_mapping`](../../client/index.md#printerclient)
    and pass the reply to [`with_nozzle_mapping`](print_job/index.md#printjobconfig).

  Replaces any mapping set by [`with_nozzle_mapping`](print_job/index.md#printjobconfig).

- <span id="printjobconfig-with-nozzle-mapping"></span>`fn with_nozzle_mapping(self, mapping: Vec<i32>) -> Self`

  Supplies the `nozzle_mapping` the printer's firmware chose, from [`PrinterClient::get_auto_nozzle_mapping`](../../client/index.md#printerclient).

  `mapping` is the reply's `mapping`, one nozzle position per filament index, and is sent
  as it is. Only the first 32 entries are kept, BambuStudio's `MAX_PHYSICAL_FILAMENT_COUNT`
  cap in `SelectMachineDialog::on_send_print`. It is sent only to a model with a nozzle rack
  ([`has_nozzle_rack`](../../quirks/index.md#modelquirks)), and an empty one sends
  none, which leaves the choice to the firmware.

  Single-source (BambuStudio) and unverified on hardware.

  Replaces any routing set by [`with_nozzle_rack`](print_job/index.md#printjobconfig).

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

  [`PrinterClient::start_print`](../../client/index.md#printerclient) refuses a job
  that sets this unless
  `pa_mode_support` allows it.

- <span id="printjobconfig-nozzle-offset-calibration"></span>`fn nozzle_offset_calibration(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](print_job/index.md#calibrationmode)

  Overrides the model's default nozzle-offset-calibration behavior for this job.

  An H3C refuses a job that uses several hotends when this is `Off` (HMS `0502-4014`,
  `reference/03_mqtt_telemetry.md`, "Nozzle Offset Calibration Flag").

#### Trait Implementations

##### `impl Clone for PrintJobConfig`

- <span id="printjobconfig-clone"></span>`fn clone(&self) -> PrintJobConfig` — [`PrintJobConfig`](print_job/index.md#printjobconfig)

##### `impl Debug for PrintJobConfig`

- <span id="printjobconfig-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `Camera<P>`

```rust
struct Camera<P> {
    pub camera: P,
}
```

The `camera` namespace envelope a command payload is published in.

#### Fields

- **`camera`**: `P`

  The payload, serialized under `camera`.

#### Implementations

- <span id="camera-const-command"></span>`const COMMAND: &'static str`

- <span id="camera-new"></span>`fn new(camera_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `change_liveview_cam_idx` request.

- <span id="camera-const-command"></span>`const COMMAND: &'static str`

- <span id="camera-per-camera"></span>`fn per_camera(camera_id: i32, enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a per-camera `ipcam_record_set` request.

- <span id="camera-whole-printer"></span>`fn whole_printer(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a whole-printer `ipcam_record_set` request, without `camera_id`.

#### Trait Implementations

##### `impl<P: clone::Clone> Clone for Camera<P>`

- <span id="camera-clone"></span>`fn clone(&self) -> Camera<P>` — [`Camera`](#camera)

##### `impl<P: fmt::Debug> Debug for Camera<P>`

- <span id="camera-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl<P> Serialize for Camera<P>`

- <span id="camera-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `ClampedTaskId`

```rust
struct ClampedTaskId();
```

A task or sequence id already reduced into the range firmware accepts (below `i32::MAX`).

Every request constructor takes `impl Into<ClampedTaskId>`; the only way to make one is the
clamping `From<u64>`, so an out-of-range id can't reach the wire. Serializes as a decimal
string, the form the printer expects.

#### Implementations

- <span id="clampedtaskid-get"></span>`const fn get(self) -> u32`

  The clamped value.

#### Trait Implementations

##### `impl Clone for ClampedTaskId`

- <span id="clampedtaskid-clone"></span>`fn clone(&self) -> ClampedTaskId` — [`ClampedTaskId`](#clampedtaskid)

##### `impl Copy for ClampedTaskId`

##### `impl Debug for ClampedTaskId`

- <span id="clampedtaskid-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for ClampedTaskId`

- <span id="clampedtaskid-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for ClampedTaskId`

##### `impl Hash for ClampedTaskId`

- <span id="clampedtaskid-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for ClampedTaskId`

- <span id="clampedtaskid-partialeq-eq"></span>`fn eq(&self, other: &ClampedTaskId) -> bool` — [`ClampedTaskId`](#clampedtaskid)

##### `impl Serialize for ClampedTaskId`

- <span id="clampedtaskid-serialize"></span>`fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<<S as >::Ok, <S as >::Error>`

##### `impl ToString for ClampedTaskId`

- <span id="clampedtaskid-tostring-to-string"></span>`fn to_string(&self) -> String`

### `Info<P>`

```rust
struct Info<P> {
    pub info: P,
}
```

The `info` namespace envelope a command payload is published in.

#### Fields

- **`info`**: `P`

  The payload, serialized under `info`.

#### Implementations

- <span id="info-const-command"></span>`const COMMAND: &'static str`

- <span id="info-new"></span>`fn new(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `get_version` request.

#### Trait Implementations

##### `impl<P: clone::Clone> Clone for Info<P>`

- <span id="info-clone"></span>`fn clone(&self) -> Info<P>` — [`Info`](#info)

##### `impl<P: fmt::Debug> Debug for Info<P>`

- <span id="info-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl<P> Serialize for Info<P>`

- <span id="info-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `Print<P>`

```rust
struct Print<P> {
    pub print: P,
}
```

The `print` namespace envelope a command payload is published in.

#### Fields

- **`print`**: `P`

  The payload, serialized under `print`.

#### Implementations

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(filament_id: Option<&str>, nozzle_diameter: Option<&str>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds an `extrusion_cali_get` request.

  `filament_id` and `nozzle_diameter` scope the query; both are omitted from the wire when
  `None`, which reproduces the bare request shape exactly. Whether to scope by diameter
  depends on the machine — see [`ExtrusionCaliGetPayload::nozzle_diameter`](../../diagnostics/kprofile/index.md#extrusioncaligetpayload).

  Callers should prefer `PrinterClient::get_k_profiles()`, which handles the priming quirk
  documented above.

- <span id="print-with-extruder-id"></span>`fn with_extruder_id(self, extruder_id: u8) -> Self`

  Scopes the query to one hotend, for a dual-nozzle machine where a `cali_idx` may not be
  unique across extruders on every model. `0` = right/main, `1` = left/deputy.

- <span id="print-with-nozzle-id"></span>`fn with_nozzle_id(self, nozzle_id: &str) -> Self`

  Scopes the query to one flow type, e.g. `"HS00-0.4"` (standard) or `"HH00-0.4"` (high
  flow) — see [`ExtrusionCaliGetPayload::nozzle_id`](../../diagnostics/kprofile/index.md#extrusioncaligetpayload).

- <span id="print-with-nozzle-rack-position"></span>`fn with_nozzle_rack_position(self, nozzle_pos: i32, nozzle_sn: &str) -> Self`

  Names a specific physical hotend by rack position and serial. BambuStudio sends these
  two together and only for a non-negative position.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(profiles: Vec<KProfileEntry>, sequence_id: impl Into<ClampedTaskId>) -> Result<Self, Error>` — [`KProfileEntry`](../../diagnostics/kprofile/index.md#kprofileentry), [`ClampedTaskId`](#clampedtaskid), [`Error`](../../error/index.md#error)

  Builds a secure write-transaction payload targeting physical EEPROM slots.

  Refuses any profile with an empty `setting_id`. Supports multi-profile writes for IDEX
  platforms. The print-level `nozzle_diameter` is the first entry's. Each entry's
  `nozzle_pos`/`nozzle_sn` pair is sent when it names a position.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(address: CaliSelAddress, cali_idx: i32, filament_id: &str, nozzle_diameter: &str, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`CaliSelAddress`](../../diagnostics/kprofile/index.md#caliseladdress), [`ClampedTaskId`](#clampedtaskid)

  Creates a request payload to bind a stored K-profile calibration entry to an AMS
  material slot.

  **IDEX External-Spool Addressing Cheat-Sheet [REF-MQTT-LIFECYCLE]:** external-spool
  addressing differs by command family — this rule is *not* the same one used by
  `ams_filament_setting` (filament configuration, see
  [`crate::mqtt::AmsFilamentSettingRequest::new`](../index.md)):
  * `extrusion_cali_sel` (this command) — Single-Nozzle Platforms: `ams_id: 255` /
    `tray_id: 255` (BambuStudio `DevFilaSystem::ParseVirtualTrayInfos`,
    `AMSMaterialsSetting::save_pa_profile_selection`). Dual-Nozzle IDEX: Ext-L requires `ams_id: 254` / `tray_id: 254`;
    Ext-R requires `ams_id: 255` / `tray_id: 255`. **Warning:** targeting the wrong
    address for Ext-R on IDEX machines mis-routes the pressure advance profile to
    the left carriage (Ext-L) EEPROM, leaving the primary right carriage completely
    uncalibrated.
  * `ams_filament_setting` — Single-Nozzle Platforms: `ams_id: 255` / `tray_id: 254`.
    Dual-Nozzle IDEX: both Ext-L (`ams_id: 254`) and Ext-R (`ams_id: 255`) require
    `tray_id: 254`, never `0` (BUG-117 / BambuStudio `DeviceManager.cpp`).

  The address is a [`CaliSelAddress`](../../diagnostics/kprofile/index.md#caliseladdress), which derives the wire `ams_id`, global `tray_id` and
  local `slot_id` from a unit and slot, so the three can't disagree (#397).

- <span id="print-with-rack-nozzle"></span>`fn with_rack_nozzle(self, nozzle: RackNozzle<'_>) -> Self` — [`RackNozzle`](../../diagnostics/kprofile/index.md#racknozzle)

  Names the physical nozzle the profile belongs to ([`KProfileEntry::rack_nozzle`](../../diagnostics/kprofile/index.md#kprofileentry)).

  A negative position names none, so nothing is sent for it.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(target: StandardCaliDelEntry, sequence_id: impl Into<ClampedTaskId>) -> Result<Self, Error>` — [`StandardCaliDelEntry`](../../diagnostics/kprofile/index.md#standardcalidelentry), [`ClampedTaskId`](#clampedtaskid), [`Error`](../../error/index.md#error)

  Builds a single-nozzle deletion transaction, refusing an empty `setting_id`.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(target: IdexCaliDelEntry, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`IdexCaliDelEntry`](../../diagnostics/kprofile/index.md#idexcalidelentry), [`ClampedTaskId`](#clampedtaskid)

  Builds a dual-nozzle carriage deletion transaction keyed on physical coordinates.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(ams_id: i32, slot_id: i32, filament: FilamentSpec<'_>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`FilamentSpec`](ams/index.md#filamentspec), [`ClampedTaskId`](#clampedtaskid)

  Creates a request payload to update slot parameters.

  **Polymorphic Tray Rule [REF-MQTT-LIFECYCLE]:**
  For standard physical slots, `ams_id` matches the expansion unit index (0-3). For an
  external spool, pass the virtual `ams_id` (`255` single-nozzle / Ext-R, `254` Ext-L)
  with `slot_id: 0`. An A2L-attached AMS Lite takes its physical wire id `16` with a local
  `0..=3` slot, not the normalized `6` telemetry reports it as (bambuddy
  `ams_set_filament_setting`, matching the firmware's own `ams_mapping2`).

  **`slot_id` is what you pass; `tray_id` is derived.** Both reach the wire, and they
  differ on a virtual tray: `tray_id` becomes `254` for either external `ams_id` and the
  slot index otherwise. Deriving it here rather than accepting it means a caller cannot
  send a `slot_id`/`tray_id` pair that contradicts itself — the same reasoning as
  `PrinterClient::change_filament()` deriving `target`.

  Confirmed against BambuStudio's `command_ams_filament_settings`
  (`DeviceManager.cpp`), whose `tag_tray_id` maps either
  `VIRTUAL_TRAY_MAIN_ID`/`VIRTUAL_TRAY_DEPUTY_ID` to `254` and whose own call sites pass
  `slot_id: 0` for a virtual tray (`MachineObject::check_ams_filament_valid`); and against bambuddy's
  `ams_set_filament_setting`, which sends `ams_id: 255`, `tray_id: 254`, `slot_id: 0` for
  a single external slot.

  **IDEX External-Spool Addressing Cheat-Sheet [REF-MQTT-LIFECYCLE]:** external-spool
  addressing differs by command family — this rule is *not* the same one used by
  `extrusion_cali_sel` (K-profile binding, see
  `crate::diagnostics::ExtrusionCaliSelRequest::new`):
  * `ams_filament_setting` (this command) — Single-Nozzle Platforms: `ams_id: 255` /
    `tray_id: 254`. Dual-Nozzle IDEX: both Ext-L (`ams_id: 254`) and Ext-R
    (`ams_id: 255`) require `tray_id: 254` (confirmed against
    `command_ams_filament_settings`, `DeviceManager.cpp` — `tag_ams_id ==
    VIRTUAL_TRAY_MAIN_ID(255) || VIRTUAL_TRAY_DEPUTY_ID(254)` always maps to
    `tag_tray_id = VIRTUAL_TRAY_DEPUTY_ID(254)`, never `0`).
  * `extrusion_cali_sel` — Single-Nozzle Platforms: `ams_id: 255` / `tray_id: 255`
    (BambuStudio `AMSMaterialsSetting::save_pa_profile_selection`).
    Dual-Nozzle IDEX: Ext-L requires `ams_id: 254` / `tray_id: 254`; Ext-R requires
    `ams_id: 255` / `tray_id: 255`. **Warning:** targeting the wrong address for
    Ext-R on IDEX machines mis-routes the pressure advance profile to the left
    carriage (Ext-L) EEPROM, leaving the primary right carriage completely
    uncalibrated.

  The filament's essential description is the named [`FilamentSpec`](ams/index.md#filamentspec); the genuinely
  optional fields (color, sub-brand, long setting id) are `with_*` methods. Named fields
  rather than positional arguments because the temperature bounds were adjacent `u32`s,
  transposable without a compile error on a command whose failures are already silent.

  Unset optional fields: an empty color, a `"{material} Basic"` sub-brand, and no
  `setting_id` on the wire.

- <span id="print-with-sub-brands"></span>`fn with_sub_brands(self, sub_brands: &str) -> Self`

  Overrides the sub-brand label (default `"{material} Basic"`). Case is meaningful and is left alone.

- <span id="print-with-color"></span>`fn with_color(self, color_hex: &str) -> Result<Self, Error>` — [`Error`](../../error/index.md#error)

  Sets the tray color from `RRGGBB` or `RRGGBBAA` hex, optionally `#`-prefixed.

  Normalized to the 8-digit uppercase form the firmware stores: a 6-digit color gets an
  opaque `FF` alpha, and lowercase digits are uppercased. The printer parses lowercase hex
  letters in `tray_color` as `0` and the corruption is silent: the `ams_filament_setting`
  ack echoes the value that was sent and reports `result: "success"`, and only the next
  AMS push status reveals it (measured on a P1S running firmware `01.10.00.00` —
  `09ff00ff` stored as `09000000`, `090000FF` intact).

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) for anything that isn't 6 or 8 hex digits.

- <span id="print-with-color-list"></span>`fn with_color_list(self, color_hex: &str) -> Result<Self, Error>` — [`Error`](../../error/index.md#error)

  Sets one colour as [`with_color`](#print) does, and also as a one-entry `cols` list.

  For a printer that sets `fun2` bit 23, which ignores `tray_color` alone: sends
  `cols: [tray_color]` with `ctype` `2` (single), as BambuStudio's
  `AMSMaterialsSetting::on_select_ok` does. `PrinterClient::set_tray_filament` picks between
  the two methods.

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) for anything that isn't 6 or 8 hex digits.

- <span id="print-with-setting-id"></span>`fn with_setting_id(self, setting_id: &str) -> Self`

  Attaches the full preset identifier, which is a separate wire field from
  `tray_info_idx` and is omitted entirely when not set.

  Pass the long form here — `"GFSL05_07"`, or a `"PF"`-prefixed id — and keep the short
  code in [`FilamentSpec::preset`](ams/index.md#filamentspec). See
  [`AmsFilamentSettingPayload::tray_info_idx`](ams/index.md#amsfilamentsettingpayload) for what the printer does when a long id is
  put in the short field instead.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(operation: AmsControlOp, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`AmsControlOp`](ams/index.md#amscontrolop), [`ClampedTaskId`](#clampedtaskid)

  Builds an `ams_control` request for `operation`.

- <span id="print-resume-dont-remind"></span>`fn resume_dont_remind(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `resume` that also asks the printer not to remind about this fault again.

  This is the AMS error dialog's "Ignore. Don't Remind Next Time" button (BambuStudio
  `DeviceErrorDialog.cpp` `on_button_click`, `AMS_RESUME_REMIND`): `param: "resume"` with
  `mc_remind_disable: true`. Unlike `command_dont_remind_next_time`, it needs no entry from
  Bambu's cloud HMS dictionary, so it is the LAN-reachable way to silence an AMS error.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(ams_id: i32, slot_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds an `ams_get_rfid` request.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(ams_id: i32, slot_id: i32, total: i32, remain: i32, sequence_id: impl Into<ClampedTaskId>) -> Result<Self, Error>` — [`ClampedTaskId`](#clampedtaskid), [`Error`](../../error/index.md#error)

  Builds a `set_filament_weight` request after BambuStudio's `DevFilamentWeight::Validate`.

  The rules, in BambuStudio's order: `remain` must not exceed `total`; `remain` and `total`
  must each be `1..=10000` ([`FILAMENT_WEIGHT_MIN_GRAMS`](ams/index.md#filament-weight-min-grams)..=[`FILAMENT_WEIGHT_MAX_GRAMS`](ams/index.md#filament-weight-max-grams)).
  BambuStudio drops an invalid pair without sending, and so does this.

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) for a pair that breaks a rule above.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-read-all"></span>`fn read_all(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request reading every slot of the unit at `ams_id` now (`mode: 1`).

  This is `command_ams_read_all(ams_id, 1)`, which BambuStudio's device page and its
  "Sync machine info" refresh send to each AMS 3P unit.

- <span id="print-auto-refresh"></span>`fn auto_refresh(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds the automatic refresh request, `mode: 0`, as `DevAmsRfidRefreshCtrl::PublishAutoRefresh` sends.

  BambuStudio sends it only to an AMS 3P whose `info` bit 32 is set, when its
  "filament tab auto read RFID" option is on and the printer is idle.

- <span id="print-probe"></span>`fn probe(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds the probe, `mode: 0` with `try: true`, as `DevAmsRfidRefreshCtrl::PublishProbe` sends.

  BambuStudio reads the reply's `result` (`"success"` means a refresh is needed, `"fail"`
  that none is) and ignores anything else.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(startup_read_option: bool, tray_read_option: bool, calibrate_remain_flag: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request setting the three base options, leaving `filament_tab_auto_read_rfid` off the wire.

- <span id="print-with-filament-tab-auto-read-rfid"></span>`fn with_filament_tab_auto_read_rfid(self, enabled: bool) -> Self`

  Adds `filament_tab_auto_read_rfid`, which BambuStudio sends only for that checkbox.

  Which units honour it is `info` bit 32 of the AMS unit (`DevAms::SupportsFilamentTabAutoReadRfid`);
  the printer-wide `print.cfg` bit 54 reports its current value, not support.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-load"></span>`fn load(ams_id: u8, slot_id: u8, temps: ChangeTemps, extruder_id: Option<u8>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ChangeTemps`](ams/index.md#changetemps), [`ClampedTaskId`](#clampedtaskid)

  Builds a request loading slot `slot_id` of the unit at wire address `ams_id`.

  `target` is derived, never caller-supplied, per BambuStudio's
  `command_ams_change_filament` (`DeviceManager.cpp`): the `ams_id` itself for
  any unit at wire address 16 or above (an A2L's AMS Lite, AMS-HT, an external spool), or
  the flat global tray (`ams_id * 4 + slot_id`) for a standard unit. A caller-supplied
  `target` that didn't match was a real hardware misconfiguration risk (`07FF_8012` class);
  it mirrored `slot_id` only coincidentally, for `ams_id: 0`.

  `ams_id` is the *wire* address — an A2L's AMS Lite is `16` here, not the `6` telemetry
  reports. `PrinterClient::change_filament` validates the address and converts it.

  Pass `extruder_id: None` on any printer without a Filament Track Switch — see
  [`AmsChangeFilamentPayload::extruder_id`](ams/index.md#amschangefilamentpayload) for why an FTS machine requires it.

- <span id="print-unload"></span>`fn unload(ams_id: u8, temps: ChangeTemps, extruder_id: Option<u8>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ChangeTemps`](ams/index.md#changetemps), [`ClampedTaskId`](#clampedtaskid)

  Builds a request unloading (retracting) the filament fed from the unit at wire address `ams_id`.

  `slot_id` and `target` are both the `255` unload sentinel, as in BambuStudio.

- <span id="print-unload-slot"></span>`fn unload_slot(ams_id: u8, slot: u8, temps: ChangeTemps, extruder_id: Option<u8>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ChangeTemps`](ams/index.md#changetemps), [`ClampedTaskId`](#clampedtaskid)

  Builds a request unloading `slot` of a rack AMS unit (the AMS 3H) at wire address `ams_id`.

  Sends `target: 255` and `slot_id: 255 - slot`, the encoding BambuStudio's web device page
  uses for a real AMS slot (`PageFilament.cpp` `s_command_unload_filament`,
  `ViewModelActions.cpp` `command_unload_slot`); a plain `slot_id: 255` is read as "unload
  whatever is loaded" and does not retract that slot's feeder. Which models besides the H3C
  need this encoding is unrecorded; every other unit and external spools use
  [`unload`](#print). A slot past the unit's own is the caller's to refuse, as
  `PrinterClient` does.

- <span id="print-without-temper-check"></span>`fn without_temper_check(self) -> Self`

  Sets `temper_check: false`, so the printer skips its chamber-temperature check.

  See [`AmsChangeFilamentPayload::temper_check`](ams/index.md#amschangefilamentpayload) for what BambuStudio's check compares and
  when it sends this. Wire framing is unverified on hardware.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-load"></span>`fn load(slots: &[(u8, u8)], sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request loading each `(wire ams_id, local slot)` in `slots`, sent as the plain slot.

  Mirrors BambuStudio's `MachineObject::command_multi_slot_ams_change_filament`
  (`DeviceManager.cpp`), which falls back to `ams_change_filament` for a single slot; this
  builder does not, so a caller with one slot should use [`AmsChangeFilamentRequest`](ams/index.md#amschangefilamentrequest).

  **Wire framing is unverified on hardware.** See [`unload`](#print) for the two
  shapes seen upstream.

- <span id="print-unload"></span>`fn unload(slots: &[(u8, u8)], sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request unloading each `(wire ams_id, local slot)` in `slots`.

  Each `slot_id` is `255 - slot` for a rack unit
  (`is_rack_unit_id` in `src/ams/ids.rs`: `32` and `33`) and the plain `255`
  sentinel for any other unit, as BambuStudio's `command_multi_slot_ams_change_filament`
  encodes it.

  The shape is BambuStudio's: `command`, `sequence_id`, `is_load` and `request_array`, plus
  `temper_check` only when [`without_temper_check`](#print) is called.
  The H3C's own touchscreen "Unload All", captured by bambuddy (`CAPTURED_UNLOAD_ALL` in
  `test_h3c_ams3h.py`), also adds `soft_temp: 0` to every entry and at the top level, and an
  explicit `temper_check: true`. This builder sends Studio's shape, not the touchscreen's.

  **Wire framing is unverified on hardware.**

- <span id="print-without-temper-check"></span>`fn without_temper_check(self) -> Self`

  Sets `temper_check: false`, so the printer skips its chamber-temperature check.

  See [`AmsChangeFilamentPayload::temper_check`](ams/index.md#amschangefilamentpayload).

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-start"></span>`fn start(ams_id: i32, params: DryingParams, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`DryingParams`](ams/index.md#dryingparams), [`ClampedTaskId`](#clampedtaskid)

  Builds a request starting a drying cycle on the unit at `ams_id`.

- <span id="print-start-on-ht-module"></span>`fn start_on_ht_module(ams_id: i32, params: DryingParams, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`DryingParams`](ams/index.md#dryingparams), [`ClampedTaskId`](#clampedtaskid)

  Builds a request starting a drying cycle on the `ht` module hosted by the AMS at `ams_id`.

  Adds `is_ht: 1` and forces `zone_id` to `0` whatever `params.zone_id` holds, as
  BambuStudio's `DevDryer::FillCommandTarget` does for a module. Wire framing unverified on
  hardware.

- <span id="print-stop-on-ht-module"></span>`fn stop_on_ht_module(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request stopping the drying cycle on the `ht` module hosted by the AMS at `ams_id`.

  A stop carries no `zone_id` but does carry `is_ht: 1` (`DevDryer::CtrlStopDrying` calls
  `FillCommandTarget` with no zone). Wire framing unverified on hardware.

- <span id="print-stop"></span>`fn stop(ams_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request stopping the drying cycle on the unit at `ams_id`.

  Mirrors BambuStudio's `DevDryer::CtrlStopDrying` (`DevDryer.cpp`): every field
  but the unit and mode zeroed.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-reset"></span>`fn reset(group_tag: &str, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a reset of the group named `group_tag` (`RefillInfo[].tag`).

  BambuStudio's comment says it drops the manually added members only, keeping the ones
  the printer linked itself.

- <span id="print-edit"></span>`fn edit(pos: RefillSlot, to_pos: RefillSlot, as_head: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`RefillSlot`](../../types/telemetry/refill/index.md#refillslot), [`ClampedTaskId`](#clampedtaskid)

  Builds an edit linking `pos` to `to_pos`, making `pos` the chain's head when `as_head`.

  BambuStudio's conventions (`DevFilaAutoRefillMgr`): `pos == to_pos` with `as_head` opens a
  new chain on that slot, `pos == to_pos` without it unlinks the slot, and `as_head` false
  with two slots appends `to_pos` after `pos`.

- <span id="print-edit-by-queue"></span>`fn edit_by_queue(head: RefillSlot, members: &[RefillSlot], sequence_id: impl Into<ClampedTaskId>) -> Self` — [`RefillSlot`](../../types/telemetry/refill/index.md#refillslot), [`ClampedTaskId`](#clampedtaskid)

  Builds the version 1 edit that creates a group in one shot: `head` in `to_pos`, `members` in a `pos` array.

  BambuStudio's `CtrlEditByQuene` (its spelling), used for a group of more than one slot.

- <span id="print-query"></span>`fn query(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds the query for the slots that may start a group.

- <span id="print-query-next"></span>`fn query_next(to: RefillSlot, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`RefillSlot`](../../types/telemetry/refill/index.md#refillslot), [`ClampedTaskId`](#clampedtaskid)

  Builds the query for the slots that may join a group once `to` has been picked.

- <span id="print-new"></span>`fn new(command: StandardCommand, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`StandardCommand`](control/index.md#standardcommand), [`ClampedTaskId`](#clampedtaskid)

  Builds a request for `command`.

- <span id="print-pause"></span>`fn pause(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `pause` request.

- <span id="print-resume"></span>`fn resume(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `resume` request.

- <span id="print-stop"></span>`fn stop(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `stop` request.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(object_indices: Vec<u32>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `skip_objects` request from a list of object indices to skip.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `clean_print_error` request.

- <span id="print-ignore"></span>`fn ignore(error_code: u32, job_id: Option<&str>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds an `ignore` request: skip the next re-check of `error_code` and resume.

  Unlike a plain `resume` ("fixed it, re-check"), this stops a fault such as a wrong build
  plate from being re-detected and re-pausing the print a second later (bambuddy #1869).

  `job_id` is the running job's id, or `None` when no telemetry has carried one yet.

- <span id="print-resume"></span>`fn resume(error_code: u32, job_id: Option<&str>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds an error-aware `resume` request, the form BambuStudio's error dialog sends.

- <span id="print-stop"></span>`fn stop(error_code: u32, job_id: Option<&str>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds an error-aware `stop` request, the form BambuStudio's error dialog sends.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(error_code: u32, scope: IdleIgnoreScope, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`IdleIgnoreScope`](control/index.md#idleignorescope), [`ClampedTaskId`](#clampedtaskid)

  Builds an `idle_ignore` request dismissing `error_code` for `scope`.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(option_bitmask: u32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `calibration` request from a capability option bitmask.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(speed: PrintSpeed, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`PrintSpeed`](../../types/control/index.md#printspeed), [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_speed` request for `speed`.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(extruder_index: i32, length: i32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `set_extrusion_length` request.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(gcode_line: &str, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Creates a request envelope wrapping a raw G-code payload.

  Ensures the line ends with a newline (`\n`), appending one only if missing, so the
  printer's stream parser sees the end-of-command boundary.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(mode: AirductMode, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`AirductMode`](hardware/index.md#airductmode), [`ClampedTaskId`](#clampedtaskid)

  Builds a `set_airduct` request for the given damper mode.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request enabling or disabling notification sounds.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request enabling or disabling step-loss auto-recovery.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request enabling or disabling Filament Backup.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request enabling or disabling filament tangle detection.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request enabling or disabling nozzle blob detection.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(mode: NozzleBlobDetectMode, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`NozzleBlobDetectMode`](../../types/control/index.md#nozzleblobdetectmode), [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request setting the smart nozzle blob detection mode.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request enabling or disabling air-printing detection.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request enabling or disabling the detection.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(mode: AirPurificationMode, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`AirPurificationMode`](../../types/control/index.md#airpurificationmode), [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_option` request setting the end-of-print air purification mode.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `set_against_continued_heating_mode` request.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(mode: BuzzerMode, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`BuzzerMode`](../../types/control/index.md#buzzermode), [`ClampedTaskId`](#clampedtaskid)

  Builds a `buzzer_ctrl` request for the given alarm mode.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-air-purifier"></span>`fn air_purifier(gear: PurifierGear, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`PurifierGear`](hardware/index.md#purifiergear), [`ClampedTaskId`](#clampedtaskid)

  Builds a `part_control` request setting the air purifier's gear.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-from-config"></span>`fn from_config(config: &PrintJobConfig, sequence_id: impl Into<ClampedTaskId>, model: PrinterModel) -> Self` — [`PrintJobConfig`](print_job/index.md#printjobconfig), [`ClampedTaskId`](#clampedtaskid), [`PrinterModel`](../../models/index.md#printermodel)

  Constructs a print job request from a `PrintJobConfig`, model, and sequence ID.

  `nozzle_offset_cali` is gated on the model's `supports_nozzle_offset_calibration()`
  quirk as a hard ceiling, not a default: it is `Auto` on IDEX and tool-changer
  platforms when the caller left it `None`, and forced off on every
  single-nozzle model even when the caller explicitly asked for it — the printer has no
  second carriage to calibrate.

  `ams_mapping` and `ams_mapping2` are cut to 32 entries when every later one is unmapped: an
  H3C or H2D sent a longer array hangs at the start of the print
  (`reference/05_materials_ams.md`, "At most 32 entries"). A mapping that names a tray past
  the 32nd entry is **not** cut, since that would drop a filament;
  [`start_print`](../../client/index.md#printerclient) refuses it, so a caller that
  builds the request itself must check for it.

  **Polymorphic Warning [REF-MQTT-LIFECYCLE]:**
  `use_ams` is serialized strictly as a JSON boolean. On dual-nozzle IDEX systems,
  serializing this field as an integer (e.g., `1` / `0`) causes the printer's JSON engine
  to treat the value as the physical carriage index (Target nozzle 1) instead of material
  routing parameters.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-v1"></span>`fn v1(plate: &PlateFilaments, sequence_id: impl Into<ClampedTaskId>) -> Option<Self>` — [`PlateFilaments`](../../ftps/project/index.md#platefilaments), [`ClampedTaskId`](#clampedtaskid)

  Builds a version 1 request from the plate's `<nozzle>` elements, `None` when it has none.

  BambuStudio's `CtrlGetAutoNozzleMappingV1`: one `group_info` entry per distinct group id,
  in order. An entry with an empty diameter is skipped, and so is one whose volume type
  BambuStudio can't name here (`TPU285`, `Hybrid`). The first nozzle of a group decides
  whether the group is skipped.

- <span id="print-v0"></span>`fn v0(input: &AutoNozzleMappingV0Input<'_>, sequence_id: impl Into<ClampedTaskId>) -> Option<Self>` — [`AutoNozzleMappingV0Input`](print_job/index.md#autonozzlemappingv0input), [`ClampedTaskId`](#clampedtaskid)

  Builds a version 0 request, `None` where BambuStudio sends nothing.

  BambuStudio's `CtrlGetAutoNozzleMappingV0`. Nothing is sent when no `<nozzle>` is on the
  right extruder (`extruder_id` 2), or when the AMS mapping is empty. A filament id outside
  `1..=32` is left out of `ams_mapping` and `fila_info`, and out of `filament_seq`.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-new"></span>`fn new(from: RackPosition, to: RackPosition, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`RackPosition`](rack/index.md#rackposition), [`ClampedTaskId`](#clampedtaskid)

  Builds a `nozzle_exchange` request that leaves the printer's chamber-temperature check on.

- <span id="print-new-skipping-temper-check"></span>`fn new_skipping_temper_check(from: RackPosition, to: RackPosition, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`RackPosition`](rack/index.md#rackposition), [`ClampedTaskId`](#clampedtaskid)

  Builds a `nozzle_exchange` request carrying `temper_check: false`.

  That skips the printer's own check that the chamber is cool enough to take a hotend that
  still has filament at its inlet. BambuStudio sends it only after the user has confirmed
  past its own warning.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-direct"></span>`fn direct(position: DirectRackPosition, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`DirectRackPosition`](rack/index.md#directrackposition), [`ClampedTaskId`](#clampedtaskid)

  Builds a request to move a directly connected rack (H3C, P3C).

- <span id="print-ab"></span>`fn ab(position: AbRackPosition, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`AbRackPosition`](rack/index.md#abrackposition), [`ClampedTaskId`](#clampedtaskid)

  Builds a request to move the H2C's AB rack.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-dock"></span>`fn dock(dock: u8, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request for rack dock `dock`, counted from `0`.

- <span id="print-all"></span>`fn all(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request for every hotend.

- <span id="print-const-command"></span>`const COMMAND: &'static str`

- <span id="print-dock"></span>`fn dock(dock: u8, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request for rack dock `dock`, counted from `0`.

- <span id="print-all"></span>`fn all(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a request for every hotend, with `mode: 1`.

#### Trait Implementations

##### `impl<P: clone::Clone> Clone for Print<P>`

- <span id="print-clone"></span>`fn clone(&self) -> Print<P>` — [`Print`](#print)

##### `impl<P: fmt::Debug> Debug for Print<P>`

- <span id="print-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl<P> Serialize for Print<P>`

- <span id="print-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `Pushing<P>`

```rust
struct Pushing<P> {
    pub pushing: P,
}
```

The `pushing` namespace envelope a command payload is published in.

#### Fields

- **`pushing`**: `P`

  The payload, serialized under `pushing`.

#### Implementations

- <span id="pushing-const-command"></span>`const COMMAND: &'static str`

- <span id="pushing-new"></span>`fn new(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `pushall` request.

#### Trait Implementations

##### `impl<P: clone::Clone> Clone for Pushing<P>`

- <span id="pushing-clone"></span>`fn clone(&self) -> Pushing<P>` — [`Pushing`](#pushing)

##### `impl<P: fmt::Debug> Debug for Pushing<P>`

- <span id="pushing-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl<P> Serialize for Pushing<P>`

- <span id="pushing-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `System<P>`

```rust
struct System<P> {
    pub system: P,
}
```

The `system` namespace envelope a command payload is published in.

#### Fields

- **`system`**: `P`

  The payload, serialized under `system`.

#### Implementations

- <span id="system-const-command"></span>`const COMMAND: &'static str`

- <span id="system-close-print-error"></span>`fn close_print_error(error_code: u32, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `uiop` request closing the dialog for `error_code`.

- <span id="system-const-command"></span>`const COMMAND: &'static str`

- <span id="system-new"></span>`fn new(node: LedNode, turn_on: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`LedNode`](../../types/control/index.md#lednode), [`ClampedTaskId`](#clampedtaskid)

  Builds a simple on/off `ledctrl` request for `node`.

- <span id="system-new-flashing"></span>`fn new_flashing(node: LedNode, timing: FlashTiming, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`LedNode`](../../types/control/index.md#lednode), [`FlashTiming`](hardware/index.md#flashtiming), [`ClampedTaskId`](#clampedtaskid)

  Builds a flashing-mode request (`led_mode: "flashing"`) with explicit timing [REF-MQTT-LIFECYCLE].

- <span id="system-const-command"></span>`const COMMAND: &'static str`

- <span id="system-new"></span>`fn new(mode: DoorOpenCheck, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`DoorOpenCheck`](../../types/control/index.md#dooropencheck), [`ClampedTaskId`](#clampedtaskid)

  Builds a `set_door_stat` request.

- <span id="system-const-command"></span>`const COMMAND: &'static str`

- <span id="system-new"></span>`fn new(store: bool, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `print_cache_set` request.

- <span id="system-const-command"></span>`const COMMAND: &'static str`

- <span id="system-new"></span>`fn new(unix_seconds: u64, micros: u32, utc_offset_minutes: i32, sequence_id: impl Into<ClampedTaskId>) -> Result<Self, Error>` — [`ClampedTaskId`](#clampedtaskid), [`Error`](../../error/index.md#error)

  Builds an `sntp` request for the given Unix time and the UTC offset in effect now.

  `src` is `1`, BambuStudio's value and the only documented one; `path` is `2` (LAN only).
  The offset must be the one in force at `unix_seconds`, daylight saving included: the
  printer stores it as a plain offset.

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) when `micros` is 1,000,000 or more, or when
  `utc_offset_minutes` is outside -12:00 to +14:00.

- <span id="system-const-command"></span>`const COMMAND: &'static str`

- <span id="system-new"></span>`fn new(sequence_id: impl Into<ClampedTaskId>) -> Self` — [`ClampedTaskId`](#clampedtaskid)

  Builds a `get_access_code` request.

#### Trait Implementations

##### `impl<P: clone::Clone> Clone for System<P>`

- <span id="system-clone"></span>`fn clone(&self) -> System<P>` — [`System`](#system)

##### `impl<P: fmt::Debug> Debug for System<P>`

- <span id="system-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl<P> Serialize for System<P>`

- <span id="system-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `Xcam<P>`

```rust
struct Xcam<P> {
    pub xcam: P,
}
```

The `xcam` namespace envelope a command payload is published in.

#### Fields

- **`xcam`**: `P`

  The payload, serialized under `xcam`.

#### Implementations

- <span id="xcam-const-command"></span>`const COMMAND: &'static str`

- <span id="xcam-new"></span>`fn new(module: XcamModule, enable: bool, sensitivity: Option<XcamHaltSensitivity>, sequence_id: impl Into<ClampedTaskId>) -> Self` — [`XcamModule`](../../types/control/index.md#xcammodule), [`XcamHaltSensitivity`](../../types/control/index.md#xcamhaltsensitivity), [`ClampedTaskId`](#clampedtaskid)

  Builds an `xcam_control_set` request.

#### Trait Implementations

##### `impl<P: clone::Clone> Clone for Xcam<P>`

- <span id="xcam-clone"></span>`fn clone(&self) -> Xcam<P>` — [`Xcam`](#xcam)

##### `impl<P: fmt::Debug> Debug for Xcam<P>`

- <span id="xcam-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl<P> Serialize for Xcam<P>`

- <span id="xcam-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsControlOp`

```rust
enum AmsControlOp {
    Resume,
    Pause,
    Reset,
    Done,
    Abort,
}
```

An `ams_control` operation on the AMS feed mechanism.

#### Variants

- **`Resume`**

  Resume feeding (`resume`).

- **`Pause`**

  Pause feeding (`pause`).

- **`Reset`**

  Reset the feed state (`reset`).

- **`Done`**

  Confirm that the filament came out of the nozzle (`done`).

- **`Abort`**

  Abandon the filament change in progress (`abort`).

#### Implementations

- <span id="amscontrolop-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The wire `param` value.

#### Trait Implementations

##### `impl Clone for AmsControlOp`

- <span id="amscontrolop-clone"></span>`fn clone(&self) -> AmsControlOp` — [`AmsControlOp`](ams/index.md#amscontrolop)

##### `impl Copy for AmsControlOp`

##### `impl Debug for AmsControlOp`

- <span id="amscontrolop-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsControlOp`

##### `impl Hash for AmsControlOp`

- <span id="amscontrolop-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AmsControlOp`

- <span id="amscontrolop-partialeq-eq"></span>`fn eq(&self, other: &AmsControlOp) -> bool` — [`AmsControlOp`](ams/index.md#amscontrolop)

### `AmsUserOption`

```rust
enum AmsUserOption {
    ReadOnStartup,
    ReadOnInsert,
    UpdateRemaining,
}
```

One of the AMS options `ams_user_setting` carries.

#### Variants

- **`ReadOnStartup`**

  Read RFID tags when the printer starts (`startup_read_option`).

- **`ReadOnInsert`**

  Read the RFID tag when a spool is inserted (`tray_read_option`).

- **`UpdateRemaining`**

  Update the remaining filament capacity (`calibrate_remain_flag`).

#### Trait Implementations

##### `impl Clone for AmsUserOption`

- <span id="amsuseroption-clone"></span>`fn clone(&self) -> AmsUserOption` — [`AmsUserOption`](ams/index.md#amsuseroption)

##### `impl Copy for AmsUserOption`

##### `impl Debug for AmsUserOption`

- <span id="amsuseroption-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsUserOption`

##### `impl Hash for AmsUserOption`

- <span id="amsuseroption-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AmsUserOption`

- <span id="amsuseroption-partialeq-eq"></span>`fn eq(&self, other: &AmsUserOption) -> bool` — [`AmsUserOption`](ams/index.md#amsuseroption)

### `RefillBlockCode`

```rust
enum RefillBlockCode {
    EmptySlot,
    InvalidFeedChannel,
    ToolheadDisconnected,
    ToolheadIsNotNozzle,
    ToolRackSlotNotCalibrated,
    FilamentNotLoadedToExtruder,
    HiddenByNozzleExclusion,
    FilamentIdentityUnavailable,
    AlreadyInAnotherChain,
    AutoAssignedToAnotherChain,
    SourceFilamentTagUnknown,
    DuplicateTargetPosition,
    NozzleDiameterMismatch,
    NozzleFlowMismatch,
    CustomFilamentNotFound,
    FilamentCategoryMismatch,
    SupportPropertyMismatch,
    NozzleNotCalibrated,
    FilamentSubtypeMismatch,
    VisibleLayerLines,
    NozzleInfoUnknown,
    Unknown(i32),
}
```

Why a query reported a slot as blocked (BambuStudio `DevFilaRefillBlockCode`).

#### Variants

- **`EmptySlot`**

  `1`: the slot is empty.

- **`InvalidFeedChannel`**

  `2`: the feed channel is invalid.

- **`ToolheadDisconnected`**

  `3`: the toolhead is disconnected.

- **`ToolheadIsNotNozzle`**

  `4`: the toolhead is not a nozzle.

- **`ToolRackSlotNotCalibrated`**

  `5`: the tool-rack slot is not calibrated.

- **`FilamentNotLoadedToExtruder`**

  `6`: the filament is not loaded to the extruder.

- **`HiddenByNozzleExclusion`**

  `7`: hidden by a nozzle exclusion.

- **`FilamentIdentityUnavailable`**

  `8`: the filament identity is unavailable.

- **`AlreadyInAnotherChain`**

  `9`: the slot is already in another chain.

- **`AutoAssignedToAnotherChain`**

  `10`: the printer assigned the slot to another chain itself.

- **`SourceFilamentTagUnknown`**

  `20`: the source filament's tag is unknown.

- **`DuplicateTargetPosition`**

  `21`: the target position is duplicated.

- **`NozzleDiameterMismatch`**

  `22`: the nozzle diameter differs.

- **`NozzleFlowMismatch`**

  `23`: the nozzle flow differs.

- **`CustomFilamentNotFound`**

  `24`: the custom filament was not found.

- **`FilamentCategoryMismatch`**

  `25`: the filament category differs.

- **`SupportPropertyMismatch`**

  `26`: the support property differs.

- **`NozzleNotCalibrated`**

  `27`: the nozzle is not calibrated (a warning).

- **`FilamentSubtypeMismatch`**

  `28`: the filament subtype differs (a warning).

- **`VisibleLayerLines`**

  `29`: layer lines would be visible (a warning).

- **`NozzleInfoUnknown`**

  `30`: the nozzle information is unknown.

- **`Unknown`**

  A code BambuStudio has no name for; it classifies it as disabling.

#### Implementations

- <span id="refillblockcode-from-code"></span>`const fn from_code(code: i32) -> Self`

  Maps a wire `block` other than `0` (which means available and is never reported as blocked).

- <span id="refillblockcode-code"></span>`const fn code(self) -> i32`

  The wire `block`.

- <span id="refillblockcode-level"></span>`const fn level(self) -> RefillBlockLevel` — [`RefillBlockLevel`](ams/index.md#refillblocklevel)

  How BambuStudio classifies the code: `27..=29` warn, every other reported code disables.

#### Trait Implementations

##### `impl Clone for RefillBlockCode`

- <span id="refillblockcode-clone"></span>`fn clone(&self) -> RefillBlockCode` — [`RefillBlockCode`](ams/index.md#refillblockcode)

##### `impl Copy for RefillBlockCode`

##### `impl Debug for RefillBlockCode`

- <span id="refillblockcode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillBlockCode`

##### `impl Hash for RefillBlockCode`

- <span id="refillblockcode-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RefillBlockCode`

- <span id="refillblockcode-partialeq-eq"></span>`fn eq(&self, other: &RefillBlockCode) -> bool` — [`RefillBlockCode`](ams/index.md#refillblockcode)

### `RefillBlockLevel`

```rust
enum RefillBlockLevel {
    Available,
    Warning,
    Disabled,
}
```

How a blocked slot may still be used when building a group (BambuStudio `DevFilaRefillBlockLevel`).

#### Variants

- **`Available`**

  Nothing blocks the slot.

- **`Warning`**

  The slot may be used after a warning.

- **`Disabled`**

  The slot may not be used.

#### Trait Implementations

##### `impl Clone for RefillBlockLevel`

- <span id="refillblocklevel-clone"></span>`fn clone(&self) -> RefillBlockLevel` — [`RefillBlockLevel`](ams/index.md#refillblocklevel)

##### `impl Copy for RefillBlockLevel`

##### `impl Debug for RefillBlockLevel`

- <span id="refillblocklevel-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillBlockLevel`

##### `impl Hash for RefillBlockLevel`

- <span id="refillblocklevel-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl Ord for RefillBlockLevel`

- <span id="refillblocklevel-ord-cmp"></span>`fn cmp(&self, other: &RefillBlockLevel) -> cmp::Ordering` — [`RefillBlockLevel`](ams/index.md#refillblocklevel)

##### `impl PartialEq for RefillBlockLevel`

- <span id="refillblocklevel-partialeq-eq"></span>`fn eq(&self, other: &RefillBlockLevel) -> bool` — [`RefillBlockLevel`](ams/index.md#refillblocklevel)

##### `impl PartialOrd for RefillBlockLevel`

- <span id="refillblocklevel-partialord-partial-cmp"></span>`fn partial_cmp(&self, other: &RefillBlockLevel) -> option::Option<cmp::Ordering>` — [`RefillBlockLevel`](ams/index.md#refillblocklevel)

### `RefillPos`

```rust
enum RefillPos {
    One(u16),
    Many(Vec<u16>),
}
```

A `refill` command's `pos`: one packed slot, or the members of a group created in one shot.

#### Variants

- **`One`**

  One packed slot, `(ams_id << 8) | slot_id`.

- **`Many`**

  The packed slots that follow the head of a group created by version 1.

#### Trait Implementations

##### `impl Clone for RefillPos`

- <span id="refillpos-clone"></span>`fn clone(&self) -> RefillPos` — [`RefillPos`](ams/index.md#refillpos)

##### `impl Debug for RefillPos`

- <span id="refillpos-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillPos`

##### `impl PartialEq for RefillPos`

- <span id="refillpos-partialeq-eq"></span>`fn eq(&self, other: &RefillPos) -> bool` — [`RefillPos`](ams/index.md#refillpos)

##### `impl Serialize for RefillPos`

- <span id="refillpos-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillResult`

```rust
enum RefillResult {
    Success,
    SuccessWithWarning,
    RequestParseFailed,
    AutoRefillDisabled,
    InvalidArgument,
    SlotNotOperable,
    EmptySlot,
    HeadConfigureFailed,
}
```

The integer `result` a `refill` reply carries (BambuStudio `DevFilaRefillAckResult`).

#### Variants

- **`Success`**

  `0`: done.

- **`SuccessWithWarning`**

  `1`: done, with a warning.

- **`RequestParseFailed`**

  `-1`: the printer could not parse the request.

- **`AutoRefillDisabled`**

  `-2`: the auto-refill switch is off.

- **`InvalidArgument`**

  `-3`: `pos`, `to_pos` or `group_tag` is invalid.

- **`SlotNotOperable`**

  `-4`: the slot cannot be operated.

- **`EmptySlot`**

  `-5`: the slot is empty.

- **`HeadConfigureFailed`**

  `-6`: the group head or target chain could not be configured.

#### Implementations

- <span id="refillresult-from-code"></span>`const fn from_code(code: i32) -> Option<Self>`

  Maps a wire `result`, or `None` for a code BambuStudio doesn't know.

- <span id="refillresult-code"></span>`const fn code(self) -> i32`

  The wire `result`.

- <span id="refillresult-is-success"></span>`const fn is_success(self) -> bool`

  Whether the printer accepted the command: `0` and `1`.

- <span id="refillresult-message"></span>`const fn message(self) -> &'static str`

  BambuStudio's own wording for the code.

#### Trait Implementations

##### `impl Clone for RefillResult`

- <span id="refillresult-clone"></span>`fn clone(&self) -> RefillResult` — [`RefillResult`](ams/index.md#refillresult)

##### `impl Copy for RefillResult`

##### `impl Debug for RefillResult`

- <span id="refillresult-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for RefillResult`

- <span id="refillresult-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for RefillResult`

##### `impl Hash for RefillResult`

- <span id="refillresult-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RefillResult`

- <span id="refillresult-partialeq-eq"></span>`fn eq(&self, other: &RefillResult) -> bool` — [`RefillResult`](ams/index.md#refillresult)

##### `impl ToString for RefillResult`

- <span id="refillresult-tostring-to-string"></span>`fn to_string(&self) -> String`

### `IdleIgnoreScope`

```rust
enum IdleIgnoreScope {
    Once,
    Permanent,
}
```

How long an `idle_ignore` dismissal lasts.

#### Variants

- **`Once`**

  Dismiss this occurrence only (`type: 0`).

- **`Permanent`**

  Never show this warning again (`type: 1`).

#### Trait Implementations

##### `impl Clone for IdleIgnoreScope`

- <span id="idleignorescope-clone"></span>`fn clone(&self) -> IdleIgnoreScope` — [`IdleIgnoreScope`](control/index.md#idleignorescope)

##### `impl Copy for IdleIgnoreScope`

##### `impl Debug for IdleIgnoreScope`

- <span id="idleignorescope-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for IdleIgnoreScope`

##### `impl Hash for IdleIgnoreScope`

- <span id="idleignorescope-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for IdleIgnoreScope`

- <span id="idleignorescope-partialeq-eq"></span>`fn eq(&self, other: &IdleIgnoreScope) -> bool` — [`IdleIgnoreScope`](control/index.md#idleignorescope)

### `StandardCommand`

```rust
enum StandardCommand {
    Pause,
    Resume,
    Stop,
    RefreshNozzle,
    CloseAirFilter,
    AutoStopAmsDry,
}
```

A print-lifecycle command that carries nothing but its name and `sequence_id` [REF-MQTT-LIFECYCLE].

#### Variants

- **`Pause`**

  Pause the running job (`pause`).

- **`Resume`**

  Resume a paused job (`resume`).

- **`Stop`**

  Stop the job (`stop`).

- **`RefreshNozzle`**

  Re-read the nozzle information (`refresh_nozzle`).

- **`CloseAirFilter`**

  Turn off air purification (`close_air_filt`).

- **`AutoStopAmsDry`**

  The error dialog's "stop drying" (`auto_stop_ams_dry`).

#### Implementations

- <span id="standardcommand-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The wire command name.

#### Trait Implementations

##### `impl Clone for StandardCommand`

- <span id="standardcommand-clone"></span>`fn clone(&self) -> StandardCommand` — [`StandardCommand`](control/index.md#standardcommand)

##### `impl Copy for StandardCommand`

##### `impl Debug for StandardCommand`

- <span id="standardcommand-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for StandardCommand`

##### `impl Hash for StandardCommand`

- <span id="standardcommand-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for StandardCommand`

- <span id="standardcommand-partialeq-eq"></span>`fn eq(&self, other: &StandardCommand) -> bool` — [`StandardCommand`](control/index.md#standardcommand)

### `AirductMode`

```rust
enum AirductMode {
    Cooling,
    Heating,
    Exhaust,
    FullCooling,
}
```

Airduct operating mode, the `modeId` of `set_airduct` [REF-MQTT-LIFECYCLE].

Values and names follow BambuStudio's `AIR_DUCT` enum (`DeviceCore/DevFan.h`), and the
variant docs quote its descriptions (`Widgets/FanControl.cpp`). The printer lists the modes it
offers in `device.airduct.modeList`.

#### Variants

- **`Cooling`**

  "Suitable for printing PLA/PETG/TPU materials and filters the chamber air."

- **`Heating`**

  "Suitable for printing ABS/ASA/PC/PA materials and circulates filters the chamber air."

- **`Exhaust`**

  Exhaust mode, which BambuStudio describes only by name.
  
  BambuStudio leaves it out of its mode list even when the printer reports it
  (`DevFan.cpp`, `/*STUDIO-12796*/`), for a reason it does not give. Sendable here, but a
  consumer offering modes to a user should consider hiding it as BambuStudio does.

- **`FullCooling`**

  "Strong cooling mode is suitable for printing PLA/TPU materials. In this mode, the printouts will be fully cooled."

#### Trait Implementations

##### `impl Clone for AirductMode`

- <span id="airductmode-clone"></span>`fn clone(&self) -> AirductMode` — [`AirductMode`](hardware/index.md#airductmode)

##### `impl Copy for AirductMode`

##### `impl Debug for AirductMode`

- <span id="airductmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AirductMode`

##### `impl PartialEq for AirductMode`

- <span id="airductmode-partialeq-eq"></span>`fn eq(&self, other: &AirductMode) -> bool` — [`AirductMode`](hardware/index.md#airductmode)

### `PurifierGear`

```rust
enum PurifierGear {
    Off,
    Silent,
    Standard,
    Max,
    Auto,
}
```

Air purifier (APS) fan speed, the `action` of `part_control` for module `aps` and the decoded `device.aps.gear`.

Values follow BambuStudio's `AIR_PURIFIER_GEAR` (`DeviceCore/DevAirPurifier.hpp`);
ha-bambulab's `pybambu/air_purifier.py` sends the same codes.

#### Variants

- **`Off`**

  Off (`0`).

- **`Silent`**

  Silent, low speed (`1`).

- **`Standard`**

  Standard, mid speed (`2`).

- **`Max`**

  Max, high speed (`3`).

- **`Auto`**

  Automatic (`15`).

#### Implementations

- <span id="purifiergear-code"></span>`const fn code(self) -> u8`

  The gear's numeric code, as reported in `device.aps.gear`.

- <span id="purifiergear-from-code"></span>`const fn from_code(code: i32) -> Option<Self>`

  Decodes a `device.aps.gear` value; `None` for a code BambuStudio doesn't define.

- <span id="purifiergear-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The `action` string sent on the wire: the decimal code, as BambuStudio's `std::to_string(gear)`.

#### Trait Implementations

##### `impl Clone for PurifierGear`

- <span id="purifiergear-clone"></span>`fn clone(&self) -> PurifierGear` — [`PurifierGear`](hardware/index.md#purifiergear)

##### `impl Copy for PurifierGear`

##### `impl Debug for PurifierGear`

- <span id="purifiergear-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PurifierGear`

##### `impl Hash for PurifierGear`

- <span id="purifiergear-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for PurifierGear`

- <span id="purifiergear-partialeq-eq"></span>`fn eq(&self, other: &PurifierGear) -> bool` — [`PurifierGear`](hardware/index.md#purifiergear)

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

- <span id="amsmappingtable-clone"></span>`fn clone(&self) -> AmsMappingTable` — [`AmsMappingTable`](print_job/index.md#amsmappingtable)

##### `impl Debug for AmsMappingTable`

- <span id="amsmappingtable-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsMappingTable`

##### `impl PartialEq for AmsMappingTable`

- <span id="amsmappingtable-partialeq-eq"></span>`fn eq(&self, other: &AmsMappingTable) -> bool` — [`AmsMappingTable`](print_job/index.md#amsmappingtable)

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

- <span id="amssource-clone"></span>`fn clone(&self) -> AmsSource` — [`AmsSource`](print_job/index.md#amssource)

##### `impl Debug for AmsSource`

- <span id="amssource-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsSource`

##### `impl PartialEq for AmsSource`

- <span id="amssource-partialeq-eq"></span>`fn eq(&self, other: &AmsSource) -> bool` — [`AmsSource`](print_job/index.md#amssource)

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
[`Auto`](print_job/index.md#bedtype) is what bambuddy's `start_print` and ha-bambulab's `PRINT_PROJECT_FILE`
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

- <span id="bedtype-clone"></span>`fn clone(&self) -> BedType` — [`BedType`](print_job/index.md#bedtype)

##### `impl Copy for BedType`

##### `impl Debug for BedType`

- <span id="bedtype-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for BedType`

- <span id="bedtype-default"></span>`fn default() -> BedType` — [`BedType`](print_job/index.md#bedtype)

##### `impl Eq for BedType`

##### `impl Hash for BedType`

- <span id="bedtype-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for BedType`

- <span id="bedtype-partialeq-eq"></span>`fn eq(&self, other: &BedType) -> bool` — [`BedType`](print_job/index.md#bedtype)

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

- <span id="calibrationmode-clone"></span>`fn clone(&self) -> CalibrationMode` — [`CalibrationMode`](print_job/index.md#calibrationmode)

##### `impl Copy for CalibrationMode`

##### `impl Debug for CalibrationMode`

- <span id="calibrationmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for CalibrationMode`

- <span id="calibrationmode-default"></span>`fn default() -> CalibrationMode` — [`CalibrationMode`](print_job/index.md#calibrationmode)

##### `impl Eq for CalibrationMode`

##### `impl PartialEq for CalibrationMode`

- <span id="calibrationmode-partialeq-eq"></span>`fn eq(&self, other: &CalibrationMode) -> bool` — [`CalibrationMode`](print_job/index.md#calibrationmode)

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
  
  `start_print` refuses a name in a folder. [`PrintJobConfig::for_file`](print_job/index.md#printjobconfig) starts a folder
  file listed through the file tunnel, or over FTPS on a model whose card mount is known.

- **`InternalStorage`**

  On internal storage, uploaded through the port-6000 file tunnel to `emmc`: `brtc://emmc/<name>`.
  
  The URL Bambu's own plugin sends after a tunnel upload to internal storage
  (open-bamboo-networking capture on a P2S), and the dispatch URL bambuddy records for H2,
  P2S and X2D jobs sent there (`print_storage.py`). Not yet sent by bambino to a printer.

- **`DevicePath`**

  A file the printer's file system listed through the file tunnel, on the given storage: `file://<absolute path>`.
  
  [`PrintJobConfig::for_file`](print_job/index.md#printjobconfig) sets it, and `job_filename` then holds the listed absolute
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
  
  [`PrintJobConfig::for_file`](print_job/index.md#printjobconfig) sets it for a file listed over FTPS, with `job_filename` the
  listed path. The card's mount point is the model's
  [`card_mount_path`](../../quirks/index.md#modelquirks), so on a P1S the url is
  `file:///sdcard/cache/x.3mf`. Measured on a P1S (`01.10.00.00`, #765): that form starts
  a file in `/cache` and one at the root, while `ftp://cache/x.3mf` and `ftp:///cache/x.3mf`
  raise `0500_4003` or `0500_C010` seconds after a `success` ack, because `ftp://` reaches
  only the card root. On a model without a known mount the url falls back to
  `ftp://<path>`, which is right only for a root file, so
  [`start_print`](../../client/index.md#printerclient) refuses a file in a folder there.

#### Trait Implementations

##### `impl Clone for JobFileLocation`

- <span id="jobfilelocation-clone"></span>`fn clone(&self) -> JobFileLocation` — [`JobFileLocation`](print_job/index.md#jobfilelocation)

##### `impl Copy for JobFileLocation`

##### `impl Debug for JobFileLocation`

- <span id="jobfilelocation-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for JobFileLocation`

- <span id="jobfilelocation-default"></span>`fn default() -> JobFileLocation` — [`JobFileLocation`](print_job/index.md#jobfilelocation)

##### `impl Eq for JobFileLocation`

##### `impl PartialEq for JobFileLocation`

- <span id="jobfilelocation-partialeq-eq"></span>`fn eq(&self, other: &JobFileLocation) -> bool` — [`JobFileLocation`](print_job/index.md#jobfilelocation)

### `NozzleRouting`

```rust
enum NozzleRouting {
    Rack(NozzleRack),
    Firmware(Vec<i32>),
}
```

How a print job's `nozzle_mapping` is chosen: the H2C's rack routing, or what the printer's firmware returned.

Set by [`PrintJobConfig::with_nozzle_rack`](print_job/index.md#printjobconfig) or [`PrintJobConfig::with_nozzle_mapping`](print_job/index.md#printjobconfig); the
last of the two called wins.

#### Variants

- **`Rack`**

  The H2C's rack routing, resolved by [`resolve_rack_nozzle_mapping`](print_job/index.md#resolve-rack-nozzle-mapping).

- **`Firmware`**

  A `mapping` the firmware returned for `get_auto_nozzle_mapping`, sent as `nozzle_mapping`
  as it is, on a model with a nozzle rack.
  
  From [`PrinterClient::get_auto_nozzle_mapping`](../../client/index.md#printerclient).

#### Trait Implementations

##### `impl Clone for NozzleRouting`

- <span id="nozzlerouting-clone"></span>`fn clone(&self) -> NozzleRouting` — [`NozzleRouting`](print_job/index.md#nozzlerouting)

##### `impl Debug for NozzleRouting`

- <span id="nozzlerouting-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleRouting`

##### `impl PartialEq for NozzleRouting`

- <span id="nozzlerouting-partialeq-eq"></span>`fn eq(&self, other: &NozzleRouting) -> bool` — [`NozzleRouting`](print_job/index.md#nozzlerouting)

### `SlicedFor`

```rust
enum SlicedFor {
    NotSupplied,
    Model(Option<String>),
    Unchecked,
}
```

Which printer model a job's `.3mf` was sliced for, as [`PrinterClient::start_print`](../../client/index.md#printerclient) checks it.

A slicer writes the printer type id into the file (`printer_model_id` in
`Metadata/slice_info.config`), and a file sliced for another model carries that model's start
G-code. An A1 file started on a P1S commanded X -48.2 with the soft endstops off, where the
P1S's own start G-code never goes below X 18, and the printer made loud grinding noises
(#657; the carriage hitting the frame is inferred, not observed). BambuStudio blocks that
send (`SelectMachineDialog::is_blocking_printing`,
`SelectMachine.cpp`), for a fresh slice and for a file already on the printer, whose plate
`printer_model_id` it fetches through the file tunnel; bambino refuses where Studio blocks.

Read the id with [`ProjectRead::sliced_for`](../../ftps/project/index.md)
from [`read_project`](../../ftps/project/index.md), or take
`PrinterFile::sliced_for` from
[`PrinterClient::upload_file`](../../client/index.md#printerclient), and pass it to
[`PrintJobConfig::sliced_for`](print_job/index.md#printjobconfig).

#### Variants

- **`NotSupplied`**

  The caller gave no model for the file, so [`start_print`](../../client/index.md#printerclient)
  looks it up on the printer. The default.
  
  BambuStudio checks a file already on the printer by fetching its `slice_info.config`
  through the file tunnel, and `start_print` does the same on a printer that serves the
  tunnel (needs `.with_file_tunnel()`): it lists the models on the file's storage, finds
  `job_filename`, and reads that member. A printer without the tunnel (P1 and A1 series)
  streams the card file over FTPS instead: the model named at the front of the file
  answers when a supported model carries that name, and otherwise, since FTPS has no
  `REST`, the file is read until `slice_info.config` has passed, about a full download. Any failure of either read is refused with [`Error::ModelMismatch`](../../error/index.md#error), and
  the caller then supplies the id or overrides with [`PrintJobConfig::model_unchecked`](print_job/index.md#printjobconfig).
  Supplying the id skips the read. **The tunnel lookup is not verified on hardware
  (#637), nor is the FTPS read's timing (#717).**

- **`Model`**

  The file's own `printer_model_id`, or `None` for a sliced file that records none.
  
  `Some(id)` is refused unless the printer's model accepts it
  ([`ModelQuirks::accepts_sliced_for`](../../quirks/index.md#modelquirks)),
  and `None` is refused outright: a file that doesn't say what it was sliced for can't be
  told from a mismatched one.

- **`Unchecked`**

  The caller overrode the check, so the job is sent with a `log::warn!`.
  
  See [`PrintJobConfig::model_unchecked`](print_job/index.md#printjobconfig) before using it.

#### Trait Implementations

##### `impl Clone for SlicedFor`

- <span id="slicedfor-clone"></span>`fn clone(&self) -> SlicedFor` — [`SlicedFor`](print_job/index.md#slicedfor)

##### `impl Debug for SlicedFor`

- <span id="slicedfor-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for SlicedFor`

- <span id="slicedfor-default"></span>`fn default() -> SlicedFor` — [`SlicedFor`](print_job/index.md#slicedfor)

##### `impl Eq for SlicedFor`

##### `impl PartialEq for SlicedFor`

- <span id="slicedfor-partialeq-eq"></span>`fn eq(&self, other: &SlicedFor) -> bool` — [`SlicedFor`](print_job/index.md#slicedfor)

### `AbRackPosition`

```rust
enum AbRackPosition {
    Home,
    ATop,
    BTop,
}
```

A move of the H2C's AB rack, the `action` of `nozzle_holder_ctrl`.

BambuStudio's `DevNozzleRack::RackABPos` plus `CtrlRackPosGoHome`. A directly connected rack
reads the same `action` numbers differently: see [`DirectRackPosition`](rack/index.md#directrackposition).

#### Variants

- **`Home`**

  Home (`0`).

- **`ATop`**

  Row A on top (`1`).

- **`BTop`**

  Row B on top (`2`).

#### Trait Implementations

##### `impl Clone for AbRackPosition`

- <span id="abrackposition-clone"></span>`fn clone(&self) -> AbRackPosition` — [`AbRackPosition`](rack/index.md#abrackposition)

##### `impl Copy for AbRackPosition`

##### `impl Debug for AbRackPosition`

- <span id="abrackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AbRackPosition`

##### `impl Hash for AbRackPosition`

- <span id="abrackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AbRackPosition`

- <span id="abrackposition-partialeq-eq"></span>`fn eq(&self, other: &AbRackPosition) -> bool` — [`AbRackPosition`](rack/index.md#abrackposition)

### `DirectRackPosition`

```rust
enum DirectRackPosition {
    Centre,
    Up,
    Down,
}
```

A move of a directly connected rack (H3C, P3C), the `action` of `nozzle_holder_ctrl`.

BambuStudio's `DevNozzleRack::DirectRackPos`. The H2C's rack reads the same `action` numbers
differently: see [`AbRackPosition`](rack/index.md#abrackposition).

#### Variants

- **`Centre`**

  Centre (`0`), which is also this rack's home.

- **`Up`**

  Up (`1`).

- **`Down`**

  Down (`2`).

#### Trait Implementations

##### `impl Clone for DirectRackPosition`

- <span id="directrackposition-clone"></span>`fn clone(&self) -> DirectRackPosition` — [`DirectRackPosition`](rack/index.md#directrackposition)

##### `impl Copy for DirectRackPosition`

##### `impl Debug for DirectRackPosition`

- <span id="directrackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DirectRackPosition`

##### `impl Hash for DirectRackPosition`

- <span id="directrackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for DirectRackPosition`

- <span id="directrackposition-partialeq-eq"></span>`fn eq(&self, other: &DirectRackPosition) -> bool` — [`DirectRackPosition`](rack/index.md#directrackposition)

### `RackPosition`

```rust
enum RackPosition {
    Toolhead,
    Dock(u8),
}
```

Where a hotend sits for [`NozzleExchangeRequest`](rack/index.md#nozzleexchangerequest): on the toolhead or in a rack dock.

#### Variants

- **`Toolhead`**

  The toolhead, wire value `0`.

- **`Dock`**

  Rack dock `n`, counted from `0`; its wire value is `0x10 + n`.

#### Implementations

- <span id="rackposition-wire"></span>`const fn wire(self) -> u8`

  Returns the wire value: `0` for the toolhead, `0x10 + n` for dock `n`.

  Saturates for a dock number past what a `u8` position holds. The client refuses those
  before it builds a request.

#### Trait Implementations

##### `impl Clone for RackPosition`

- <span id="rackposition-clone"></span>`fn clone(&self) -> RackPosition` — [`RackPosition`](rack/index.md#rackposition)

##### `impl Copy for RackPosition`

##### `impl Debug for RackPosition`

- <span id="rackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackPosition`

##### `impl Hash for RackPosition`

- <span id="rackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RackPosition`

- <span id="rackposition-partialeq-eq"></span>`fn eq(&self, other: &RackPosition) -> bool` — [`RackPosition`](rack/index.md#rackposition)

### `AmsChangeFilamentRequest`

```rust
type AmsChangeFilamentRequest = super::Print<AmsChangeFilamentPayload>;
```

Loads or unloads filament from an AMS slot or external spool to the toolhead.

### `AmsControlRequest`

```rust
type AmsControlRequest = super::Print<AmsControlPayload>;
```

Sends an [`AmsControlOp`](ams/index.md#amscontrolop) to the AMS feed mechanism.

### `AmsFilamentDryingRequest`

```rust
type AmsFilamentDryingRequest = super::Print<AmsFilamentDryingPayload>;
```

Starts or stops a filament drying cycle on an AMS unit with a built-in heater.

### `AmsFilamentSettingRequest`

```rust
type AmsFilamentSettingRequest = super::Print<AmsFilamentSettingPayload>;
```

Sets filament properties (type, color, temperature range) on an AMS tray or external spool.

### `AmsGetRfidRequest`

```rust
type AmsGetRfidRequest = super::Print<AmsGetRfidPayload>;
```

Requests an RFID tag scan on a specific AMS slot.

### `AmsGetSlotsRfidRequest`

```rust
type AmsGetSlotsRfidRequest = super::Print<AmsGetSlotsRfidPayload>;
```

Requests an RFID read of every slot of one AMS unit, as BambuStudio does for an AMS 3P.

Single-source (BambuStudio `MachineObject::command_ams_read_all` and
`DevAmsRfidRefreshCtrl::PublishAutoRefresh`/`PublishProbe`); neither bambuddy nor ha-bambulab
sends it. No ack evidence, so it is not in `ACK_CORRELATED_COMMANDS`. Wire framing is
unverified on hardware.

### `AmsUserSettingRequest`

```rust
type AmsUserSettingRequest = super::Print<AmsUserSettingPayload>;
```

Sets all of the AMS's user options in one command.

The command always carries the three base options together, so changing one means sending
the other two as well. Single-source (BambuStudio `MachineObject::command_ams_user_settings`);
neither bambuddy nor ha-bambulab sends it. No ack evidence, so it is not in
`ACK_CORRELATED_COMMANDS`. Wire framing is unverified on hardware.

### `MultiSlotAmsChangeFilamentRequest`

```rust
type MultiSlotAmsChangeFilamentRequest = super::Print<MultiSlotAmsChangeFilamentPayload>;
```

Loads or unloads several AMS slots at once, as BambuStudio's rack "Unload All" does.

### `RefillRequest`

```rust
type RefillRequest = super::Print<RefillPayload>;
```

Requests a read or an edit of the AMS refill groups, as BambuStudio's refill manager sends.

Single-source (BambuStudio `DevFilaAutoRefillMgrCtrl.cpp`); neither bambuddy nor ha-bambulab
sends it, and no request or reply was ever captured. In `ACK_CORRELATED_COMMANDS`, on
BambuStudio's reply matching alone. The reply carries an integer `result`, not `"success"`,
so it is the answer: decode it with [`RefillReply::from_reply`](ams/index.md#refillreply), not the event's outcome.
[`PrinterClient::refill_query`](../../client/index.md#printerclient) matches it by
`sequence_id`. Wire framing is unverified on hardware.

### `SetFilamentWeightRequest`

```rust
type SetFilamentWeightRequest = super::Print<SetFilamentWeightPayload>;
```

Sets a tray's spool weight and remaining weight, as BambuStudio's AMS material dialog does.

BambuStudio (`DevFilaSystem::CtrlSetFilamentWeight`, `DeviceCore/DevFilaSystemCtrl.cpp`) and
bambuddy (`ams_set_filament_weight`, `bambu_mqtt.py`) send the same fields. The printer answers
with a `set_filament_weight` report carrying `result` and `reason`, which bambuddy logs. Neither
matches that answer by `sequence_id`, so the command is not in `ACK_CORRELATED_COMMANDS` and its
handle settles on publish. bambino's own framing is unverified on hardware.

### `CameraRecordRequest`

```rust
type CameraRecordRequest = super::Camera<CameraRecordPayload>;
```

Turns recording on or off, for one camera or for the whole printer.

The per-camera form is BambuStudio's `MachineObject::command_ipcam_record_cam`; the
whole-printer form (`command_ipcam_record`) is the same command without `camera_id`.

### `SwitchLiveviewCameraRequest`

```rust
type SwitchLiveviewCameraRequest = super::Camera<SwitchLiveviewCameraPayload>;
```

Selects which camera the live view shows (BambuStudio `MachineObject::command_switch_camera`).

### `CalibrationRequest`

```rust
type CalibrationRequest = super::Print<CalibrationPayload>;
```

Kicks off a calibration routine (vibration compensation, bed leveling, etc.).

### `CleanPrintErrorRequest`

```rust
type CleanPrintErrorRequest = super::Print<CleanPrintErrorPayload>;
```

Clears the printer's current error state so it can resume operation.

### `HmsActionRequest`

```rust
type HmsActionRequest = super::Print<HmsActionPayload>;
```

Answers a paused print's error dialog: ignore the fault and resume, or resume/stop naming it.

### `IdleIgnoreRequest`

```rust
type IdleIgnoreRequest = super::Print<IdleIgnorePayload>;
```

Dismisses a non-pausing warning, once or permanently (BambuStudio `command_hms_idle_ignore`).

### `PrintSpeedRequest`

```rust
type PrintSpeedRequest = super::Print<PrintSpeedPayload>;
```

Changes the active print speed profile (silent, standard, sport, ludicrous).

### `SetExtrusionLengthRequest`

```rust
type SetExtrusionLengthRequest = super::Print<SetExtrusionLengthPayload>;
```

Feeds or retracts filament on the "np" firmware format (`set_extrusion_length`).

BambuStudio's `MachineObject::command_extruder_control` (`DeviceManager.cpp`) sends it
instead of G-code when `is_enable_np` is set. Single-source, never probed on hardware, and
Studio parses no reply, so the command is not ack-correlated and the handle settles on
publish.

### `SkipObjectsRequest`

```rust
type SkipObjectsRequest = super::Print<SkipObjectsPayload>;
```

Tells the printer to skip specific objects in a multi-object print.

### `StandardControlRequest`

```rust
type StandardControlRequest = super::Print<StandardControlPayload>;
```

Sends a name-only print lifecycle command (pause, resume, stop, ...) to the printer.

### `UiopRequest`

```rust
type UiopRequest = super::System<UiopPayload>;
```

Closes the error dialog on the printer's screen (BambuStudio `command_clean_print_error_uiop`).

Separate from [`CleanPrintErrorRequest`](control/index.md#cleanprinterrorrequest), which clears the error latch: BambuStudio sends
this once whenever its own copy of the dialog closes.

### `GCodeRequest`

```rust
type GCodeRequest = super::Print<GCodePayload>;
```

Sends a raw G-code line to the printer for immediate execution.

### `AirPrintDetectRequest`

```rust
type AirPrintDetectRequest = super::Print<AirPrintDetectPayload>;
```

Enables or disables non-visual air-printing detection.

### `AirPurificationRequest`

```rust
type AirPurificationRequest = super::Print<AirPurificationPayload>;
```

Sets the end-of-print air purification mode.

### `AirductRequest`

```rust
type AirductRequest = super::Print<AirductPayload>;
```

Switches the airduct between its modes ([`AirductMode`](hardware/index.md#airductmode)).

### `AutoRecoveryRequest`

```rust
type AutoRecoveryRequest = super::Print<AutoRecoveryPayload>;
```

Enables or disables step-loss auto-recovery.

### `BuzzerRequest`

```rust
type BuzzerRequest = super::Print<BuzzerPayload>;
```

Controls the printer's buzzer alarm mode (silent, alarm, or chirp).

### `DoorOpenCheckRequest`

```rust
type DoorOpenCheckRequest = super::System<DoorOpenCheckPayload>;
```

Sets the door-open check mode (BambuStudio `MachineObject::command_set_door_open_check`).

### `FilamentBackupRequest`

```rust
type FilamentBackupRequest = super::Print<FilamentBackupPayload>;
```

Enables or disables AMS Filament Backup.

### `FilamentTangleDetectRequest`

```rust
type FilamentTangleDetectRequest = super::Print<FilamentTangleDetectPayload>;
```

Enables or disables filament tangle detection.

### `IdleHeatingProtectionRequest`

```rust
type IdleHeatingProtectionRequest = super::Print<IdleHeatingProtectionPayload>;
```

Turns idle heating protection on or off (BambuStudio `DevPrintOptions::command_set_against_continued_heating_mode`).

### `LedCtrlRequest`

```rust
type LedCtrlRequest = super::System<LedCtrlPayload>;
```

Turns chamber or toolhead LEDs on or off.

### `NonVisualAirPrintDetectRequest`

```rust
type NonVisualAirPrintDetectRequest = super::Print<NonVisualAirPrintDetectPayload>;
```

Enables or disables the second non-visual air-printing detection (`air_printing_detection`).

### `NozzleBlobDetectRequest`

```rust
type NozzleBlobDetectRequest = super::Print<NozzleBlobDetectPayload>;
```

Enables or disables nozzle blob detection.

### `PartControlRequest`

```rust
type PartControlRequest = super::Print<PartControlPayload>;
```

Sets the air purifier's gear (BambuStudio `DevAirPurifier`, `part_control` with module `aps`).

### `PromptSoundRequest`

```rust
type PromptSoundRequest = super::Print<PromptSoundPayload>;
```

Enables or disables the printer's notification sounds.

### `SmartNozzleBlobDetectRequest`

```rust
type SmartNozzleBlobDetectRequest = super::Print<SmartNozzleBlobDetectPayload>;
```

Sets the smart nozzle blob detection mode.

### `SntpRequest`

```rust
type SntpRequest = super::System<SntpPayload>;
```

Sets the printer's clock (BambuStudio `MachineObject::command_set_sntp`).

A LAN-only printer with no route to an NTP server keeps whatever clock it has, and that clock
stamps `hms[].ts_unix`, which `reference/07_diagnostics_hms.md` §7.1 says is not guaranteed
UTC. Sending this is how BambuStudio sets it.

BambuStudio ignores an `err_code` in the reply (`MachineObject::parse_json`), so a printer
that doesn't support the command may answer with an error. Which firmware honours it is not
recorded. Not in `ACK_CORRELATED_COMMANDS`.

### `StoreSentFilesRequest`

```rust
type StoreSentFilesRequest = super::System<StoreSentFilesPayload>;
```

Sets whether sent files are kept on external storage (BambuStudio `MachineObject::command_set_save_remote_print_file_to_storage`).

### `XcamControlRequest`

```rust
type XcamControlRequest = super::Xcam<XcamControlPayload>;
```

Turns a camera detector on or off (BambuStudio `DevPrintOptions::command_xcam_control`).

### `AutoNozzleMappingRequest`

```rust
type AutoNozzleMappingRequest = super::Print<AutoNozzleMappingPayload>;
```

Asks the printer's firmware which nozzle each filament should use [REF-MQTT-LIFECYCLE].

Single-source (BambuStudio) and unverified on hardware: no reply was ever captured. In
`ACK_CORRELATED_COMMANDS` on BambuStudio's reply matching alone. The reply is the answer:
decode it with [`AutoNozzleMappingReply::from_reply`](print_job/index.md#autonozzlemappingreply), not the event's outcome.
[`PrinterClient::get_auto_nozzle_mapping`](../../client/index.md#printerclient)
matches it by `sequence_id`.

### `ProjectFileRequest`

```rust
type ProjectFileRequest = super::Print<ProjectFilePayload>;
```

Submits a `.3mf` print job from the SD card for execution.

### `HolderNozzleRefreshRequest`

```rust
type HolderNozzleRefreshRequest = super::Print<HolderNozzleRefreshPayload>;
```

Re-reads the information of one rack hotend or all of them.

### `NozzleExchangeRequest`

```rust
type NozzleExchangeRequest = super::Print<NozzleExchangePayload>;
```

Moves a hotend between the toolhead and a rack dock.

### `NozzleHolderCtrlRequest`

```rust
type NozzleHolderCtrlRequest = super::Print<NozzleHolderCtrlPayload>;
```

Moves the hotend rack holder.

### `NozzleInfoConfirmRequest`

```rust
type NozzleInfoConfirmRequest = super::Print<NozzleInfoConfirmPayload>;
```

Confirms the recorded information of one rack hotend or all of them.

### `GetAccessCodeRequest`

```rust
type GetAccessCodeRequest = super::System<GetAccessCodePayload>;
```

Queries the printer for its own current LAN access code.

Distinct from the access code the caller supplies to authenticate: this re-reads the value
from the printer over an already-authenticated session, which is how a client notices that a
rotated code has invalidated its cached credential.

The reply is `system`-wrapped and echoes the request's `sequence_id`, alongside
`access_code`, `result`, and `reason` — confirmed on a P1S via `bambino-cli ack-probe`
(issue #140); see `reference/03_mqtt_telemetry.md` for the observed shape.

Treat the returned code as a credential: it must never be logged or written to disk.

### `GetVersionRequest`

```rust
type GetVersionRequest = super::Info<GetVersionPayload>;
```

Queries the printer for its hardware and firmware version info.

### `PushAllRequest`

```rust
type PushAllRequest = super::Pushing<PushAllPayload>;
```

Requests a full state dump from the printer (all telemetry fields at once).


---

## Functions

### `resolve_rack_nozzle_mapping`

```rust
fn resolve_rack_nozzle_mapping(slot_extruders: &[i32], rack_nozzle_id: i32, layout: crate::quirks::NozzleLayout) -> Option<Vec<i32>>
```

**Types:** [`NozzleLayout`](../../quirks/index.md#nozzlelayout)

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
- `layout` is not a [`NozzleLayout::Rack`](../../quirks/index.md#nozzlelayout) with a fixed hotend (the H2C), or `rack_nozzle_id`
  is outside its dock ids. A rack with no fixed hotend (H3C, P3C) binds each hotend to its own
  slots, so one caller-given rack nozzle can't route its filaments. BambuStudio sends those
  printers only the mapping their firmware returns for `get_auto_nozzle_mapping`
  (`DevNozzleMappingCtrl`, `DeviceCore/DevMappingNozzle.cpp`), and no mapping when it has none
  (`SelectMachineDialog::on_send_print`). bambino's equivalent is
  [`PrinterClient::get_auto_nozzle_mapping`](../../client/index.md#printerclient)
  with [`PrintJobConfig::with_nozzle_mapping`](print_job/index.md#printjobconfig);
- no slot actually needs the rack — BambuStudio omits `nozzle_mapping` for a fixed-hotend-only
  plate, so this matches rather than naming a nozzle it need not name;
- a slot names a carriage an H2C does not have, meaning the file was mapped for another
  machine and forwarding the value raw would name a physical nozzle by a foreign index.

# The two namespaces

Extruder indices and physical nozzle IDs overlap numerically and mean different things. On an
H2C the *fixed* hotend is extruder index `1` and physical ID `1`; the *rack* is extruder index
`0` and physical IDs `16..=21`. Passing an index where an ID belongs is the entire bug class
this function exists to prevent.

`layout` is the model's [`NozzleLayout`](../../quirks/index.md#nozzlelayout), which sets the dock range
([`NozzleLayout::rack_nozzle_ids`]: `16..=21` on an H2C).

**Unverified on hardware here** — no H2C is available. Every value above is taken from
bambuddy's hardware-measured constants; see `reference/03_mqtt_telemetry.md` for the
measurements and the two corrections upstream made to them.


---

## Constants

### `FILAMENT_WEIGHT_MAX_GRAMS`
```rust
const FILAMENT_WEIGHT_MAX_GRAMS: i32 = 10_000i32;
```

Largest weight in grams `set_filament_weight` accepts, for `total` and for `remain`.

BambuStudio's `DevFilamentWeight::MAX_TOTAL_GRAMS`. Its dialog additionally caps `remain` at
`1000` g for a Bambu RFID spool (`MAX_RFID_REMAIN_GRAMS`), which is an input limit in the UI,
not part of `DevFilamentWeight::Validate`, so it is not enforced here.

### `FILAMENT_WEIGHT_MIN_GRAMS`
```rust
const FILAMENT_WEIGHT_MIN_GRAMS: i32 = 1i32;
```

Smallest weight in grams `set_filament_weight` accepts, for `total` and for `remain`.

BambuStudio's `DevFilamentWeight::MIN_TOTAL_GRAMS` (`DeviceCore/DevFilamentWeight.h`), which it
applies to `remain` as well, so `0` is refused for both.

