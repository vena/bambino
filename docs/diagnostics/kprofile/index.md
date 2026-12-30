*[bambino](../../index.md) / [diagnostics](../index.md) / [kprofile](index.md)*

---

# Module `kprofile`

# Linear Advance (Pressure Advance / K-Profile) Calibration Database Builders

Exposes command serialization schemas and validation checks to manage stored
pressure-advance calibration profiles on the printer's onboard EEPROM [REF-DIAG-KPROF].

## Structural Guidelines & Constraints
* **Setting ID Validation**: Refuses an empty `setting_id`. The id is the filament preset's own
  id (e.g. `"GFSA00"` for a system preset, `"PFUS..."` for a user preset), so no fixed format
  is enforced.
* **Polymorphic Deletions**: Separate deletion entry types for single-nozzle platforms (which
  also carry `setting_id`) and dual-nozzle IDEX platforms, both sent flat in `print`.

## Contents

- [Types](#types)
  - [`CaliSelAddress`](#caliseladdress)
  - [`ExtrusionCaliGetPayload`](#extrusioncaligetpayload)
  - [`ExtrusionCaliGetResponse`](#extrusioncaligetresponse)
  - [`ExtrusionCaliGetResponsePayload`](#extrusioncaligetresponsepayload)
  - [`ExtrusionCaliSelPayload`](#extrusioncaliselpayload)
  - [`ExtrusionCaliSetPayload`](#extrusioncalisetpayload)
  - [`IdexCaliDelEntry`](#idexcalidelentry)
  - [`IdexCaliDelPayload`](#idexcalidelpayload)
  - [`KProfileEntry`](#kprofileentry)
  - [`RackNozzle`](#racknozzle)
  - [`StandardCaliDelEntry`](#standardcalidelentry)
  - [`StandardCaliDelPayload`](#standardcalidelpayload)
  - [`ExtrusionCaliGetRequest`](#extrusioncaligetrequest)
  - [`ExtrusionCaliSelRequest`](#extrusioncaliselrequest)
  - [`ExtrusionCaliSetRequest`](#extrusioncalisetrequest)
  - [`IdexCaliDelRequest`](#idexcalidelrequest)
  - [`StandardCaliDelRequest`](#standardcalidelrequest)
- [Functions](#functions)
  - [`is_setting_id_valid`](#is-setting-id-valid)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`CaliSelAddress`](#caliseladdress) | struct | The three address fields of an `extrusion_cali_sel`, derived from a unit and its local slot. |
| [`ExtrusionCaliGetPayload`](#extrusioncaligetpayload) | struct | Inner payload for [`ExtrusionCaliGetRequest`](#extrusioncaligetrequest). |
| [`ExtrusionCaliGetResponse`](#extrusioncaligetresponse) | struct | JSON response wrapper containing the printer's stored calibration profile database. |
| [`ExtrusionCaliGetResponsePayload`](#extrusioncaligetresponsepayload) | struct | Payload envelope returned by the printer in response to `extrusion_cali_get`. |
| [`ExtrusionCaliSelPayload`](#extrusioncaliselpayload) | struct | Inner payload for [`ExtrusionCaliSelRequest`](#extrusioncaliselrequest). |
| [`ExtrusionCaliSetPayload`](#extrusioncalisetpayload) | struct | Inner payload for [`ExtrusionCaliSetRequest`](#extrusioncalisetrequest). |
| [`IdexCaliDelEntry`](#idexcalidelentry) | struct | Deletion data fields utilized by dual-nozzle IDEX databases (Schema B). |
| [`IdexCaliDelPayload`](#idexcalidelpayload) | struct | Inner payload for [`IdexCaliDelRequest`](#idexcalidelrequest). |
| [`KProfileEntry`](#kprofileentry) | struct | Structured representation of a Linear Advance calibration profile entry on the printer. |
| [`RackNozzle`](#racknozzle) | struct | The physical nozzle a K-profile belongs to, on a machine that files profiles per nozzle. |
| [`StandardCaliDelEntry`](#standardcalidelentry) | struct | Deletion data fields utilized by standard single-nozzle databases (Schema A). |
| [`StandardCaliDelPayload`](#standardcalidelpayload) | struct | Inner payload for [`StandardCaliDelRequest`](#standardcalidelrequest). |
| [`is_setting_id_valid`](#is-setting-id-valid) | fn | Reports whether a calibration profile `setting_id` is acceptable, which is any non-empty string. |
| [`ExtrusionCaliGetRequest`](#extrusioncaligetrequest) | type | JSON request wrapper to trigger a complete dump of the stored calibration database. |
| [`ExtrusionCaliSelRequest`](#extrusioncaliselrequest) | type | JSON request wrapper to bind a stored K-profile calibration entry to an AMS material slot [REF-AMS-MAP]. |
| [`ExtrusionCaliSetRequest`](#extrusioncalisetrequest) | type | JSON request wrapper to create or overwrite calibration profile allocations. |
| [`IdexCaliDelRequest`](#idexcalidelrequest) | type | JSON request wrapper targeting dual-nozzle IDEX profile deletions (Schema B) [REF-DIAG-KPROF]. |
| [`StandardCaliDelRequest`](#standardcalidelrequest) | type | JSON request wrapper targeting single-nozzle profile deletions (Schema A) [REF-DIAG-KPROF]. |

## Types

### `CaliSelAddress`

```rust
struct CaliSelAddress {
    // [REDACTED: Private Fields]
}
```

The three address fields of an `extrusion_cali_sel`, derived from a unit and its local slot.

The wire `tray_id` is the global tray from
`resolve_global_tray_id`: `ams_id * 4 + slot` on a
standard unit (`reference/05_materials_ams.md` §5.3's `"ams_id": 0, "tray_id": 1` example is
unit 0 slot 1), `24 + slot` on an A2L-attached AMS Lite (BambuStudio's `GetTrayIndexMap`,
`DevFilaSystem.cpp`), the `ams_id` itself on an AMS-HT (slot 0 only) or an external
holder (slot ignored) — which gives the cheat-sheet pairs on [`ExtrusionCaliSelRequest::new`](#extrusioncaliselrequest).
`slot_id` is the unit-local slot BambuStudio and bambuddy send beside it (#315): the caller's
slot on a four-slot unit, `0` on an AMS-HT or external holder. `ams_id` is the wire form (an
A2L's AMS Lite is `16`).

#### Implementations

- <span id="caliseladdress-new"></span>`fn new(ams_id: u8, slot_id: u8) -> Result<Self, Error>` — [`Error`](../../error/index.md#error)

  Derives the address of slot `slot_id` on the unit at `ams_id` (telemetry or wire form).

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) when no tray answers to that unit and slot.

- <span id="caliseladdress-new-for"></span>`fn new_for(quirks: &crate::quirks::ModelQuirks, ams_id: u8, slot_id: u8) -> Result<Self, Error>` — [`ModelQuirks`](../../quirks/index.md#modelquirks), [`Error`](../../error/index.md#error)

  Derives the address as [`new`](#caliseladdress) does, also accepting the external inputs `quirks` reports.

  On a rack with no fixed hotend, inputs `247..=253` (H3C) or `249..=253` (P3C) address like
  `254`/`255`: `tray_id` and `ams_id` are the
  input's own id and `slot_id` is `0`, because BambuStudio's `GetTrayIndexMap`
  (`DevFilaSystem.cpp`) maps every virtual tray to `{id, 0}`, and `extrusion_cali_sel` takes
  its `tray_id` from there (`AMSMaterialsSetting.cpp`).

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) when no tray answers to that unit and slot.

#### Trait Implementations

##### `impl Clone for CaliSelAddress`

- <span id="caliseladdress-clone"></span>`fn clone(&self) -> CaliSelAddress` — [`CaliSelAddress`](#caliseladdress)

##### `impl Copy for CaliSelAddress`

##### `impl Debug for CaliSelAddress`

- <span id="caliseladdress-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for CaliSelAddress`

##### `impl Hash for CaliSelAddress`

- <span id="caliseladdress-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for CaliSelAddress`

- <span id="caliseladdress-partialeq-eq"></span>`fn eq(&self, other: &CaliSelAddress) -> bool` — [`CaliSelAddress`](#caliseladdress)

### `ExtrusionCaliGetPayload`

```rust
struct ExtrusionCaliGetPayload {
    pub command: &'static str,
    pub sequence_id: crate::mqtt::commands::ClampedTaskId,
    pub filament_id: Option<String>,
    pub nozzle_diameter: Option<String>,
    pub extruder_id: Option<u8>,
    pub nozzle_id: Option<String>,
    pub nozzle_pos: Option<i32>,
    pub nozzle_sn: Option<String>,
}
```

Inner payload for [`ExtrusionCaliGetRequest`](#extrusioncaligetrequest).

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"extrusion_cali_get"`.

- **`sequence_id`**: `crate::mqtt::commands::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`filament_id`**: `Option<String>`

  Filament preset to scope the query to (e.g. `"GFA01"`), or `None` for the whole table.
  
  Upstream sends an empty string here when it wants every filament; both shapes are
  accepted, and omitting the key entirely reproduces the pre-existing bare request.

- **`nozzle_diameter`**: `Option<String>`

  Nozzle diameter to scope the query to (e.g. `"0.4"`).
  
  **A diameter-scoped response is the complete table for that one diameter**, and it echoes
  the *requested* diameter rather than reflecting installed hardware. BambuStudio omits this
  on multi-extruder and nozzle-rack machines, where a bare request returns the full table,
  and otherwise sends one request per diameter the model supports and merges the replies —
  see [REF-DIAG-KPROF].

- **`extruder_id`**: `Option<u8>`

  Which hotend's table to return — `0` = right/main, `1` = left/deputy.
  
  Scope by extruder on a dual-nozzle machine. Whether a `cali_idx` is unique across hotends
  depends on the model: open-bamboo-networking found it unique across both extruders on an
  X2D, while an H2C was measured with two profiles sharing an index and differing only by
  extruder (`reference/07_diagnostics_hms.md` §7.2 "Resolving a Slot to a Profile"). Sent by
  BambuStudio only when it has an extruder to name (`use_extruder_id`).

- **`nozzle_id`**: `Option<String>`

  Flow-type-qualified hotend designation, e.g. `"HS00-0.4"` or `"HH00-0.4"`.
  
  The leading two characters are the flow code — `HH` high flow, `HS` standard — and a
  printer can hold profiles for both against one diameter, with the same filament reading
  a different K through each. Sent by BambuStudio only when the nozzle volume type is
  known (`use_nozzle_volume_type`). See [`KProfileEntry::nozzle_id`](#kprofileentry) for the comparison
  rule and the models that report this empty.

- **`nozzle_pos`**: `Option<i32>`

  Rack position of the target hotend, on a machine with a nozzle rack.
  
  BambuStudio sends this and [`nozzle_sn`](#extrusioncaligetpayload) together, and only when it has
  a non-negative position — they identify a specific physical hotend rather than a
  carriage.

- **`nozzle_sn`**: `Option<String>`

  Serial number of the target hotend, paired with [`nozzle_pos`](#extrusioncaligetpayload).

#### Trait Implementations

##### `impl Clone for ExtrusionCaliGetPayload`

- <span id="extrusioncaligetpayload-clone"></span>`fn clone(&self) -> ExtrusionCaliGetPayload` — [`ExtrusionCaliGetPayload`](#extrusioncaligetpayload)

##### `impl Debug for ExtrusionCaliGetPayload`

- <span id="extrusioncaligetpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for ExtrusionCaliGetPayload`

- <span id="extrusioncaligetpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `ExtrusionCaliGetResponse`

```rust
struct ExtrusionCaliGetResponse {
    pub print: ExtrusionCaliGetResponsePayload,
}
```

JSON response wrapper containing the printer's stored calibration profile database.

#### Fields

- **`print`**: `ExtrusionCaliGetResponsePayload`

  The `print` namespace envelope wrapping the returned calibration data.

#### Implementations

- <span id="extrusioncaligetresponse-from-reply"></span>`fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>>` — [`Error`](../../error/index.md#error)

  Reads an `extrusion_cali_get` reply out of a report-topic payload.

  Works on the payload of a `TelemetryEvent::Command` message and of a
  `TelemetryEvent::Unknown` one alike. Single-nozzle firmware omits `nozzle_diameter` per
  entry and sets it only on the envelope, so each entry missing one is filled from the
  envelope (see [`KProfileEntry::nozzle_diameter`](#kprofileentry)).

  - `None`: the payload is not an `extrusion_cali_get` reply (another or no `command`, or
    not JSON).
  - `Some(Err(Error::Serialization(_)))`: it names `extrusion_cali_get` but doesn't parse.
  - `Some(Err(Error::ProtocolViolation(_)))`: the printer refused the query because it wasn't
    signed (`CommandRefusal::signing_refusal`),
    as a P1S with Developer Mode off does.
  - `Some(Ok(_))`: parsed. A P1S with no profiles stored answers `result: "fail"` with an
    empty `reason`; that is an empty table, not an error.

  The `sequence_id` is not checked; matching a reply to a request is the command handle's job.

#### Trait Implementations

##### `impl Clone for ExtrusionCaliGetResponse`

- <span id="extrusioncaligetresponse-clone"></span>`fn clone(&self) -> ExtrusionCaliGetResponse` — [`ExtrusionCaliGetResponse`](#extrusioncaligetresponse)

##### `impl Debug for ExtrusionCaliGetResponse`

- <span id="extrusioncaligetresponse-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for ExtrusionCaliGetResponse`

- <span id="extrusioncaligetresponse-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for ExtrusionCaliGetResponse`

### `ExtrusionCaliGetResponsePayload`

```rust
struct ExtrusionCaliGetResponsePayload {
    pub command: String,
    pub sequence_id: String,
    pub nozzle_diameter: Option<String>,
    pub filaments: Vec<KProfileEntry>,
}
```

Payload envelope returned by the printer in response to `extrusion_cali_get`.

#### Fields

- **`command`**: `String`

  Echo of the command name (`"extrusion_cali_get"`).

- **`sequence_id`**: `String`

  Echo of the original request sequence identifier.

- **`nozzle_diameter`**: `Option<String>`

  Nozzle diameter filter applied to the returned profile set.
  
  Permissive for the same reason as [`KProfileEntry::nozzle_diameter`](#kprofileentry) — a numeric form
  here would otherwise fail the entire response envelope.

- **`filaments`**: `Vec<KProfileEntry>`

  Complete array of stored calibration profiles matching the active nozzle.

#### Trait Implementations

##### `impl Clone for ExtrusionCaliGetResponsePayload`

- <span id="extrusioncaligetresponsepayload-clone"></span>`fn clone(&self) -> ExtrusionCaliGetResponsePayload` — [`ExtrusionCaliGetResponsePayload`](#extrusioncaligetresponsepayload)

##### `impl Debug for ExtrusionCaliGetResponsePayload`

- <span id="extrusioncaligetresponsepayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for ExtrusionCaliGetResponsePayload`

- <span id="extrusioncaligetresponsepayload-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for ExtrusionCaliGetResponsePayload`

### `ExtrusionCaliSelPayload`

```rust
struct ExtrusionCaliSelPayload {
    pub command: &'static str,
    pub ams_id: i32,
    pub tray_id: i32,
    pub slot_id: i32,
    pub cali_idx: i32,
    pub filament_id: String,
    pub nozzle_diameter: String,
    pub nozzle_pos: Option<i32>,
    pub nozzle_sn: Option<String>,
    pub sequence_id: crate::mqtt::commands::ClampedTaskId,
}
```

Inner payload for [`ExtrusionCaliSelRequest`](#extrusioncaliselrequest).

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"extrusion_cali_sel"`.

- **`ams_id`**: `i32`

  Target AMS/external-spool address — see the addressing cheat-sheet on [`ExtrusionCaliSelRequest::new`](#extrusioncaliselrequest).

- **`tray_id`**: `i32`

  Absolute global tray ID (not local slot index).

- **`slot_id`**: `i32`

  Local slot within the unit: `0..=3` on a standard AMS or an AMS Lite on an A2L, `0` on
  an AMS-HT or external spool. BambuStudio (`DeviceManager.cpp`) and bambuddy
  both send it alongside the global `tray_id` (#315).

- **`cali_idx`**: `i32`

  Index of the calibration entry within the target's profile database (`KProfileEntry::cali_idx`).

- **`filament_id`**: `String`

  Filament preset ID this K-profile applies to (`KProfileEntry::filament_id`).

- **`nozzle_diameter`**: `String`

  Nozzle diameter this K-profile applies to (`KProfileEntry::nozzle_diameter`).

- **`nozzle_pos`**: `Option<i32>`

  Position of the nozzle this K-profile belongs to (`KProfileEntry::nozzle_pos`).

- **`nozzle_sn`**: `Option<String>`

  Serial number of that nozzle (`KProfileEntry::nozzle_sn`).

- **`sequence_id`**: `crate::mqtt::commands::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

#### Trait Implementations

##### `impl Clone for ExtrusionCaliSelPayload`

- <span id="extrusioncaliselpayload-clone"></span>`fn clone(&self) -> ExtrusionCaliSelPayload` — [`ExtrusionCaliSelPayload`](#extrusioncaliselpayload)

##### `impl Debug for ExtrusionCaliSelPayload`

- <span id="extrusioncaliselpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for ExtrusionCaliSelPayload`

- <span id="extrusioncaliselpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `ExtrusionCaliSetPayload`

```rust
struct ExtrusionCaliSetPayload {
    pub command: &'static str,
    pub filaments: Vec<KProfileEntry>,
    pub nozzle_diameter: Option<String>,
    pub sequence_id: crate::mqtt::commands::ClampedTaskId,
}
```

Inner payload for [`ExtrusionCaliSetRequest`](#extrusioncalisetrequest).

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"extrusion_cali_set"`.

- **`filaments`**: `Vec<KProfileEntry>`

  Calibration profile entries to write. Multiple entries support IDEX multi-nozzle writes.

- **`nozzle_diameter`**: `Option<String>`

  Print-level nozzle diameter, taken from the first entry's `nozzle_diameter` as
  BambuStudio does. Omitted when that is `None`.

- **`sequence_id`**: `crate::mqtt::commands::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

#### Trait Implementations

##### `impl Clone for ExtrusionCaliSetPayload`

- <span id="extrusioncalisetpayload-clone"></span>`fn clone(&self) -> ExtrusionCaliSetPayload` — [`ExtrusionCaliSetPayload`](#extrusioncalisetpayload)

##### `impl Debug for ExtrusionCaliSetPayload`

- <span id="extrusioncalisetpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for ExtrusionCaliSetPayload`

- <span id="extrusioncalisetpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `IdexCaliDelEntry`

```rust
struct IdexCaliDelEntry {
    pub cali_idx: i32,
    pub filament_id: String,
    pub nozzle_diameter: String,
    pub nozzle_id: String,
    pub extruder_id: u8,
    pub nozzle_pos: Option<i32>,
    pub nozzle_sn: Option<String>,
}
```

Deletion data fields utilized by dual-nozzle IDEX databases (Schema B).

Serialized flat into `print`, as [`StandardCaliDelEntry`](#standardcalidelentry). `cali_idx` and `filament_id` are
what name the profile; the carriage fields alone name none (#313).

#### Fields

- **`cali_idx`**: `i32`

  Index of the calibration entry to delete (`KProfileEntry::cali_idx`).

- **`filament_id`**: `String`

  Filament preset ID of the entry being deleted (`KProfileEntry::filament_id`).

- **`nozzle_diameter`**: `String`

  Nozzle diameter of the entry being deleted (`KProfileEntry::nozzle_diameter`).

- **`nozzle_id`**: `String`

  System nozzle profile designation of the entry being deleted (`KProfileEntry::nozzle_id`).

- **`extruder_id`**: `u8`

  Carriage index of the entry being deleted (0 = Right/Primary, 1 = Left/Deputy).

- **`nozzle_pos`**: `Option<i32>`

  Position of the nozzle the entry belongs to (`KProfileEntry::nozzle_pos`).

- **`nozzle_sn`**: `Option<String>`

  Serial number of that nozzle (`KProfileEntry::nozzle_sn`), dropped without a position.

#### Trait Implementations

##### `impl Clone for IdexCaliDelEntry`

- <span id="idexcalidelentry-clone"></span>`fn clone(&self) -> IdexCaliDelEntry` — [`IdexCaliDelEntry`](#idexcalidelentry)

##### `impl Debug for IdexCaliDelEntry`

- <span id="idexcalidelentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for IdexCaliDelEntry`

- <span id="idexcalidelentry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for IdexCaliDelEntry`

##### `impl PartialEq for IdexCaliDelEntry`

- <span id="idexcalidelentry-partialeq-eq"></span>`fn eq(&self, other: &IdexCaliDelEntry) -> bool` — [`IdexCaliDelEntry`](#idexcalidelentry)

##### `impl Serialize for IdexCaliDelEntry`

- <span id="idexcalidelentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `IdexCaliDelPayload`

```rust
struct IdexCaliDelPayload {
    pub command: &'static str,
    pub target: IdexCaliDelEntry,
    pub sequence_id: crate::mqtt::commands::ClampedTaskId,
}
```

Inner payload for [`IdexCaliDelRequest`](#idexcalidelrequest).

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"extrusion_cali_del"`.

- **`target`**: `IdexCaliDelEntry`

  The entry to delete, flattened into `print`.

- **`sequence_id`**: `crate::mqtt::commands::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

#### Trait Implementations

##### `impl Clone for IdexCaliDelPayload`

- <span id="idexcalidelpayload-clone"></span>`fn clone(&self) -> IdexCaliDelPayload` — [`IdexCaliDelPayload`](#idexcalidelpayload)

##### `impl Debug for IdexCaliDelPayload`

- <span id="idexcalidelpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for IdexCaliDelPayload`

- <span id="idexcalidelpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `KProfileEntry`

```rust
struct KProfileEntry {
    pub cali_idx: i32,
    pub filament_id: String,
    pub nozzle_diameter: Option<String>,
    pub nozzle_id: String,
    pub extruder_id: u8,
    pub name: String,
    pub k_value: String,
    pub n_coef: Option<String>,
    pub setting_id: String,
    pub ams_id: i32,
    pub tray_id: i32,
    pub slot_id: i32,
    pub nozzle_pos: Option<i32>,
    pub nozzle_sn: Option<String>,
}
```

Structured representation of a Linear Advance calibration profile entry on the printer.

Every field is optional on the read side, defaulting as BambuStudio's
`from_json(PACalibResult)` does (`DevCalib.cpp`): one entry missing a key must not fail
the whole `extrusion_cali_get` reply, which `get_k_profiles` would then wait out as a timeout
(#314).

#### Fields

- **`cali_idx`**: `i32`

  Database index corresponding to the stored slot (-1 indicates a fresh write, and is the
  default when the key is absent).
  
  Not serialized when negative: BambuStudio writes `cali_idx` only when it is `>= 0`, and
  leaving it out makes the printer allocate the next free slot.

- **`filament_id`**: `String`

  Preset identifier associated with the base filament category (e.g. `"GFA01"`).

- **`nozzle_diameter`**: `Option<String>`

  Physical orifice size matching the calibrated tool (e.g. `"0.4"`).
  
  Single-nozzle firmware omits this field per-entry (it only sets it once at the
  `ExtrusionCaliGetResponsePayload` envelope level) — callers reading a parsed response
  must fall back to the envelope's `nozzle_diameter` when this is `None`.
  
  `skip_serializing_if` matters on the write side: this same struct is the element type
  of `extrusion_cali_set`'s `filaments` array, so round-tripping an entry read back from
  single-nozzle firmware would otherwise emit `"nozzle_diameter":null` — a shape neither
  the read side nor `reference/07_diagnostics_hms.md` §7.2 ever shows.
  
  Bound permissively: firmware may send a diameter as a bare JSON number (`0.4`) rather
  than the quoted form the captures show, and a strict `Option<String>` fails the whole
  response on that shape rather than just this field.

- **`nozzle_id`**: `String`

  System designation of the target hotend profile structure (e.g. `"HS00-0.4"`).
  
  **The leading two characters are a flow code**, not a hardware id: `HH` = high flow,
  `HS` = standard. BambuStudio also reads `HE` as high flow (P1 high-flow PA profiles);
  `reference/07_diagnostics_hms.md` §7.2 lists every code. A printer can hold profiles for both against one diameter — an H2D was
  observed with 102 high-flow entries against 6 standard ones — and the same filament
  reads a different `k_value` through each, so the code is load-bearing when resolving a
  slot to a profile.
  
  Two traps follow from that:
  
  * The **fitted** nozzle reports `HH01`, not `HH00`. Compare on the first **two**
    characters only; the trailing digits are the nozzle material (`01` = hardened steel),
    which BambuStudio always writes as `00` in a K-profile `nozzle_id`.
  * Some models declare this **empty on every profile** — an X1C was probed live with all
    eight entries empty here, against a four-digit `cali_idx` and a populated `setting_id`.
    Handle the emptiness directly; a model-capability flag is the wrong thing to gate on.
  
  See `reference/07_diagnostics_hms.md` §7.2 for the full slot-resolution rule, including
  why `cali_idx` alone does not identify a profile.

- **`extruder_id`**: `u8`

  Carriage layout indicator (0 = Right/Primary extruder, 1 = Left/Deputy extruder).

- **`name`**: `String`

  Custom user-defined name assigned to label the profile slot.

- **`k_value`**: `String`

  Calibrated Linear Advance constant serialized as a float string.
  
  Bound permissively for the same reason as [`nozzle_diameter`](#kprofileentry):
  firmware may send the numeric form (`0.02`) on the read side. A number is rendered back
  to its decimal text, so callers see one representation either way. `"0"` when absent,
  matching BambuStudio's `0.0` default.

- **`n_coef`**: `Option<String>`

  Extrusion coefficient parameters.
  
  Always serialized: `None` is written as `"0.0"`, which is what BambuStudio sends on a
  manual save.

- **`setting_id`**: `String`

  The filament preset's own id: a system preset such as `"GFSA00"`, or a user preset such
  as `"PFUS..."`.
  
  BambuStudio sends `filament_preset->setting_id` here (`MachineObject::command_set_pa_calibration`,
  `DeviceManager.cpp`). It is the same string `ams_filament_setting` sends.

- **`ams_id`**: `i32`

  AMS unit the profile is tied to (default 0). Always serialized.

- **`tray_id`**: `i32`

  Tray the profile is tied to (default 0). Always serialized.
  
  `0` for a profile not tied to a tray, as BambuStudio's `PACalibResult` (`Calib.hpp`) and
  bambuddy send. Avoid `-1`: at least X1C firmware spuriously reports `result: "fail"` for
  `extrusion_cali` writes using `tray_id: -1` even though the write still applies, so the
  ack `result` is not authoritative for such a write without cross-checking the profile
  actually landed.

- **`slot_id`**: `i32`

  Unit-local slot the profile is tied to (default 0). Always serialized.

- **`nozzle_pos`**: `Option<i32>`

  Position of the nozzle the profile belongs to, or `None` when it names none.
  
  `16 +` the rack slot for a nozzle in a rack. A negative value on the wire means "no
  position", as in BambuStudio (`DevCalib.cpp`), and reads as `None`. Keep it, with
  [`nozzle_sn`](#kprofileentry), when writing back a profile that was read: without the
  pair the profile loses its nozzle.

- **`nozzle_sn`**: `Option<String>`

  Serial number of that nozzle, paired with [`nozzle_pos`](#kprofileentry).
  
  [`ExtrusionCaliSetRequest::new`](#extrusioncalisetrequest) drops it when there is no position, and sends it empty
  when there is a position but no serial.

#### Implementations

- <span id="kprofileentry-rack-nozzle"></span>`fn rack_nozzle(&self) -> Option<RackNozzle<'_>>` — [`RackNozzle`](#racknozzle)

  Returns the physical nozzle this profile belongs to, or `None` when it names none.

  Pass it to `PrinterClient::select_k_profile()` when selecting this profile.

#### Trait Implementations

##### `impl Clone for KProfileEntry`

- <span id="kprofileentry-clone"></span>`fn clone(&self) -> KProfileEntry` — [`KProfileEntry`](#kprofileentry)

##### `impl Debug for KProfileEntry`

- <span id="kprofileentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for KProfileEntry`

- <span id="kprofileentry-default"></span>`fn default() -> Self`

  The defaults BambuStudio's `from_json(PACalibResult)` applies (`DevCalib.cpp`):
  `cali_idx` `-1` (a fresh write), `k_value` `"0"`, `ams_id`/`tray_id`/`slot_id` `0`,
  everything else empty.

##### `impl Deserialize<'de> for KProfileEntry`

- <span id="kprofileentry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for KProfileEntry`

##### `impl PartialEq for KProfileEntry`

- <span id="kprofileentry-partialeq-eq"></span>`fn eq(&self, other: &KProfileEntry) -> bool` — [`KProfileEntry`](#kprofileentry)

##### `impl Serialize for KProfileEntry`

- <span id="kprofileentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RackNozzle<'a>`

```rust
struct RackNozzle<'a> {
    pub position: i32,
    pub serial: Option<&'a str>,
}
```

The physical nozzle a K-profile belongs to, on a machine that files profiles per nozzle.

Sent as `nozzle_pos` and `nozzle_sn`. Get one from [`KProfileEntry::rack_nozzle`](#kprofileentry).

#### Fields

- **`position`**: `i32`

  Wire `nozzle_pos`: `16 +` the rack slot for a nozzle in a rack. Not sent when negative.

- **`serial`**: `Option<&'a str>`

  Wire `nozzle_sn`, or `None` when the printer reported no serial, which is sent as `""`.

#### Trait Implementations

##### `impl Clone for RackNozzle<'a>`

- <span id="racknozzle-clone"></span>`fn clone(&self) -> RackNozzle<'a>` — [`RackNozzle`](#racknozzle)

##### `impl Copy for RackNozzle<'a>`

##### `impl Debug for RackNozzle<'a>`

- <span id="racknozzle-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackNozzle<'a>`

##### `impl Hash for RackNozzle<'a>`

- <span id="racknozzle-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RackNozzle<'a>`

- <span id="racknozzle-partialeq-eq"></span>`fn eq(&self, other: &RackNozzle<'a>) -> bool` — [`RackNozzle`](#racknozzle)

### `StandardCaliDelEntry`

```rust
struct StandardCaliDelEntry {
    pub extruder_id: u8,
    pub cali_idx: i32,
    pub filament_id: String,
    pub nozzle_diameter: String,
    pub nozzle_id: String,
    pub setting_id: String,
    pub nozzle_pos: Option<i32>,
    pub nozzle_sn: Option<String>,
}
```

Deletion data fields utilized by standard single-nozzle databases (Schema A).

Serialized **flat into `print`**, not inside a `filaments` array: BambuStudio, bambuddy and
OrcaSlicer all send `extrusion_cali_del` that way (`reference/07_diagnostics_hms.md` §7.2,
#313).

#### Fields

- **`extruder_id`**: `u8`

  Carriage index of the entry being deleted — `0` on a single-nozzle printer.

- **`cali_idx`**: `i32`

  Index of the calibration entry to delete (`KProfileEntry::cali_idx`).

- **`filament_id`**: `String`

  Filament preset ID of the entry being deleted (`KProfileEntry::filament_id`).

- **`nozzle_diameter`**: `String`

  Nozzle diameter of the entry being deleted (`KProfileEntry::nozzle_diameter`).

- **`nozzle_id`**: `String`

  System nozzle profile designation of the entry being deleted (`KProfileEntry::nozzle_id`).

- **`setting_id`**: `String`

  Setting ID of the entry being deleted, validated by [`is_setting_id_valid`](#is-setting-id-valid).
  
  BambuStudio sends none on delete; bambuddy adds it on single-nozzle printers.

- **`nozzle_pos`**: `Option<i32>`

  Position of the nozzle the entry belongs to (`KProfileEntry::nozzle_pos`).

- **`nozzle_sn`**: `Option<String>`

  Serial number of that nozzle (`KProfileEntry::nozzle_sn`), dropped without a position.

#### Trait Implementations

##### `impl Clone for StandardCaliDelEntry`

- <span id="standardcalidelentry-clone"></span>`fn clone(&self) -> StandardCaliDelEntry` — [`StandardCaliDelEntry`](#standardcalidelentry)

##### `impl Debug for StandardCaliDelEntry`

- <span id="standardcalidelentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for StandardCaliDelEntry`

- <span id="standardcalidelentry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for StandardCaliDelEntry`

##### `impl PartialEq for StandardCaliDelEntry`

- <span id="standardcalidelentry-partialeq-eq"></span>`fn eq(&self, other: &StandardCaliDelEntry) -> bool` — [`StandardCaliDelEntry`](#standardcalidelentry)

##### `impl Serialize for StandardCaliDelEntry`

- <span id="standardcalidelentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `StandardCaliDelPayload`

```rust
struct StandardCaliDelPayload {
    pub command: &'static str,
    pub target: StandardCaliDelEntry,
    pub sequence_id: crate::mqtt::commands::ClampedTaskId,
}
```

Inner payload for [`StandardCaliDelRequest`](#standardcalidelrequest).

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"extrusion_cali_del"`.

- **`target`**: `StandardCaliDelEntry`

  The entry to delete, flattened into `print`.

- **`sequence_id`**: `crate::mqtt::commands::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

#### Trait Implementations

##### `impl Clone for StandardCaliDelPayload`

- <span id="standardcalidelpayload-clone"></span>`fn clone(&self) -> StandardCaliDelPayload` — [`StandardCaliDelPayload`](#standardcalidelpayload)

##### `impl Debug for StandardCaliDelPayload`

- <span id="standardcalidelpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for StandardCaliDelPayload`

- <span id="standardcalidelpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `ExtrusionCaliGetRequest`

```rust
type ExtrusionCaliGetRequest = crate::mqtt::commands::Print<ExtrusionCaliGetPayload>;
```

JSON request wrapper to trigger a complete dump of the stored calibration database.

# Firmware Quirk: Priming Required [REF-DIAG-KPROF]

The firmware ignores the first `extrusion_cali_get` command received after MQTTS
connection establishment. A dummy "priming" request must be sent first before the
real query will receive a response. `PrinterClient::get_k_profiles()` handles this
automatically — use `set_k_profile_primed(true)` to opt out if you manage priming
yourself.

### `ExtrusionCaliSelRequest`

```rust
type ExtrusionCaliSelRequest = crate::mqtt::commands::Print<ExtrusionCaliSelPayload>;
```

JSON request wrapper to bind a stored K-profile calibration entry to an AMS material slot [REF-AMS-MAP].

The `setting_id` field is intentionally omitted from this payload to prevent
database mislinking on the motion board.

### `ExtrusionCaliSetRequest`

```rust
type ExtrusionCaliSetRequest = crate::mqtt::commands::Print<ExtrusionCaliSetPayload>;
```

JSON request wrapper to create or overwrite calibration profile allocations.

### `IdexCaliDelRequest`

```rust
type IdexCaliDelRequest = crate::mqtt::commands::Print<IdexCaliDelPayload>;
```

JSON request wrapper targeting dual-nozzle IDEX profile deletions (Schema B) [REF-DIAG-KPROF].

### `StandardCaliDelRequest`

```rust
type StandardCaliDelRequest = crate::mqtt::commands::Print<StandardCaliDelPayload>;
```

JSON request wrapper targeting single-nozzle profile deletions (Schema A) [REF-DIAG-KPROF].


---

## Functions

### `is_setting_id_valid`

```rust
fn is_setting_id_valid(setting_id: &str) -> bool
```

Reports whether a calibration profile `setting_id` is acceptable, which is any non-empty string.

`setting_id` is the filament preset's own id: a system preset such as `"GFSA00"`, or a user
preset such as `"PFUS..."`. BambuStudio sends it unchanged from `filament_preset->setting_id`
(`MachineObject::command_set_pa_calibration` in `DeviceManager.cpp`, fed by
`cache_preset_info` in `CalibrationWizard.cpp`). No format rule is known, so only an empty id
is refused [REF-DIAG-KPROF].

