*[bambino](../index.md) / [mqtt](index.md)*

---

# Module `mqtt`

# MQTT Client & Command Serialization

Low-level MQTT v3.1.1 implementation for talking to Bambu Lab printers.

[`MqttClient`](client/index.md#mqttclient) handles the connection handshake, QoS 1 publish/subscribe,
keep-alive pings, and zombie detection. Keep-alive pings and read/write deadlines depend on
the [`TimerProvider`](../io/index.md#timerprovider) passed to `poll_telemetry`,
`publish_command` and `send_ping`, so pass a real platform timer. Zombie detection still
needs the caller to call `tick_zombie_check` periodically. The [`commands`](commands/index.md) submodule contains all
the serializable request structs (G-code dispatch, print control, AMS operations,
LED/fan/buzzer commands, etc.) that get published to the printer's command topic.

Most users should use [`PrinterClient`](../client/index.md#printerclient) instead of this module
directly — it wraps `MqttClient` with higher-level methods and safety checks.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`client`](client/index.md) | mod | # Lightweight, Transport-Agnostic MQTT v3.1.1 Client Session |
| [`commands`](commands/index.md) | mod | # MQTT Command Payloads & Serialization Builders |
| [`MQTTS_PORT`](#mqtts-port) | const | MQTT-over-TLS port every Bambu printer's local broker listens on. |

## Modules

- [`client`](client/index.md) — # Lightweight, Transport-Agnostic MQTT v3.1.1 Client Session
- [`commands`](commands/index.md) — # MQTT Command Payloads & Serialization Builders


---

## Types

### `EchoKey`

```rust
struct EchoKey {
    pub command: String,
    pub sequence_id: u32,
}
```

The `(command, sequence_id)` pair that ties a command to its echo [REF-MQTT-ACK].

Both halves are required: background `push_status` telemetry carries its own independent
`sequence_id` counter under the same shape, so a number match alone can be a different
message.

#### Fields

- **`command`**: `String`

  The wire command name.

- **`sequence_id`**: `u32`

  The `sequence_id`, decoded from whichever form (decimal string or number) it was sent in.

#### Trait Implementations

##### `impl Clone for EchoKey`

- <span id="echokey-clone"></span>`fn clone(&self) -> EchoKey` — [`EchoKey`](client/index.md#echokey)

##### `impl Debug for EchoKey`

- <span id="echokey-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for EchoKey`

##### `impl PartialEq for EchoKey`

- <span id="echokey-partialeq-eq"></span>`fn eq(&self, other: &EchoKey) -> bool` — [`EchoKey`](client/index.md#echokey)

### `MqttClient<IO: AsyncIo>`

```rust
struct MqttClient<IO: AsyncIo> {
    // [REDACTED: Private Fields]
}
```

Lightweight MQTT client session running over an established `AsyncIo` stream.

#### Implementations

- <span id="mqttclient-connect"></span>`async fn connect(stream: IO, serial: &str, access_code: &str) -> Result<Self, Error>` — [`Error`](../error/index.md#error)

  Executes a secure local network connection handshake and subscription loop with the printer.

  **Authentication Note:** If the printer's physical broker rejects credentials due to
  an invalid access code, this function returns `Error::AccessDenied`.

  A message the broker publishes before its SUBACK is acknowledged and buffered;
  [`poll_telemetry`](client/index.md#mqttclient) returns it first.

  **Unbounded by design — callers must supply their own deadline.** The CONNECT/CONNACK
  and SUBSCRIBE/SUBACK writes and reads inside this function have no internal timeout
  (`DummyTimer` is used throughout, so a stalled peer hangs this call forever). This is
  safe for `PrinterClient::ensure_mqtt()`, the sole production call site, because it
  wraps the *entire* dial+connect sequence in `race_against_connect_timeout`. A caller
  invoking `MqttClient::connect()` directly (bypassing `PrinterClient`) gets no such
  bound and must wrap this call in its own timeout (e.g. `tokio::time::timeout`) against
  a peer that stalls before CONNACK/SUBACK.

- <span id="mqttclient-serial"></span>`fn serial(&self) -> &str`

  Returns the serial number this client authenticated with.

- <span id="mqttclient-publish-command"></span>`async fn publish_command<T: TimerProvider>(&mut self, payload: &[u8], timer: &T) -> Result<u16, Error>` — [`Error`](../error/index.md#error)

  Submits a serialized JSON command payload to the printer's request channel.

  **In-flight Bounds Verification:**
  If the unacknowledged queue size equals or exceeds `MQTT_IN_FLIGHT_LIMIT`, this function
  returns [`Error::Backpressure`](../error/index.md#error) without sending, to protect memory space and prevent
  packet drift [REF-MQTT-CONN]. A saturated queue is not a timeout — retrying immediately
  will not clear it; drain it by servicing PUBACKs (`poll_wire`) or let
  `tick_zombie_check` age the entries out.

  Payloads larger than `MQTT_MAX_PAYLOAD_BYTES` are rejected with
  [`Error::ProtocolViolation`](../error/index.md#error) rather than encoded, mirroring the read path's own cap.

  `timer` bounds the write (see `write_frame_with_timer`) and stamps the keepalive clock.
  Pass a real platform timer: a timer without a real clock
  ([`TimerProvider::has_real_clock`](../io/index.md#timerprovider)) makes the write unbounded.

- <span id="mqttclient-poll-telemetry"></span>`async fn poll_telemetry<T: TimerProvider>(&mut self, timer: &T) -> Result<MqttMessage, Error>` — [`MqttMessage`](client/index.md#mqttmessage), [`Error`](../error/index.md#error)

  Returns the next MQTT message, draining any buffered messages first.

  Messages are buffered when request-response methods (e.g. `get_version()`) read
  non-matching messages off the wire while waiting for a specific response. This
  method drains those buffered messages in FIFO order before reading new packets
  from the wire.

  Handles MQTT protocol frames transparently: sends `PUBACK` for incoming QoS 1
  publishes, clears matching packet IDs from the in-flight tracker on `PUBACK`,
  and acknowledges `PINGRESP` — only application-level `PUBLISH` payloads are
  returned.

  A file transfer on the same task keeps the session alive meanwhile and buffers what
  arrives, so those messages are returned here afterwards, in order
  (`.claude/rules/transfer-keepalive.md`).

  `timer` drives the keepalive PINGREQ the CONNECT keepalive obliges this client to send,
  and the 30s per-read deadline. Pass a real platform
  timer: with one that has no real clock ([`TimerProvider::has_real_clock`](../io/index.md#timerprovider)) no keepalive
  is sent, so the broker drops the connection after about 45s of outbound silence, and a
  stalled read blocks forever.

- <span id="mqttclient-send-ping"></span>`async fn send_ping<T: TimerProvider>(&mut self, timer: &T) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Dispatches an asynchronous `PINGREQ` keep-alive frame to maintain socket validity.

  `timer` bounds the write (see `write_frame_with_timer`). `poll_telemetry` already pings
  when one is due, so calling this is only needed when not polling.

- <span id="mqttclient-is-poisoned"></span>`fn is_poisoned(&self) -> bool`

  Returns true once either side of the stream is permanently desynced.

  The write side poisons when a write fails, times out or is cancelled part-way (its future
  dropped, by a `select!` or a timeout): it may have put a partial frame on the wire and,
  unlike a read, has no resumable progress state, so every later `publish_command`,
  `send_ping` and automatic PUBACK returns `ConnectionAborted`. The read side poisons on a
  malformed length prefix or an oversized frame, after which every read returns
  `InvalidInput`. Either way the client can never recover; the correct response is to drop
  the connection and reconnect (`PrinterClient::disconnect_mqtt()`), not to retry. Messages
  already buffered are still there to take with [`poll_telemetry`](client/index.md#mqttclient).

- <span id="mqttclient-tick-zombie-check"></span>`fn tick_zombie_check(&mut self, elapsed_secs: u32) -> Result<(), Liveness>` — [`Liveness`](client/index.md#liveness)

  Advances the liveness clocks by `elapsed_secs` and reports the first violated condition.

  Two independent conditions, checked in this order:

  1. [`Liveness::WriteZombie`]: a published command has gone [`MQTT_ZOMBIE_TIMEOUT_SECS`](client/index.md#mqtt-zombie-timeout-secs)
     with no answer [REF-MQTT-ZOMBIE].
  2. [`Liveness::Stale`]: no packets of any kind for `MQTT_STALE_CONNECTION_SECS` (60s),
     a silently dropped connection [REF-MQTT-CONN].

  Both mean the connection should be dropped and re-established.

- <span id="mqttclient-in-flight-count"></span>`fn in_flight_count(&self) -> usize`

  Returns the number of current un-acknowledged QoS 1 packets.

#### Trait Implementations

### `MqttMessage`

```rust
struct MqttMessage {
    pub topic: String,
    pub payload: Vec<u8>,
}
```

Incoming MQTT message details parsed from the wire.

#### Fields

- **`topic`**: `String`

  Full MQTT topic string the message arrived on (e.g. "device/{serial}/report").

- **`payload`**: `Vec<u8>`

  Raw JSON payload bytes as received off the wire.

#### Trait Implementations

##### `impl Clone for MqttMessage`

- <span id="mqttmessage-clone"></span>`fn clone(&self) -> MqttMessage` — [`MqttMessage`](client/index.md#mqttmessage)

##### `impl Debug for MqttMessage`

- <span id="mqttmessage-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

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

- <span id="clampedtaskid-clone"></span>`fn clone(&self) -> ClampedTaskId` — [`ClampedTaskId`](commands/index.md#clampedtaskid)

##### `impl Copy for ClampedTaskId`

##### `impl Debug for ClampedTaskId`

- <span id="clampedtaskid-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for ClampedTaskId`

- <span id="clampedtaskid-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for ClampedTaskId`

##### `impl Hash for ClampedTaskId`

- <span id="clampedtaskid-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for ClampedTaskId`

- <span id="clampedtaskid-partialeq-eq"></span>`fn eq(&self, other: &ClampedTaskId) -> bool` — [`ClampedTaskId`](commands/index.md#clampedtaskid)

##### `impl Serialize for ClampedTaskId`

- <span id="clampedtaskid-serialize"></span>`fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<<S as >::Ok, <S as >::Error>`

##### `impl ToString for ClampedTaskId`

- <span id="clampedtaskid-tostring-to-string"></span>`fn to_string(&self) -> String`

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

- <span id="dryingparams-clone"></span>`fn clone(&self) -> DryingParams` — [`DryingParams`](commands/ams/index.md#dryingparams)

##### `impl Debug for DryingParams`

- <span id="dryingparams-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for DryingParams`

- <span id="dryingparams-default"></span>`fn default() -> DryingParams` — [`DryingParams`](commands/ams/index.md#dryingparams)

##### `impl Eq for DryingParams`

##### `impl PartialEq for DryingParams`

- <span id="dryingparams-partialeq-eq"></span>`fn eq(&self, other: &DryingParams) -> bool` — [`DryingParams`](commands/ams/index.md#dryingparams)

### `MultiSlotChangeEntry`

```rust
struct MultiSlotChangeEntry {
    pub ams_id: i32,
    pub slot_id: i32,
}
```

One slot of a [`MultiSlotAmsChangeFilamentRequest`](commands/ams/index.md#multislotamschangefilamentrequest)'s `request_array`.

#### Fields

- **`ams_id`**: `i32`

  Wire AMS unit id.

- **`slot_id`**: `i32`

  Slot as encoded for the direction: the plain slot on a load; on an unload `255 - slot` for a
  rack unit and the `255` sentinel for any other.

#### Trait Implementations

##### `impl Clone for MultiSlotChangeEntry`

- <span id="multislotchangeentry-clone"></span>`fn clone(&self) -> MultiSlotChangeEntry` — [`MultiSlotChangeEntry`](commands/ams/index.md#multislotchangeentry)

##### `impl Copy for MultiSlotChangeEntry`

##### `impl Debug for MultiSlotChangeEntry`

- <span id="multislotchangeentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for MultiSlotChangeEntry`

##### `impl PartialEq for MultiSlotChangeEntry`

- <span id="multislotchangeentry-partialeq-eq"></span>`fn eq(&self, other: &MultiSlotChangeEntry) -> bool` — [`MultiSlotChangeEntry`](commands/ams/index.md#multislotchangeentry)

##### `impl Serialize for MultiSlotChangeEntry`

- <span id="multislotchangeentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleRack`

```rust
struct NozzleRack {
    pub slot_extruders: Vec<i32>,
    pub rack_nozzle_id: i32,
}
```

Tool-changer rack routing for a print job: both inputs [`resolve_rack_nozzle_mapping`](commands/print_job/index.md#resolve-rack-nozzle-mapping) needs.

#### Fields

- **`slot_extruders`**: `Vec<i32>`

  Extruder index per filament slot, negative for unprinted slots.

- **`rack_nozzle_id`**: `i32`

  Physical nozzle ID of the rack position the printer currently reports as live, in the
  model's [`rack_nozzle_ids`](../quirks/index.md#modelquirks) (`16..=21` on an
  H2C, `16..=24` on an H3C). The caller must supply this because
  the mounted hotend can change between slicing and dispatch, and bambino does not model
  rack telemetry.

#### Trait Implementations

##### `impl Clone for NozzleRack`

- <span id="nozzlerack-clone"></span>`fn clone(&self) -> NozzleRack` — [`NozzleRack`](commands/print_job/index.md#nozzlerack)

##### `impl Debug for NozzleRack`

- <span id="nozzlerack-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleRack`

##### `impl PartialEq for NozzleRack`

- <span id="nozzlerack-partialeq-eq"></span>`fn eq(&self, other: &NozzleRack) -> bool` — [`NozzleRack`](commands/print_job/index.md#nozzlerack)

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

  Filename of the `.3mf` file (e.g. "job.3mf"), on the card unless [`file_location`](commands/print_job/index.md#printjobconfig) says otherwise.

- **`plate_gcode_path`**: `String`

  Sliced plate gcode path inside the `.3mf` (e.g. "Metadata/plate_1.gcode").

- **`subtask_name`**: `String`

  User-friendly label for the print queue task.
  
  [`PrintJobConfig::new`](commands/print_job/index.md#printjobconfig) derives it from `job_filename`; set it with
  [`subtask_name`](commands/print_job/index.md#printjobconfig).

- **`raw_subtask_id`**: `Option<u64>`

  The tracking identifier shared by `subtask_id`, `project_id` and `task_id`, before clamping (see `ClampedTaskId`).
  
  `None` (the default) uses the start request's own sequence id, which is fresh per
  submission. Set it with [`subtask_id`](commands/print_job/index.md#printjobconfig). It stays an unclamped `u64`
  until `ProjectFileRequest::from_config` converts it.

- **`bed_type`**: `BedType`

  The bed plate type sent as `bed_type`; [`BedType::Auto`](commands/print_job/index.md#bedtype) by default.
  
  What BambuStudio sends for a file already on the printer is the bed type of the plate
  open in its own project (`PrintJob::process`, `curr_plate->get_bed_type(true)` when
  `plate_data.is_valid` is false), not the file's, so `Auto` is the default. A caller that
  wants the file's plate type reads it from the file with
  [`ProjectRead::bed_type`](../ftps/project/index.md) (from
  [`PrinterClient::read_project`](../client/index.md#printerclient) or
  [`read_print_dialog`](../client/index.md#printerclient)). The file records
  it in `Metadata/model_settings.config` per plate (`bed_type`, only when the plate
  overrides) or `Metadata/project_settings.config` (`curr_bed_type`), BambuStudio
  `_add_model_config_file_to_archive` (`bbs_3mf.cpp`); [`BedType::from_slicer_name`](commands/print_job/index.md#bedtype) parses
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

  AMS routing, set by [`with_ams`](commands/print_job/index.md#printjobconfig), [`with_ams_mapping2`](commands/print_job/index.md#printjobconfig) or [`with_ams_mapping_result`](commands/print_job/index.md#printjobconfig).
  
  `None` is a job with no mapping, which `start_print` refuses unless
  [`external_spool`](commands/print_job/index.md#printjobconfig) chose the external spool: that job is sent with
  `use_ams: false`.

- **`nozzle_routing`**: `Option<NozzleRouting>`

  Tool-changer nozzle routing, set via [`PrintJobConfig::with_nozzle_rack`](commands/print_job/index.md#printjobconfig) or [`PrintJobConfig::with_nozzle_mapping`](commands/print_job/index.md#printjobconfig).
  
  Only consulted on a model whose quirks report `has_nozzle_rack`.

- **`pa_profile_shared_by_type`**: `Option<bool>`

  BambuStudio's per-job "Nozzles and filaments of the same type share the same PA profile" switch; `None` sends nothing.
  
  Set it with [`pa_profile_sharing`](commands/print_job/index.md#printjobconfig), which describes the wire
  encoding and its sources.

- **`file_location`**: `JobFileLocation`

  Where the printer finds the file; [`JobFileLocation::Card`](commands/print_job/index.md#jobfilelocation) unless
  [`from_internal_storage`](commands/print_job/index.md#printjobconfig) was called.

- **`sliced_for`**: `SlicedFor`

  The printer model the file was sliced for, which
  [`start_print`](../client/index.md#printerclient) checks against the printer's own.
  
  [`SlicedFor::NotSupplied`](commands/print_job/index.md#slicedfor) until [`sliced_for`](commands/print_job/index.md#printjobconfig) or
  [`model_unchecked`](commands/print_job/index.md#printjobconfig) is called. While it is `NotSupplied`,
  `start_print` reads the file's `slice_info.config` through the port-6000 file tunnel where
  the printer serves it, over FTPS (a read of the whole file) where it doesn't, and refuses
  when the read fails. A caller can instead read a local copy with
  [`read_project`](../ftps/project/index.md) or override. The tunnel lookup
  is not verified on hardware (#637), nor is the FTPS read's timing (#717).

#### Implementations

- <span id="printjobconfig-new"></span>`fn new(job_filename: &str, plate_gcode_path: &str) -> Self`

  Builds a job config for a file and plate, with the defaults below.

  Bed leveling and flow calibration are on, first-layer inspection is on, **timelapse
  recording is off** (opt in with [`timelapse`](commands/print_job/index.md#printjobconfig)), vibration compensation is
  off, there is no AMS mapping, and nozzle-offset calibration is `Auto` on a model with more than one nozzle (the printer
  runs it only if the offsets weren't calibrated recently) and off on the others.

  For a file already on the printer, the three values a job needs besides its name and
  plate default as follows (`reference/03_mqtt_telemetry.md`, "Defaults for a file already
  on the printer"):

  - `subtask_name` is `job_filename` without a trailing `.gcode.3mf`, else without a
    trailing `.3mf`, as BambuStudio derives it. Override with
    [`subtask_name`](commands/print_job/index.md#printjobconfig).
  - the task id is the start request's own sequence id. Override with
    [`subtask_id`](commands/print_job/index.md#printjobconfig).
  - `bed_type` is [`BedType::Auto`](commands/print_job/index.md#bedtype). Override with [`bed_type`](commands/print_job/index.md#printjobconfig).

  **A config with no mapping is refused by `start_print`.** A job sliced for AMS slots and
  sent with `use_ams: false` prints from the external spool, and BambuStudio keeps Send
  disabled until a mapping is valid. Pass the mapping through
  [`with_ams_mapping_result`](commands/print_job/index.md#printjobconfig) (a
  [`derive_ams_mapping`](../client/index.md#printerclient) result),
  [`with_ams_mapping2`](commands/print_job/index.md#printjobconfig) or [`with_ams`](commands/print_job/index.md#printjobconfig), or choose
  the external spool explicitly with [`external_spool`](commands/print_job/index.md#printjobconfig). Read the
  plate's filaments for a derived mapping with
  [`ProjectRead::plate_filaments`](../ftps/project/index.md). See
  `reference/05_materials_ams.md`, "Choosing a Mapping When the User Is Not Asked".

  The job is for a file at the card root unless the location is changed:
  `start_print` refuses a folder path here; see [`JobFileLocation::Card`](commands/print_job/index.md#jobfilelocation).

- <span id="printjobconfig-for-file"></span>`fn for_file(file: &PrinterFile, plate_gcode_path: &str) -> Result<Self, Error>` — [`PrinterFile`](../client/index.md#printerfile), [`Error`](../error/index.md#error)

  Builds a job config for a file the printer listed, deriving where the printer finds it from the listing.

  Takes the defaults of [`new`](commands/print_job/index.md#printjobconfig). The file's own address decides the rest:

  - A card file listed over FTPS (a P1 or A1, or any printer without the file tunnel) is
    [`JobFileLocation::CardPath`](commands/print_job/index.md#jobfilelocation), with `job_filename` the listed path. It sends
    `url: "file://<card mount><path>"`, so on a P1S `/cache/x.3mf` is
    `file:///sdcard/cache/x.3mf` and `/x.3mf` is `file:///sdcard/x.3mf` (measured, #765).
    On a model whose card mount isn't known it sends `ftp://<path without its leading />`,
    which reaches only the card root, so `start_print` refuses a file in a folder there.
  - A file the file tunnel listed, on the card or internal storage, sends
    `url: "file://<listed path>"` ([`JobFileLocation::DevicePath`](commands/print_job/index.md#jobfilelocation), unverified on hardware);
    `job_filename` is the listed absolute path.

  `file` is the base name in both cases, as BambuStudio sends it. `start_print`'s model
  lookup finds the file by its listed address, not its name, so two files with one name in
  different folders can't be mixed up.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) for a file whose url the crate can't vouch for: one whose name
  isn't a `.3mf`, a card path that isn't
  absolute, or a tunnel listing that gave no absolute `path`.

- <span id="printjobconfig-subtask-name"></span>`fn subtask_name(self, name: &str) -> Self`

  Sets the print queue task's label, replacing the one [`new`](commands/print_job/index.md#printjobconfig) derived from the file name.

- <span id="printjobconfig-subtask-id"></span>`fn subtask_id(self, id: u64) -> Self`

  Sets the identifier shared by the job's `subtask_id`, `project_id` and `task_id`, instead of the request's own sequence id.

  It must be fresh per submission: bambuddy mints one per start and reuses it for all three
  because the firmware continues a task whose id repeats (bambuddy #1042/#1011). Clamped to
  the 32-bit signed range when the request is built.

- <span id="printjobconfig-bed-type"></span>`fn bed_type(self, bed_type: BedType) -> Self` — [`BedType`](commands/print_job/index.md#bedtype)

  Sets the bed plate type the job sends; see [`bed_type`](commands/print_job/index.md#printjobconfig) for what the default is and why.

- <span id="printjobconfig-external-spool"></span>`fn external_spool(self) -> Self`

  Chooses to print from the external spool, with no AMS mapping (`use_ams: false`).

  The explicit opt-in [`start_print`](../client/index.md#printerclient) requires
  when a job has no mapping. BambuStudio on a printer without an AMS maps each filament to
  the external spool explicitly. Replaces any mapping set before it.

- <span id="printjobconfig-with-ams-mapping-result"></span>`fn with_ams_mapping_result(self, result: AmsMappingResult) -> Self` — [`AmsMappingResult`](../ams/auto_map/index.md#amsmappingresult)

  Takes the mapping of a [`derive_ams_mapping`](../client/index.md#printerclient) result and remembers which filaments it left unmatched.

  Sends what [`with_ams_mapping2`](commands/print_job/index.md#printjobconfig) would send for the same
  `mapping2`. [`start_print`](../client/index.md#printerclient) refuses the job
  while any filament is unmatched, with no override: BambuStudio's send refuses a mapping
  that doesn't place every filament on a tray the printer reports
  (`DevMappingUtil::is_valid_mapping_result`, `DeviceCore/DevMapping.cpp`). A mapping the
  user chose by hand goes through [`with_ams_mapping2`](commands/print_job/index.md#printjobconfig).

  Replaces any other mapping, and any [`external_spool`](commands/print_job/index.md#printjobconfig) choice.

- <span id="printjobconfig-require-matching-materials"></span>`fn require_matching_materials(self, filaments: PlateFilaments) -> Self` — [`PlateFilaments`](../ftps/project/index.md#platefilaments)

  Makes [`start_print`](../client/index.md#printerclient) refuse a mapping that feeds one of `filaments` from a tray that can't print it.

  `filaments` is the plate this job prints, from
  [`ProjectRead::plate_filaments`](../ftps/project/index.md), from
  [`read_project`](../ftps/project/index.md) or
  [`PrinterClient::read_project`](../client/index.md#printerclient); its
  [`plate`](../ftps/project/slice_info/index.md#platefilaments) must be the one `plate_gcode_path` names, or `start_print`
  refuses with [`Error::InvalidArgument`](../error/index.md#error). After its other mapping checks `start_print` runs
  [`check_ams_mapping`](../client/index.md#printerclient)'s comparison and
  refuses with [`Error::MappingMismatch`](../error/index.md#error) on a blocking finding (an unmapped filament, a tray
  the printer doesn't report, an empty tray, a tray of another material), publishing
  nothing. The warnings (an external spool of another type, one spool shared by several
  kinds of filament, a flat channel that names no single tray) are sent and come back in
  `PrintStarted::findings`.

  Without this, a mismatching mapping is sent.

- <span id="printjobconfig-sliced-for"></span>`fn sliced_for(self, printer_model_id: Option<String>) -> Self`

  Supplies the printer type id the file was sliced for, so [`start_print`](../client/index.md#printerclient) can refuse a file for another model.

  `Some(id)` is the file's `printer_model_id`, from
  [`ProjectRead::sliced_for`](../ftps/project/index.md) or
  `PrinterFile::sliced_for`. `None` says the file
  was read and records no id, which is refused like a mismatch. See [`SlicedFor`](commands/print_job/index.md#slicedfor).

- <span id="printjobconfig-model-unchecked"></span>`fn model_unchecked(self) -> Self`

  Sends the job even when the file was sliced for another model, or records none.

  A job that never calls [`sliced_for`](commands/print_job/index.md#printjobconfig) doesn't need this:
  [`start_print`](../client/index.md#printerclient) reads the id from the printer
  itself, through the file tunnel where the printer serves it and over FTPS on one without
  (P1 and A1 series). Call this only when that read fails and no local copy is at hand for
  [`read_project`](../ftps/project/index.md), or for a model you know accepts
  the file though BambuStudio doesn't list it.

  **Don't add this casually.** A file's start G-code is written for the model it was sliced
  for. An A1 file started on a P1S turned the soft endstops off and commanded X -48.2, 66 mm
  past anything the P1S's own start G-code commands, and the printer made loud grinding
  noises (#657). Use it only when the printer's own model really accepts the file.

- <span id="printjobconfig-from-internal-storage"></span>`fn from_internal_storage(self) -> Self`

  Prints `job_filename` from internal storage, where [`FileTunnelClient::upload`](../file_tunnel/index.md) to `emmc` put it, instead of from the card.

  Sends `url: "brtc://emmc/<job_filename>"`; see [`JobFileLocation::InternalStorage`](commands/print_job/index.md#jobfilelocation).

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
  [`require_matching_materials`](commands/print_job/index.md#printjobconfig), or call
  [`check_ams_mapping`](../client/index.md#printerclient) first; both resolve a
  flat channel to its tray where it names one.

  At most 32 entries are sent. Unmapped entries past the 32nd are cut, and `start_print`
  refuses a mapping that names a tray there.

  Replaces any mapping set by [`with_ams_mapping2`](commands/print_job/index.md#printjobconfig).

- <span id="printjobconfig-with-ams-mapping2"></span>`fn with_ams_mapping2(self, mapping2: Vec<AmsMapping2Entry>) -> Self` — [`AmsMapping2Entry`](../ams/mapping/index.md#amsmapping2entry)

  Enables AMS with structured per-nozzle sub-mappings (`ams_mapping2`); the flat array is
  derived from them.

  This is the hand-picked path, and it gets only three checks:
  [`start_print`](../client/index.md#printerclient) refuses a mapping with nothing
  mapped, one naming a tray the printer doesn't report, or one naming a tray past the 32nd
  entry (unmapped entries past it are cut). **An entry left
  [`UNMAPPED`](../ams/mapping/index.md#amsmapping2entry) is sent**: it can't be told from a filament index
  the plate doesn't use, so you are responsible for mapping every filament the plate uses,
  each to a tray of the file's material. [`require_matching_materials`](commands/print_job/index.md#printjobconfig)
  makes `start_print` check both, and
  [`check_ams_mapping`](../client/index.md#printerclient) reports them without
  sending.
  For a [`derive_ams_mapping`](../client/index.md#printerclient) result use
  [`with_ams_mapping_result`](commands/print_job/index.md#printjobconfig), which is refused while any
  filament is unmatched.

  Replaces any mapping set by [`with_ams`](commands/print_job/index.md#printjobconfig).

- <span id="printjobconfig-bed-leveling"></span>`fn bed_leveling(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](commands/print_job/index.md#calibrationmode)

  Enables or disables automatic bed leveling for this job.

- <span id="printjobconfig-flow-calibration"></span>`fn flow_calibration(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](commands/print_job/index.md#calibrationmode)

  Enables or disables flow calibration for this job.

  This is the printer's automatic flow dynamics (pressure advance) calibration. Whether the
  printer runs it is `Capabilities::pa_calibration_support`;
  the field is sent either way, as before that answer existed. `CalibrationMode::Auto` is
  narrower: [`PrinterClient::start_print`](../client/index.md#printerclient) refuses
  it unless `Capabilities::pa_calibration_auto_support`
  allows it.

  With calibration Off, each slot's manually set K-value (PA profile) applies instead; see
  [`pa_profile_sharing`](commands/print_job/index.md#printjobconfig) for which ones.

- <span id="printjobconfig-vibration-compensation"></span>`fn vibration_compensation(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](commands/print_job/index.md#calibrationmode)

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

- <span id="printjobconfig-with-nozzle-rack"></span>`fn with_nozzle_rack(self, slot_extruders: Vec<i32>, rack_nozzle_id: i32, model: PrinterModel) -> Result<Self, Error>` — [`PrinterModel`](../models/index.md#printermodel), [`Error`](../error/index.md#error)

  Supplies the tool-changer rack routing for this job (H2C only).

  `slot_extruders` is one extruder index per filament slot (negative = slot not printed);
  `rack_nozzle_id` is the physical ID of the live rack position, checked against `model`'s
  [`rack_nozzle_ids`](../quirks/index.md#modelquirks). See
  [`resolve_rack_nozzle_mapping`](commands/print_job/index.md#resolve-rack-nozzle-mapping) for how they combine and when the resulting
  `nozzle_mapping` is deliberately omitted. Ignored entirely on non-rack models, where
  `rack_nozzle_id` is not checked.

  # Errors

  - [`Error::InvalidArgument`](../error/index.md#error) when `model` has a rack and `rack_nozzle_id` is outside its
    dock ids, rather than silently sending no mapping.
  - [`Error::InvalidArgument`](../error/index.md#error) on a rack with no fixed hotend (H3C, P3C), where each hotend
    feeds its own slots and one rack nozzle can't route the job: see
    [`resolve_rack_nozzle_mapping`](commands/print_job/index.md#resolve-rack-nozzle-mapping). Ask the printer instead with
    [`PrinterClient::get_auto_nozzle_mapping`](../client/index.md#printerclient)
    and pass the reply to [`with_nozzle_mapping`](commands/print_job/index.md#printjobconfig).

  Replaces any mapping set by [`with_nozzle_mapping`](commands/print_job/index.md#printjobconfig).

- <span id="printjobconfig-with-nozzle-mapping"></span>`fn with_nozzle_mapping(self, mapping: Vec<i32>) -> Self`

  Supplies the `nozzle_mapping` the printer's firmware chose, from [`PrinterClient::get_auto_nozzle_mapping`](../client/index.md#printerclient).

  `mapping` is the reply's `mapping`, one nozzle position per filament index, and is sent
  as it is. Only the first 32 entries are kept, BambuStudio's `MAX_PHYSICAL_FILAMENT_COUNT`
  cap in `SelectMachineDialog::on_send_print`. It is sent only to a model with a nozzle rack
  ([`has_nozzle_rack`](../quirks/index.md#modelquirks)), and an empty one sends
  none, which leaves the choice to the firmware.

  Single-source (BambuStudio) and unverified on hardware.

  Replaces any routing set by [`with_nozzle_rack`](commands/print_job/index.md#printjobconfig).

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

  [`PrinterClient::start_print`](../client/index.md#printerclient) refuses a job
  that sets this unless
  `pa_mode_support` allows it.

- <span id="printjobconfig-nozzle-offset-calibration"></span>`fn nozzle_offset_calibration(self, mode: impl Into<CalibrationMode>) -> Self` — [`CalibrationMode`](commands/print_job/index.md#calibrationmode)

  Overrides the model's default nozzle-offset-calibration behavior for this job.

  An H3C refuses a job that uses several hotends when this is `Off` (HMS `0502-4014`,
  `reference/03_mqtt_telemetry.md`, "Nozzle Offset Calibration Flag").

#### Trait Implementations

##### `impl Clone for PrintJobConfig`

- <span id="printjobconfig-clone"></span>`fn clone(&self) -> PrintJobConfig` — [`PrintJobConfig`](commands/print_job/index.md#printjobconfig)

##### `impl Debug for PrintJobConfig`

- <span id="printjobconfig-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `Liveness`

```rust
enum Liveness {
    WriteZombie,
    Stale,
}
```

Which liveness condition [`MqttClient::tick_zombie_check`](client/index.md#mqttclient) found violated.

#### Variants

- **`WriteZombie`**

  A published command has gone [`MQTT_ZOMBIE_TIMEOUT_SECS`](client/index.md#mqtt-zombie-timeout-secs) with no answer [REF-MQTT-ZOMBIE].
  
  The broker may be discarding writes. Telemetry may still be arriving, so the read side can
  look healthy; it is still the signal to reconnect.

- **`Stale`**

  Nothing at all has arrived for `MQTT_STALE_CONNECTION_SECS` (60s) [REF-MQTT-CONN]: the link
  is dead. Reconnect.

#### Trait Implementations

##### `impl Clone for Liveness`

- <span id="liveness-clone"></span>`fn clone(&self) -> Liveness` — [`Liveness`](client/index.md#liveness)

##### `impl Copy for Liveness`

##### `impl Debug for Liveness`

- <span id="liveness-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for Liveness`

- <span id="liveness-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for Liveness`

##### `impl Hash for Liveness`

- <span id="liveness-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for Liveness`

- <span id="liveness-partialeq-eq"></span>`fn eq(&self, other: &Liveness) -> bool` — [`Liveness`](client/index.md#liveness)

##### `impl ToString for Liveness`

- <span id="liveness-tostring-to-string"></span>`fn to_string(&self) -> String`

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

- <span id="airductmode-clone"></span>`fn clone(&self) -> AirductMode` — [`AirductMode`](commands/hardware/index.md#airductmode)

##### `impl Copy for AirductMode`

##### `impl Debug for AirductMode`

- <span id="airductmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AirductMode`

##### `impl PartialEq for AirductMode`

- <span id="airductmode-partialeq-eq"></span>`fn eq(&self, other: &AirductMode) -> bool` — [`AirductMode`](commands/hardware/index.md#airductmode)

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

- <span id="amsmappingtable-clone"></span>`fn clone(&self) -> AmsMappingTable` — [`AmsMappingTable`](commands/print_job/index.md#amsmappingtable)

##### `impl Debug for AmsMappingTable`

- <span id="amsmappingtable-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsMappingTable`

##### `impl PartialEq for AmsMappingTable`

- <span id="amsmappingtable-partialeq-eq"></span>`fn eq(&self, other: &AmsMappingTable) -> bool` — [`AmsMappingTable`](commands/print_job/index.md#amsmappingtable)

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

- <span id="amssource-clone"></span>`fn clone(&self) -> AmsSource` — [`AmsSource`](commands/print_job/index.md#amssource)

##### `impl Debug for AmsSource`

- <span id="amssource-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsSource`

##### `impl PartialEq for AmsSource`

- <span id="amssource-partialeq-eq"></span>`fn eq(&self, other: &AmsSource) -> bool` — [`AmsSource`](commands/print_job/index.md#amssource)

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
[`Auto`](commands/print_job/index.md#bedtype) is what bambuddy's `start_print` and ha-bambulab's `PRINT_PROJECT_FILE`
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

- <span id="bedtype-clone"></span>`fn clone(&self) -> BedType` — [`BedType`](commands/print_job/index.md#bedtype)

##### `impl Copy for BedType`

##### `impl Debug for BedType`

- <span id="bedtype-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for BedType`

- <span id="bedtype-default"></span>`fn default() -> BedType` — [`BedType`](commands/print_job/index.md#bedtype)

##### `impl Eq for BedType`

##### `impl Hash for BedType`

- <span id="bedtype-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for BedType`

- <span id="bedtype-partialeq-eq"></span>`fn eq(&self, other: &BedType) -> bool` — [`BedType`](commands/print_job/index.md#bedtype)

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

- <span id="calibrationmode-clone"></span>`fn clone(&self) -> CalibrationMode` — [`CalibrationMode`](commands/print_job/index.md#calibrationmode)

##### `impl Copy for CalibrationMode`

##### `impl Debug for CalibrationMode`

- <span id="calibrationmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for CalibrationMode`

- <span id="calibrationmode-default"></span>`fn default() -> CalibrationMode` — [`CalibrationMode`](commands/print_job/index.md#calibrationmode)

##### `impl Eq for CalibrationMode`

##### `impl PartialEq for CalibrationMode`

- <span id="calibrationmode-partialeq-eq"></span>`fn eq(&self, other: &CalibrationMode) -> bool` — [`CalibrationMode`](commands/print_job/index.md#calibrationmode)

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
  
  `start_print` refuses a name in a folder. [`PrintJobConfig::for_file`](commands/print_job/index.md#printjobconfig) starts a folder
  file listed through the file tunnel, or over FTPS on a model whose card mount is known.

- **`InternalStorage`**

  On internal storage, uploaded through the port-6000 file tunnel to `emmc`: `brtc://emmc/<name>`.
  
  The URL Bambu's own plugin sends after a tunnel upload to internal storage
  (open-bamboo-networking capture on a P2S), and the dispatch URL bambuddy records for H2,
  P2S and X2D jobs sent there (`print_storage.py`). Not yet sent by bambino to a printer.

- **`DevicePath`**

  A file the printer's file system listed through the file tunnel, on the given storage: `file://<absolute path>`.
  
  [`PrintJobConfig::for_file`](commands/print_job/index.md#printjobconfig) sets it, and `job_filename` then holds the listed absolute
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
  
  [`PrintJobConfig::for_file`](commands/print_job/index.md#printjobconfig) sets it for a file listed over FTPS, with `job_filename` the
  listed path. The card's mount point is the model's
  [`card_mount_path`](../quirks/index.md#modelquirks), so on a P1S the url is
  `file:///sdcard/cache/x.3mf`. Measured on a P1S (`01.10.00.00`, #765): that form starts
  a file in `/cache` and one at the root, while `ftp://cache/x.3mf` and `ftp:///cache/x.3mf`
  raise `0500_4003` or `0500_C010` seconds after a `success` ack, because `ftp://` reaches
  only the card root. On a model without a known mount the url falls back to
  `ftp://<path>`, which is right only for a root file, so
  [`start_print`](../client/index.md#printerclient) refuses a file in a folder there.

#### Trait Implementations

##### `impl Clone for JobFileLocation`

- <span id="jobfilelocation-clone"></span>`fn clone(&self) -> JobFileLocation` — [`JobFileLocation`](commands/print_job/index.md#jobfilelocation)

##### `impl Copy for JobFileLocation`

##### `impl Debug for JobFileLocation`

- <span id="jobfilelocation-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for JobFileLocation`

- <span id="jobfilelocation-default"></span>`fn default() -> JobFileLocation` — [`JobFileLocation`](commands/print_job/index.md#jobfilelocation)

##### `impl Eq for JobFileLocation`

##### `impl PartialEq for JobFileLocation`

- <span id="jobfilelocation-partialeq-eq"></span>`fn eq(&self, other: &JobFileLocation) -> bool` — [`JobFileLocation`](commands/print_job/index.md#jobfilelocation)

### `SlicedFor`

```rust
enum SlicedFor {
    NotSupplied,
    Model(Option<String>),
    Unchecked,
}
```

Which printer model a job's `.3mf` was sliced for, as [`PrinterClient::start_print`](../client/index.md#printerclient) checks it.

A slicer writes the printer type id into the file (`printer_model_id` in
`Metadata/slice_info.config`), and a file sliced for another model carries that model's start
G-code. An A1 file started on a P1S commanded X -48.2 with the soft endstops off, where the
P1S's own start G-code never goes below X 18, and the printer made loud grinding noises
(#657; the carriage hitting the frame is inferred, not observed). BambuStudio blocks that
send (`SelectMachineDialog::is_blocking_printing`,
`SelectMachine.cpp`), for a fresh slice and for a file already on the printer, whose plate
`printer_model_id` it fetches through the file tunnel; bambino refuses where Studio blocks.

Read the id with [`ProjectRead::sliced_for`](../ftps/project/index.md)
from [`read_project`](../ftps/project/index.md), or take
`PrinterFile::sliced_for` from
[`PrinterClient::upload_file`](../client/index.md#printerclient), and pass it to
[`PrintJobConfig::sliced_for`](commands/print_job/index.md#printjobconfig).

#### Variants

- **`NotSupplied`**

  The caller gave no model for the file, so [`start_print`](../client/index.md#printerclient)
  looks it up on the printer. The default.
  
  BambuStudio checks a file already on the printer by fetching its `slice_info.config`
  through the file tunnel, and `start_print` does the same on a printer that serves the
  tunnel (needs `.with_file_tunnel()`): it lists the models on the file's storage, finds
  `job_filename`, and reads that member. A printer without the tunnel (P1 and A1 series)
  streams the card file over FTPS instead: the model named at the front of the file
  answers when a supported model carries that name, and otherwise, since FTPS has no
  `REST`, the file is read until `slice_info.config` has passed, about a full download. Any failure of either read is refused with [`Error::ModelMismatch`](../error/index.md#error), and
  the caller then supplies the id or overrides with [`PrintJobConfig::model_unchecked`](commands/print_job/index.md#printjobconfig).
  Supplying the id skips the read. **The tunnel lookup is not verified on hardware
  (#637), nor is the FTPS read's timing (#717).**

- **`Model`**

  The file's own `printer_model_id`, or `None` for a sliced file that records none.
  
  `Some(id)` is refused unless the printer's model accepts it
  ([`ModelQuirks::accepts_sliced_for`](../quirks/index.md#modelquirks)),
  and `None` is refused outright: a file that doesn't say what it was sliced for can't be
  told from a mismatched one.

- **`Unchecked`**

  The caller overrode the check, so the job is sent with a `log::warn!`.
  
  See [`PrintJobConfig::model_unchecked`](commands/print_job/index.md#printjobconfig) before using it.

#### Trait Implementations

##### `impl Clone for SlicedFor`

- <span id="slicedfor-clone"></span>`fn clone(&self) -> SlicedFor` — [`SlicedFor`](commands/print_job/index.md#slicedfor)

##### `impl Debug for SlicedFor`

- <span id="slicedfor-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for SlicedFor`

- <span id="slicedfor-default"></span>`fn default() -> SlicedFor` — [`SlicedFor`](commands/print_job/index.md#slicedfor)

##### `impl Eq for SlicedFor`

##### `impl PartialEq for SlicedFor`

- <span id="slicedfor-partialeq-eq"></span>`fn eq(&self, other: &SlicedFor) -> bool` — [`SlicedFor`](commands/print_job/index.md#slicedfor)

### `AirductRequest`

```rust
type AirductRequest = super::Print<AirductPayload>;
```

Switches the airduct between its modes ([`AirductMode`](commands/hardware/index.md#airductmode)).

### `AmsChangeFilamentRequest`

```rust
type AmsChangeFilamentRequest = super::Print<AmsChangeFilamentPayload>;
```

Loads or unloads filament from an AMS slot or external spool to the toolhead.

### `AmsControlRequest`

```rust
type AmsControlRequest = super::Print<AmsControlPayload>;
```

Sends an [`AmsControlOp`](commands/ams/index.md#amscontrolop) to the AMS feed mechanism.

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

### `BuzzerRequest`

```rust
type BuzzerRequest = super::Print<BuzzerPayload>;
```

Controls the printer's buzzer alarm mode (silent, alarm, or chirp).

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

### `GCodeRequest`

```rust
type GCodeRequest = super::Print<GCodePayload>;
```

Sends a raw G-code line to the printer for immediate execution.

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

### `LedCtrlRequest`

```rust
type LedCtrlRequest = super::System<LedCtrlPayload>;
```

Turns chamber or toolhead LEDs on or off.

### `MultiSlotAmsChangeFilamentRequest`

```rust
type MultiSlotAmsChangeFilamentRequest = super::Print<MultiSlotAmsChangeFilamentPayload>;
```

Loads or unloads several AMS slots at once, as BambuStudio's rack "Unload All" does.

### `PrintSpeedRequest`

```rust
type PrintSpeedRequest = super::Print<PrintSpeedPayload>;
```

Changes the active print speed profile (silent, standard, sport, ludicrous).

### `ProjectFileRequest`

```rust
type ProjectFileRequest = super::Print<ProjectFilePayload>;
```

Submits a `.3mf` print job from the SD card for execution.

### `PromptSoundRequest`

```rust
type PromptSoundRequest = super::Print<PromptSoundPayload>;
```

Enables or disables the printer's notification sounds.

### `PushAllRequest`

```rust
type PushAllRequest = super::Pushing<PushAllPayload>;
```

Requests a full state dump from the printer (all telemetry fields at once).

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

Separate from [`CleanPrintErrorRequest`](commands/control/index.md#cleanprinterrorrequest), which clears the error latch: BambuStudio sends
this once whenever its own copy of the dialog closes.


---

## Functions

### `echo_key`

```rust
fn echo_key(payload: &[u8]) -> Option<EchoKey>
```

**Types:** [`EchoKey`](client/index.md#echokey)

Reads the [`EchoKey`](client/index.md#echokey) from the first top-level wrapper (`print`/`system`/`pushing`/`info`) that carries one.

The one reader for both directions: an outgoing payload when a command is published, and an
incoming echo when deciding whether it answers the command that armed the write-zombie
timer. Accepting both `sequence_id` forms on both sides keeps a numerically-echoed id from
resolving a command handle while leaving its write-zombie armed.

### `report_topic`

```rust
fn report_topic(serial: &str) -> String
```

The topic the printer publishes its reports and command echoes on.

### `request_topic`

```rust
fn request_topic(serial: &str) -> String
```

The topic commands are published to.

### `resolve_rack_nozzle_mapping`

```rust
fn resolve_rack_nozzle_mapping(slot_extruders: &[i32], rack_nozzle_id: i32, layout: crate::quirks::NozzleLayout) -> Option<Vec<i32>>
```

**Types:** [`NozzleLayout`](../quirks/index.md#nozzlelayout)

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
- `layout` is not a [`NozzleLayout::Rack`](../quirks/index.md#nozzlelayout) with a fixed hotend (the H2C), or `rack_nozzle_id`
  is outside its dock ids. A rack with no fixed hotend (H3C, P3C) binds each hotend to its own
  slots, so one caller-given rack nozzle can't route its filaments. BambuStudio sends those
  printers only the mapping their firmware returns for `get_auto_nozzle_mapping`
  (`DevNozzleMappingCtrl`, `DeviceCore/DevMappingNozzle.cpp`), and no mapping when it has none
  (`SelectMachineDialog::on_send_print`). bambino's equivalent is
  [`PrinterClient::get_auto_nozzle_mapping`](../client/index.md#printerclient)
  with [`PrintJobConfig::with_nozzle_mapping`](commands/print_job/index.md#printjobconfig);
- no slot actually needs the rack — BambuStudio omits `nozzle_mapping` for a fixed-hotend-only
  plate, so this matches rather than naming a nozzle it need not name;
- a slot names a carriage an H2C does not have, meaning the file was mapped for another
  machine and forwarding the value raw would name a physical nozzle by a foreign index.

# The two namespaces

Extruder indices and physical nozzle IDs overlap numerically and mean different things. On an
H2C the *fixed* hotend is extruder index `1` and physical ID `1`; the *rack* is extruder index
`0` and physical IDs `16..=21`. Passing an index where an ID belongs is the entire bug class
this function exists to prevent.

`layout` is the model's [`NozzleLayout`](../quirks/index.md#nozzlelayout), which sets the dock range
([`NozzleLayout::rack_nozzle_ids`]: `16..=21` on an H2C).

**Unverified on hardware here** — no H2C is available. Every value above is taken from
bambuddy's hardware-measured constants; see `reference/03_mqtt_telemetry.md` for the
measurements and the two corrections upstream made to them.


---

## Constants

### `MQTT_ZOMBIE_TIMEOUT_SECS`
```rust
const MQTT_ZOMBIE_TIMEOUT_SECS: u32 = 10u32;
```

Seconds a published command may go unanswered before [`MqttClient::tick_zombie_check`](client/index.md#mqttclient) reports [`Liveness::WriteZombie`](client/index.md#liveness).

### `MQTTS_PORT`
```rust
const MQTTS_PORT: u16 = 8_883u16;
```

MQTT-over-TLS port every Bambu printer's local broker listens on.

