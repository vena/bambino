*[bambino](../index.md) / [diagnostics](index.md)*

---

# Module `diagnostics`

# Diagnostics & Calibration

Tools for interpreting printer health alerts and managing calibration data.

The [`hms`](hms/index.md) submodule decodes HMS (Health Management System) fault codes and print
error registers into human-readable alerts with severity levels. The [`kprofile`](kprofile/index.md)
submodule manages Linear Advance (K-factor) calibration profiles — querying the
printer's stored profiles, creating new ones, and deleting them (with separate
request types for standard and IDEX platforms).

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`hms`](hms/index.md) | mod | # HMS Diagnostic Telemetry Parsing & Unpacking Engine |
| [`kprofile`](kprofile/index.md) | mod | # Linear Advance (Pressure Advance / K-Profile) Calibration Database Builders |

## Modules

- [`hms`](hms/index.md) — # HMS Diagnostic Telemetry Parsing & Unpacking Engine
- [`kprofile`](kprofile/index.md) — # Linear Advance (Pressure Advance / K-Profile) Calibration Database Builders


---

## Types

### `DecodedHmsAlert`

```rust
struct DecodedHmsAlert {
    pub model: crate::models::PrinterModel,
    pub wiki_key: String,
    pub short_code: String,
    pub severity: HmsSeverity,
    pub module_id: u8,
    pub is_genuine_fault: bool,
}
```

Fully decoded representation of an active diagnostic entry from the `hms` telemetry array.

#### Fields

- **`model`**: `crate::models::PrinterModel`

  The printer model that reported the alert, which selects its [`wiki_url`](hms/index.md#decodedhmsalert) page.

- **`wiki_key`**: `String`

  The standard 16-character wiki troubleshooting key (`MMMM_MMMM_CCCC_CCCC`).

- **`short_code`**: `String`

  The local 8-character short-code format displayed on the physical LCD panel (`MMMM_CCCC`).

- **`severity`**: `HmsSeverity`

  Decoded physical severity rating of the active system alert.

- **`module_id`**: `u8`

  Unique identifier of the source hardware module executing under failure.

- **`is_genuine_fault`**: `bool`

  Flags whether this alert represents a genuine hardware fault rather than a progress or state step.

#### Implementations

- <span id="decodedhmsalert-wiki-url"></span>`fn wiki_url(&self, language: HmsWikiLanguage) -> String` — [`HmsWikiLanguage`](hms/index.md#hmswikilanguage)

  Builds a link to this alert's troubleshooting page on Bambu Lab's wiki.

  The link goes through Bambu Lab's redirector, as BambuStudio's does, because the page's
  real path contains a model family that can't be derived from the code [REF-DIAG-HMS-WIKI].
  This only formats the URL; it makes no request.

  The alert's `model` selects the page written for that printer. [`PrinterModel::Unknown`](../models/index.md#printermodel)
  leaves the choice to the redirector. Only the model's serial prefix goes into the URL,
  never a full serial number.

  A code with no page for the model redirects to [`HMS_WIKI_HOME_URL`](hms/index.md#hms-wiki-home-url).

  ```rust
  use bambino::diagnostics::{HmsWikiLanguage, decode_hms_alert};
  use bambino::models::PrinterModel;

  let alert = decode_hms_alert(PrinterModel::H2D, 0x0300_0100, 0x0001_0007);
  assert_eq!(
      alert.wiki_url(HmsWikiLanguage::English),
      "https://e.bambulab.com/index.php?e=0300010000010007&d=094&s=device_hms&lang=en",
  );
  ```

#### Trait Implementations

##### `impl Clone for DecodedHmsAlert`

- <span id="decodedhmsalert-clone"></span>`fn clone(&self) -> DecodedHmsAlert` — [`DecodedHmsAlert`](hms/index.md#decodedhmsalert)

##### `impl Debug for DecodedHmsAlert`

- <span id="decodedhmsalert-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DecodedHmsAlert`

##### `impl Hash for DecodedHmsAlert`

- <span id="decodedhmsalert-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for DecodedHmsAlert`

- <span id="decodedhmsalert-partialeq-eq"></span>`fn eq(&self, other: &DecodedHmsAlert) -> bool` — [`DecodedHmsAlert`](hms/index.md#decodedhmsalert)

### `DecodedPrintError`

```rust
struct DecodedPrintError {
    pub code: u32,
    pub short_code: String,
    pub module_id: u8,
    pub is_genuine_fault: bool,
}
```

Fully decoded representation of the primary system `print_error` register.

Unlike `hms[]` alerts, these codes don't map to wiki pages; use [`HMS_WIKI_HOME_URL`](hms/index.md#hms-wiki-home-url) where
a link is needed.

#### Fields

- **`code`**: `u32`

  The raw `print_error` register value this was decoded from — what the error-dialog
  commands (`PrinterClient::ignore_error_and_resume` and friends) take.

- **`short_code`**: `String`

  The local 8-character short-code format displayed on the physical LCD panel (`MMMM_CCCC`).

- **`module_id`**: `u8`

  Unpacked system module code where the primary print execution halted.

- **`is_genuine_fault`**: `bool`

  Flags whether this error register holds a genuine hardware failure block.

#### Trait Implementations

##### `impl Clone for DecodedPrintError`

- <span id="decodedprinterror-clone"></span>`fn clone(&self) -> DecodedPrintError` — [`DecodedPrintError`](hms/index.md#decodedprinterror)

##### `impl Debug for DecodedPrintError`

- <span id="decodedprinterror-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DecodedPrintError`

##### `impl Hash for DecodedPrintError`

- <span id="decodedprinterror-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for DecodedPrintError`

- <span id="decodedprinterror-partialeq-eq"></span>`fn eq(&self, other: &DecodedPrintError) -> bool` — [`DecodedPrintError`](hms/index.md#decodedprinterror)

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
holder (slot ignored) — which gives the cheat-sheet pairs on [`ExtrusionCaliSelRequest::new`](kprofile/index.md#extrusioncaliselrequest).
`slot_id` is the unit-local slot BambuStudio and bambuddy send beside it (#315): the caller's
slot on a four-slot unit, `0` on an AMS-HT or external holder. `ams_id` is the wire form (an
A2L's AMS Lite is `16`).

#### Implementations

- <span id="caliseladdress-new"></span>`fn new(ams_id: u8, slot_id: u8) -> Result<Self, Error>` — [`Error`](../error/index.md#error)

  Derives the address of slot `slot_id` on the unit at `ams_id` (telemetry or wire form).

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when no tray answers to that unit and slot.

- <span id="caliseladdress-new-for"></span>`fn new_for(quirks: &crate::quirks::ModelQuirks, ams_id: u8, slot_id: u8) -> Result<Self, Error>` — [`ModelQuirks`](../quirks/index.md#modelquirks), [`Error`](../error/index.md#error)

  Derives the address as [`new`](kprofile/index.md#caliseladdress) does, also accepting the external inputs `quirks` reports.

  On a rack with no fixed hotend, inputs `247..=253` (H3C) or `249..=253` (P3C) address like
  `254`/`255`: `tray_id` and `ams_id` are the
  input's own id and `slot_id` is `0`, because BambuStudio's `GetTrayIndexMap`
  (`DevFilaSystem.cpp`) maps every virtual tray to `{id, 0}`, and `extrusion_cali_sel` takes
  its `tray_id` from there (`AMSMaterialsSetting.cpp`).

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when no tray answers to that unit and slot.

#### Trait Implementations

##### `impl Clone for CaliSelAddress`

- <span id="caliseladdress-clone"></span>`fn clone(&self) -> CaliSelAddress` — [`CaliSelAddress`](kprofile/index.md#caliseladdress)

##### `impl Copy for CaliSelAddress`

##### `impl Debug for CaliSelAddress`

- <span id="caliseladdress-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for CaliSelAddress`

##### `impl Hash for CaliSelAddress`

- <span id="caliseladdress-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for CaliSelAddress`

- <span id="caliseladdress-partialeq-eq"></span>`fn eq(&self, other: &CaliSelAddress) -> bool` — [`CaliSelAddress`](kprofile/index.md#caliseladdress)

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

- <span id="extrusioncaligetresponse-from-reply"></span>`fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>>` — [`Error`](../error/index.md#error)

  Reads an `extrusion_cali_get` reply out of a report-topic payload.

  Works on the payload of a `TelemetryEvent::Command` message and of a
  `TelemetryEvent::Unknown` one alike. Single-nozzle firmware omits `nozzle_diameter` per
  entry and sets it only on the envelope, so each entry missing one is filled from the
  envelope (see [`KProfileEntry::nozzle_diameter`](kprofile/index.md#kprofileentry)).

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

- <span id="extrusioncaligetresponse-clone"></span>`fn clone(&self) -> ExtrusionCaliGetResponse` — [`ExtrusionCaliGetResponse`](kprofile/index.md#extrusioncaligetresponse)

##### `impl Debug for ExtrusionCaliGetResponse`

- <span id="extrusioncaligetresponse-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for ExtrusionCaliGetResponse`

- <span id="extrusioncaligetresponse-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for ExtrusionCaliGetResponse`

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

Serialized flat into `print`, as [`StandardCaliDelEntry`](kprofile/index.md#standardcalidelentry). `cali_idx` and `filament_id` are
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

- <span id="idexcalidelentry-clone"></span>`fn clone(&self) -> IdexCaliDelEntry` — [`IdexCaliDelEntry`](kprofile/index.md#idexcalidelentry)

##### `impl Debug for IdexCaliDelEntry`

- <span id="idexcalidelentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for IdexCaliDelEntry`

- <span id="idexcalidelentry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for IdexCaliDelEntry`

##### `impl PartialEq for IdexCaliDelEntry`

- <span id="idexcalidelentry-partialeq-eq"></span>`fn eq(&self, other: &IdexCaliDelEntry) -> bool` — [`IdexCaliDelEntry`](kprofile/index.md#idexcalidelentry)

##### `impl Serialize for IdexCaliDelEntry`

- <span id="idexcalidelentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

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
  
  Bound permissively for the same reason as [`nozzle_diameter`](kprofile/index.md#kprofileentry):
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
  [`nozzle_sn`](kprofile/index.md#kprofileentry), when writing back a profile that was read: without the
  pair the profile loses its nozzle.

- **`nozzle_sn`**: `Option<String>`

  Serial number of that nozzle, paired with [`nozzle_pos`](kprofile/index.md#kprofileentry).
  
  [`ExtrusionCaliSetRequest::new`](kprofile/index.md#extrusioncalisetrequest) drops it when there is no position, and sends it empty
  when there is a position but no serial.

#### Implementations

- <span id="kprofileentry-rack-nozzle"></span>`fn rack_nozzle(&self) -> Option<RackNozzle<'_>>` — [`RackNozzle`](kprofile/index.md#racknozzle)

  Returns the physical nozzle this profile belongs to, or `None` when it names none.

  Pass it to `PrinterClient::select_k_profile()` when selecting this profile.

#### Trait Implementations

##### `impl Clone for KProfileEntry`

- <span id="kprofileentry-clone"></span>`fn clone(&self) -> KProfileEntry` — [`KProfileEntry`](kprofile/index.md#kprofileentry)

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

- <span id="kprofileentry-partialeq-eq"></span>`fn eq(&self, other: &KProfileEntry) -> bool` — [`KProfileEntry`](kprofile/index.md#kprofileentry)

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

Sent as `nozzle_pos` and `nozzle_sn`. Get one from [`KProfileEntry::rack_nozzle`](kprofile/index.md#kprofileentry).

#### Fields

- **`position`**: `i32`

  Wire `nozzle_pos`: `16 +` the rack slot for a nozzle in a rack. Not sent when negative.

- **`serial`**: `Option<&'a str>`

  Wire `nozzle_sn`, or `None` when the printer reported no serial, which is sent as `""`.

#### Trait Implementations

##### `impl Clone for RackNozzle<'a>`

- <span id="racknozzle-clone"></span>`fn clone(&self) -> RackNozzle<'a>` — [`RackNozzle`](kprofile/index.md#racknozzle)

##### `impl Copy for RackNozzle<'a>`

##### `impl Debug for RackNozzle<'a>`

- <span id="racknozzle-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackNozzle<'a>`

##### `impl Hash for RackNozzle<'a>`

- <span id="racknozzle-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RackNozzle<'a>`

- <span id="racknozzle-partialeq-eq"></span>`fn eq(&self, other: &RackNozzle<'a>) -> bool` — [`RackNozzle`](kprofile/index.md#racknozzle)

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

  Setting ID of the entry being deleted, validated by [`is_setting_id_valid`](kprofile/index.md#is-setting-id-valid).
  
  BambuStudio sends none on delete; bambuddy adds it on single-nozzle printers.

- **`nozzle_pos`**: `Option<i32>`

  Position of the nozzle the entry belongs to (`KProfileEntry::nozzle_pos`).

- **`nozzle_sn`**: `Option<String>`

  Serial number of that nozzle (`KProfileEntry::nozzle_sn`), dropped without a position.

#### Trait Implementations

##### `impl Clone for StandardCaliDelEntry`

- <span id="standardcalidelentry-clone"></span>`fn clone(&self) -> StandardCaliDelEntry` — [`StandardCaliDelEntry`](kprofile/index.md#standardcalidelentry)

##### `impl Debug for StandardCaliDelEntry`

- <span id="standardcalidelentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for StandardCaliDelEntry`

- <span id="standardcalidelentry-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for StandardCaliDelEntry`

##### `impl PartialEq for StandardCaliDelEntry`

- <span id="standardcalidelentry-partialeq-eq"></span>`fn eq(&self, other: &StandardCaliDelEntry) -> bool` — [`StandardCaliDelEntry`](kprofile/index.md#standardcalidelentry)

##### `impl Serialize for StandardCaliDelEntry`

- <span id="standardcalidelentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `KProfileScope`

```rust
struct KProfileScope {
    pub filament_id: String,
    pub nozzle_diameter: String,
    pub extruder_id: Option<u8>,
    pub nozzle_flow: Option<crate::types::telemetry::NozzleFlow>,
}
```

What a slot's K-profile list and selection are scoped to, as BambuStudio fills them for its AMS material dialog.

Returned by [`PrinterClient::k_profile_scope`](../client/index.md#printerclient).
Pass [`filament_id`](kprofile_scope/index.md#kprofilescope) and [`nozzle_diameter`](kprofile_scope/index.md#kprofilescope) to
[`get_k_profiles`](../client/index.md#printerclient) and
[`select_k_profile`](../client/index.md#printerclient). To pick a slot's
profiles out of a reply the way Studio's `update_pa_profile_items` does, keep an entry whose
`filament_id` and
`nozzle_diameter` equal these, whose
`extruder_id` equals
[`extruder_id`](kprofile_scope/index.md#kprofilescope) when that is `Some`, and whose flow code (the first two
characters of `nozzle_id`) agrees with
[`nozzle_flow`](kprofile_scope/index.md#kprofilescope) when that is `Some`.

#### Fields

- **`filament_id`**: `String`

  The slot's filament preset id, its tray's `tray_info_idx` (for example `"GFA01"`).

- **`nozzle_diameter`**: `String`

  The diameter of the nozzle the slot feeds, as the wire string: one decimal place, for example `"0.4"`.
  
  BambuStudio's `slot_nozzle_diameter_str` is `setprecision(1)` of the nozzle's diameter.

- **`extruder_id`**: `Option<u8>`

  The extruder the slot feeds (`0` right/main, `1` left/deputy), or `None` on a printer with one extruder.
  
  BambuStudio's PA history filter applies the extruder only when
  `MachineObject::is_multi_extruders()`.

- **`nozzle_flow`**: `Option<crate::types::telemetry::NozzleFlow>`

  The nozzle's flow type, or `None` when the printer reports none.
  
  A nozzle reported only through the legacy `nozzle_diameter` field has none: BambuStudio
  defaults it to standard there, or to E3D high flow from a flag bambino does not read.

#### Trait Implementations

##### `impl Clone for KProfileScope`

- <span id="kprofilescope-clone"></span>`fn clone(&self) -> KProfileScope` — [`KProfileScope`](#kprofilescope)

##### `impl Debug for KProfileScope`

- <span id="kprofilescope-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for KProfileScope`

##### `impl PartialEq for KProfileScope`

- <span id="kprofilescope-partialeq-eq"></span>`fn eq(&self, other: &KProfileScope) -> bool` — [`KProfileScope`](#kprofilescope)

### `HmsSeverity`

```rust
enum HmsSeverity {
    Fatal,
    Serious,
    Warning,
    Info,
    Unknown,
}
```

Numerical classification of the severity level of an HMS diagnostic alert.

#### Variants

- **`Fatal`**

  Severe operational failure requiring immediate print execution halt.

- **`Serious`**

  High-priority alert requiring user intervention before execution resumes.

- **`Warning`**

  Non-blocking warning indicating minor runtime or environment issues.

- **`Info`**

  Routine information prompt or system state confirmation event.

- **`Unknown`**

  Fallback classification for unrecognized alert bounds.

#### Implementations

- <span id="hmsseverity-from-code"></span>`fn from_code(code: u32) -> Self`

  Extracts the severity level from the high 16 bits of the 32-bit `code` value.

  Bit representation: `(code >> 16) & 0xFFFF` [REF-DIAG-HMS]. Confirmed against
  BambuStudio's `parse_hms_info` (`DevHMS.cpp`, identical in OrcaSlicer) and
  pybambu's `get_HMS_severity`, both of which derive severity from `code >> 16`.

#### Trait Implementations

##### `impl Clone for HmsSeverity`

- <span id="hmsseverity-clone"></span>`fn clone(&self) -> HmsSeverity` — [`HmsSeverity`](hms/index.md#hmsseverity)

##### `impl Copy for HmsSeverity`

##### `impl Debug for HmsSeverity`

- <span id="hmsseverity-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for HmsSeverity`

##### `impl Hash for HmsSeverity`

- <span id="hmsseverity-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for HmsSeverity`

- <span id="hmsseverity-partialeq-eq"></span>`fn eq(&self, other: &HmsSeverity) -> bool` — [`HmsSeverity`](hms/index.md#hmsseverity)

### `HmsWikiLanguage`

```rust
enum HmsWikiLanguage {
    English,
    Chinese,
}
```

Language of the wiki page [`DecodedHmsAlert::wiki_url`](hms/index.md#decodedhmsalert) links to.

Bambu Lab's redirector was seen to serve only these two; it answered other language codes
with the English page.

#### Variants

- **`English`**

  English.

- **`Chinese`**

  Simplified Chinese.

#### Trait Implementations

##### `impl Clone for HmsWikiLanguage`

- <span id="hmswikilanguage-clone"></span>`fn clone(&self) -> HmsWikiLanguage` — [`HmsWikiLanguage`](hms/index.md#hmswikilanguage)

##### `impl Copy for HmsWikiLanguage`

##### `impl Debug for HmsWikiLanguage`

- <span id="hmswikilanguage-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for HmsWikiLanguage`

- <span id="hmswikilanguage-default"></span>`fn default() -> HmsWikiLanguage` — [`HmsWikiLanguage`](hms/index.md#hmswikilanguage)

##### `impl Eq for HmsWikiLanguage`

##### `impl Hash for HmsWikiLanguage`

- <span id="hmswikilanguage-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for HmsWikiLanguage`

- <span id="hmswikilanguage-partialeq-eq"></span>`fn eq(&self, other: &HmsWikiLanguage) -> bool` — [`HmsWikiLanguage`](hms/index.md#hmswikilanguage)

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

### `decode_hms_alert`

```rust
fn decode_hms_alert(model: crate::models::PrinterModel, attr: u32, code: u32) -> DecodedHmsAlert
```

**Types:** [`PrinterModel`](../models/index.md#printermodel), [`DecodedHmsAlert`](hms/index.md#decodedhmsalert)

Decodes an active entry from the `hms` telemetry array [REF-DIAG-HMS].

Unpacks the 32-bit `attr` and `code` parameters to reconstruct standard Wiki-slug
tracking variables, extract severity ratings, isolate module indexes, and filter
transient state updates.

`model` is only recorded on the alert, for [`DecodedHmsAlert::wiki_url`](hms/index.md#decodedhmsalert); it doesn't affect
the decoding. Pass [`PrinterModel::Unknown`](../models/index.md#printermodel) when it isn't known. For a connected printer,
`Telemetry::active_hms_alerts` supplies it.

### `decode_print_error`

```rust
fn decode_print_error(print_error: u32) -> Option<DecodedPrintError>
```

**Types:** [`DecodedPrintError`](hms/index.md#decodedprinterror)

Normalizes the 32-bit decimal `print_error` register into its active diagnostic short-code.

Under the over-the-wire telemetry channel, the `print_error` status is passed as a packed
decimal integer. Reconstructing this to LCD standards requires hex-string conversion
and formatting with an underscore separator [REF-DIAG-HMS].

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


---

## Constants

### `HMS_WIKI_HOME_URL`
```rust
const HMS_WIKI_HOME_URL: &str;
```

Bambu Lab's HMS index page, the fallback when a code has no page of its own.

Also the only wiki link to offer for a [`DecodedPrintError`](hms/index.md#decodedprinterror): no `print_error` code tested
had a page [REF-DIAG-HMS-WIKI].

