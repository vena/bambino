*[bambino](../index.md) / [quirks](index.md)*

---

# Module `quirks`

# Model-Specific Quirks

Bambu Lab printers vary in hardware capabilities — door sensors, chamber heaters,
fan step resolution, FTPS TLS requirements, camera protocols, and more. Rather than
scattering `match model { ... }` blocks everywhere, [`ModelQuirks`](#modelquirks) captures all
model-specific behavior in one place. Call [`PrinterModel::quirks()`](../models/index.md#printermodel) to get any model's row.

The per-model rows live in the [`models`](../models/index.md) submodule, as data: one `const` per model. This
module also provides shared helpers like [`fan_step_to_percentage()`](#fan-step-to-percentage) and
[`FanSpeedDebouncer`](#fanspeeddebouncer) for dealing with the low-resolution PWM fan telemetry common across most
models.

## Contents

- [Modules](#modules)
  - [`context`](context/index.md)
  - [`models`](models/index.md)
- [Types](#types)
  - [`BuildVolume`](#buildvolume)
  - [`FanSpeedDebouncer`](#fanspeeddebouncer)
  - [`ModelQuirks`](#modelquirks)
  - [`Axis`](#axis)
  - [`DoorSensor`](#doorsensor)
  - [`NozzleLayout`](#nozzlelayout)
  - [`Support`](#support)
- [Functions](#functions)
  - [`decode_fan_percentage`](#decode-fan-percentage)
  - [`fan_step_to_percentage`](#fan-step-to-percentage)
- [Constants](#constants)
  - [`RACK_NOZZLE_ID_BASE`](#rack-nozzle-id-base)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`context`](context/index.md) | mod | # Quirk Context |
| [`models`](models/index.md) | mod | # Model-Specific Kinematic and Operational Configuration Submodules |
| [`BuildVolume`](#buildvolume) | struct | A model's maximum safe travel per axis, in millimeters. |
| [`FanSpeedDebouncer`](#fanspeeddebouncer) | struct | Filters out transient quantization oscillation artifacts emitted by physical fan controllers. |
| [`ModelQuirks`](#modelquirks) | struct | One printer model's hardware variations and transport exceptions, as data. |
| [`Axis`](#axis) | enum | A motion axis. |
| [`DoorSensor`](#doorsensor) | enum | Where a model reports its front door state, if it has a door sensor at all [REF-NET-DOOR]. |
| [`NozzleLayout`](#nozzlelayout) | enum | How a model's hotends are arranged. |
| [`Support`](#support) | enum | How a capability answer was reached — the printer's own report, an inference, or a default. |
| [`decode_fan_percentage`](#decode-fan-percentage) | fn | Decodes a raw fan-speed telemetry string (`cooling_fan_speed`/`big_fan1_speed`/ `big_fan2_speed`/`heatbreak_fan_speed`) into a 0-100 percentage via [`fan_step_to_percentage()`](#fan-step-to-percentage). |
| [`fan_step_to_percentage`](#fan-step-to-percentage) | fn | Converts a discrete fan speed step (0 to 15) to an integer percentage (0 to 100) [REF-CLIM-FANS]. |
| [`RACK_NOZZLE_ID_BASE`](#rack-nozzle-id-base) | const | Physical nozzle id of a tool changer's first rack dock; dock `n` (from 0) is `RACK_NOZZLE_ID_BASE + n` [REF-THER-DECODE]. |

## Modules

- [`context`](context/index.md) — # Quirk Context
- [`models`](models/index.md) — # Model-Specific Kinematic and Operational Configuration Submodules


---

## Types

### `QuirkContext<'a>`

```rust
struct QuirkContext<'a> {
    pub fun2: Option<&'a str>,
    pub firmware: Option<&'a str>,
    pub fun: Option<&'a str>,
    pub flag3: Option<u32>,
    pub home_flag: Option<u32>,
    pub xcam_cfg: Option<u32>,
    pub support_flow_calibration: Option<bool>,
    pub cali_version: Option<i32>,
    pub reported_lights: u8,
    pub lights_list_complete: bool,
}
```

Wire-derived inputs a quirk may consult, all optional.

See the [module docs](self) for why these are passed in rather than composed at the call
site.

#### Fields

- **`fun2`**: `Option<&'a str>`

  The `fun2` capability bitfield, if the printer reported one.
  
  Absent on the P1 and A1 families entirely, so a quirk that prefers a `fun2` bit is inert
  on those models and must still carry a sound model default. Single-source: only
  BambuStudio reads this field.

- **`firmware`**: `Option<&'a str>`

  The printer's OTA firmware version (`module[name="ota"].sw_ver`, see [`OTA_MODULE_NAME`](../types/version/index.md#ota-module-name), e.g. `"01.09.00.00"`),
  if a `get_version` response has been seen.
  
  Several capabilities ship in a specific firmware release rather than being inherent to
  the model — remote AMS drying is version-gated on H2D, H2D Pro, H2S, H2C, P2S and X2D for
  exactly this reason.

- **`fun`**: `Option<&'a str>`

  The `fun` capability bitfield, if the printer reported one.
  
  Absent on the P1 and A1 families, like `fun2`. Where present it carries per-setting
  support bits for several `print_option` settings, and BambuStudio lets it override the
  matching `home_flag` bit.

- **`flag3`**: `Option<u32>`

  The `flag3` capability bitfield, if the printer reported one.
  
  Sent by the P1 and A1 families, which send no `fun2`, and by the A2L.

- **`home_flag`**: `Option<u32>`

  The `home_flag` bitfield, if one trusted for capability bits was observed on the current connection.
  
  The capability field every family sends, so it is the only reported support signal on P1
  and A1. On a printer that sends `cfg` it comes from a full status report only, since
  those families' heartbeat frames carry a partial `home_flag`; on P1 and A1, from any
  status frame. From the current connection only, since what the printer supports can
  change across a reboot.

- **`xcam_cfg`**: `Option<u32>`

  The `print.xcam.cfg` detector bitmask, if one has been seen.
  
  Its presence is BambuStudio's AI-monitoring support signal (`ParseDetectionV1_0`). Absence
  means "not seen yet" as often as "unsupported", since `xcam` arrives only in full reports.

- **`support_flow_calibration`**: `Option<bool>`

  `print.support_flow_calibration`, if the printer reported it.
  
  A plain boolean for the same flow-dynamics-calibration capability as `fun` bit 7 and
  `home_flag` bit 16. BambuStudio's value comes from its printer profile; no capture shows a
  printer sending the key.

- **`cali_version`**: `Option<i32>`

  `print.cali_version`, if the printer reported it.
  
  `-1` (or below) means the printer's stored PA profiles aren't initialized; BambuStudio
  reads any version above it as "profiles available" (`DevCalib::IsVersionInited`).

- **`reported_lights`**: `u8`

  The `lights_report` nodes the printer has reported, one bit per [`LedNode`](../types/control/index.md#lednode): `Chamber` 0, `Chamber2` 1, `Work` 2.
  
  A union over every frame seen. Set it with [`with_lights`](context/index.md#quirkcontext).

- **`lights_list_complete`**: `bool`

  Whether a full status report has carried `lights_report`, so `reported_lights` is the
  printer's whole list rather than whichever nodes an incremental frame happened to name.

#### Implementations

- <span id="quirkcontext-empty"></span>`fn empty() -> Self`

  An empty context — every input absent, so every quirk falls back to its model default.

  Use when no telemetry has been seen, or to ask what a model claims about itself before
  any report has arrived.

- <span id="quirkcontext-with-fun2"></span>`fn with_fun2(self, fun2: Option<&'a str>) -> Self`

  Sets the `fun2` capability bitfield.

- <span id="quirkcontext-with-firmware"></span>`fn with_firmware(self, firmware: Option<&'a str>) -> Self`

  Sets the OTA firmware version.

- <span id="quirkcontext-with-fun"></span>`fn with_fun(self, fun: Option<&'a str>) -> Self`

  Sets the `fun` capability bitfield.

- <span id="quirkcontext-with-flag3"></span>`fn with_flag3(self, flag3: Option<u32>) -> Self`

  Sets the `flag3` capability bitfield.

- <span id="quirkcontext-with-home-flag"></span>`fn with_home_flag(self, home_flag: Option<u32>) -> Self`

  Sets the `home_flag` bitfield.

- <span id="quirkcontext-with-xcam-cfg"></span>`fn with_xcam_cfg(self, xcam_cfg: Option<u32>) -> Self`

  Sets the `print.xcam.cfg` bitmask.

- <span id="quirkcontext-with-support-flow-calibration"></span>`fn with_support_flow_calibration(self, supported: Option<bool>) -> Self`

  Sets `print.support_flow_calibration`.

- <span id="quirkcontext-with-lights"></span>`fn with_lights(self, nodes: &[LedNode], complete: bool) -> Self` — [`LedNode`](../types/control/index.md#lednode)

  Sets the reported `lights_report` nodes, and whether they came from a complete list.

  Pass `complete` only for a full status report; see
  [`ModelQuirks::light_support`](#modelquirks).

- <span id="quirkcontext-with-cali-version"></span>`fn with_cali_version(self, cali_version: Option<i32>) -> Self`

  Sets `print.cali_version`.

#### Trait Implementations

##### `impl Clone for QuirkContext<'a>`

- <span id="quirkcontext-clone"></span>`fn clone(&self) -> QuirkContext<'a>` — [`QuirkContext`](context/index.md#quirkcontext)

##### `impl Copy for QuirkContext<'a>`

##### `impl Debug for QuirkContext<'a>`

- <span id="quirkcontext-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for QuirkContext<'a>`

- <span id="quirkcontext-default"></span>`fn default() -> QuirkContext<'a>` — [`QuirkContext`](context/index.md#quirkcontext)

### `BuildVolume`

```rust
struct BuildVolume {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}
```

A model's maximum safe travel per axis, in millimeters.

#### Fields

- **`x`**: `f32`

  X-axis travel ceiling.

- **`y`**: `f32`

  Y-axis travel ceiling.

- **`z`**: `f32`

  Z-axis travel ceiling.

#### Trait Implementations

##### `impl Clone for BuildVolume`

- <span id="buildvolume-clone"></span>`fn clone(&self) -> BuildVolume` — [`BuildVolume`](#buildvolume)

##### `impl Copy for BuildVolume`

##### `impl Debug for BuildVolume`

- <span id="buildvolume-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for BuildVolume`

- <span id="buildvolume-partialeq-eq"></span>`fn eq(&self, other: &BuildVolume) -> bool` — [`BuildVolume`](#buildvolume)

### `FanSpeedDebouncer`

```rust
struct FanSpeedDebouncer {
    // [REDACTED: Private Fields]
}
```

Filters out transient quantization oscillation artifacts emitted by physical fan controllers.

**Why this is required [REF-CLIM-FANS]:**
Due to the low-resolution 0–15 PWM mapping on physical boards, minor fan throttle drift
can cause telemetry reports to bounce rapidly between adjacent steps (e.g. step 7 and step 8),
triggering interface flickering. This state tracker dampens steps by requiring persistent,
consecutive readings before committing a one-step change.

#### Implementations

- <span id="fanspeeddebouncer-new"></span>`fn new() -> Self`

  Instantiates a new debouncer initialized to 0% speed.

- <span id="fanspeeddebouncer-debounce"></span>`fn debounce(&mut self, incoming_percentage: u8) -> u8`

  Processes an raw incoming fan speed percentage, filtering minor step oscillations.

  Allows large transitions (greater than 1 step or ~7% diff) to commit immediately
  to maintain user responsiveness, while locking single-step toggles until they persist
  for at least 3 consecutive frames.

#### Trait Implementations

##### `impl Clone for FanSpeedDebouncer`

- <span id="fanspeeddebouncer-clone"></span>`fn clone(&self) -> FanSpeedDebouncer` — [`FanSpeedDebouncer`](#fanspeeddebouncer)

##### `impl Debug for FanSpeedDebouncer`

- <span id="fanspeeddebouncer-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for FanSpeedDebouncer`

- <span id="fanspeeddebouncer-default"></span>`fn default() -> Self`

### `ModelQuirks`

```rust
struct ModelQuirks {
    // [REDACTED: Private Fields]
}
```

One printer model's hardware variations and transport exceptions, as data.

Get one from [`PrinterModel::quirks()`](../models/index.md#printermodel). Every model is one `const` row in
[`models`](../models/index.md), built from `ModelQuirks::new` (which demands the safety limits,
camera protocol, AMS layout and drying rule) plus overrides of the defaulted fields. Fields
are private: a row is a claim about real hardware, so only this crate writes one.

Method names follow one convention: `has_*` for physical hardware present on the machine,
`supports_*` for a firmware feature, and `uses_*`/`requires_*` for protocol behavior the client
must adapt to.

#### Implementations

- <span id="modelquirks-accepts-sliced-for"></span>`fn accepts_sliced_for(&self, printer_model_id: &str) -> bool`

  Whether a sliced file whose `printer_model_id` is `printer_model_id` may be printed on this model.

  `printer_model_id` is the printer type id a slicer writes into a `.gcode.3mf`'s
  `Metadata/slice_info.config` (BambuStudio's `PRINTER_MODEL_ID_ATTR`, `bbs_3mf.cpp`), such as
  `"C12"` for a P1S or `"N2S"` for an A1. A model accepts its own ids plus its
  `compatible_machine` list from BambuStudio's `resources/printers/<type>.json`, read at
  `00.00.00.00`: X1 Carbon `BL-P001`, X1 `BL-P002`, P1P `C11`, P1S `C12` and X1E `C13` accept
  each other; H2C `O1C` and `O1C2` accept each other; H2D `O1D` and H2D Pro `O1E` accept each
  other. Every other model's list is empty, so it accepts only its own id. The fallback row
  for an unrecognized model accepts nothing.

  Compared ignoring ASCII case, as [`resolve_model`](../models/index.md#resolve-model) compares a
  `dev_model`. This is BambuStudio's blocking rule: `SelectMachineDialog::is_blocking_printing`
  (`SelectMachine.cpp`) refuses to send (`PrintStatusUnsupportedPrinter`) when the file's
  model differs from the printer's and is not in the printer's compatible list
  (`MachineObject::get_compatible_machine`, `DevPrinterConfigUtil::get_compatible_machine`).
  An empty id fails that comparison too. An A1 file's start G-code commands X -48.2 with the
  soft endstops off, past a P1S's travel (#657).

- <span id="modelquirks-uses-plaintext-ftps-data-channel"></span>`fn uses_plaintext_ftps_data_channel(&self) -> bool`

  Returns true if this model requires a plaintext FTPS passive data channel (PROT C) due to board limitations [REF-FTPS-CONN].

- <span id="modelquirks-requires-ftps-tls-1-2"></span>`fn requires_ftps_tls_1_2(&self) -> bool`

  Returns true if this model's FTPS server must be reached over TLS 1.2 or lower [REF-FTPS-CONN].

  This is a firmware bug workaround, not a real protocol ceiling. Both caps (P2S and X2D) are
  **confirmed by symptom with no confirmed mechanism** — each reporter saw the failure
  clear when the cap was applied, but neither root cause has been traced, and the X2D's
  original explanation has since been measured wrong. A cap costs nothing on a printer that
  never offers TLS 1.3, so both are kept. See the `P2S` and `X2D` rows in
  `src/quirks/models/` for per-model evidence.

- <span id="modelquirks-ftps-tls-versions"></span>`fn ftps_tls_versions(&self) -> crate::io::TlsVersions` — [`TlsVersions`](../io/index.md#tlsversions)

  Returns the TLS versions an FTPS connector for this model may offer — see [`Self::requires_ftps_tls_1_2`](#modelquirks).

- <span id="modelquirks-door-sensor"></span>`fn door_sensor(&self) -> DoorSensor` — [`DoorSensor`](#doorsensor)

  Returns where this model reports its door state, or [`DoorSensor::None`](#doorsensor) without a door sensor.

  Read the state itself with
  `PrinterTelemetry::door_state`.

- <span id="modelquirks-jog-feedrate"></span>`fn jog_feedrate(&self, axis: Axis) -> u32` — [`Axis`](#axis)

  Returns BambuStudio's device-panel jog speed for `axis`, in mm/min [REF-MOTO-GCODE].

  X and Y are 3000, Z is 900, on every model. Source: BambuStudio `StatusPanel.cpp`, the
  `Ctrl_Axis` calls, which `DevAxis::Ctrl_Axis` (`DeviceCore/DevAxisCtrl.cpp`) sends as
  `G1 <axis><v> F<speed>`. On a printer that supports the `xyz_ctrl` command BambuStudio
  sends that instead, with no speed, so these are its speeds for the G-code path only
  ([REF-MOTO-MQTTCTRL]); bambino always jogs with G-code.

- <span id="modelquirks-max-feedrate"></span>`fn max_feedrate(&self, axis: Axis) -> u32` — [`Axis`](#axis)

  Returns the fastest move on `axis` this model accepts, in mm/min [REF-MOTO-GCODE].

  The first element (normal mode; the second is silent mode) of `machine_max_speed_x`, `_y`
  or `_z` in BambuStudio's `resources/profiles/BBL/machine/*.json`, in mm/s, times 60. The
  H3C and P3C are the exception: both are capped below their profiles (1400 mm/s X/Y,
  35 mm/s Z), at 1000 and 30. `PrinterClient::move_relative` refuses a faster explicit
  feedrate. The fallback row for an unrecognized model uses the lowest value of every listed
  model.

- <span id="modelquirks-max-extrude-feedrate"></span>`fn max_extrude_feedrate(&self) -> u32`

  Returns the fastest extruder move this model accepts, in mm/min [REF-GCODE-EXTRUDE].

  The first element (normal mode; the second is silent mode) of `machine_max_speed_e` in
  BambuStudio's `resources/profiles/BBL/machine/*.json`, in mm/s, times 60: 30 mm/s on every
  model but H2D, H2D Pro and H2C, which allow 50. `PrinterClient::extrude` refuses a faster
  explicit feedrate. The fallback row for an unrecognized model uses the lowest value.

- <span id="modelquirks-camera-protocol"></span>`fn camera_protocol(&self) -> CameraProtocol` — [`CameraProtocol`](../camera/index.md#cameraprotocol)

  Returns the camera streaming protocol used by this model's hardware [REF-NET-PORTS].

- <span id="modelquirks-has-chamber-temperature-sensor"></span>`fn has_chamber_temperature_sensor(&self) -> bool`

  Returns true if the model has a physical chamber temperature sensor [REF-THER-DECODE].

  False on open-frame and entry-level machines (A1, A1 Mini, A2L, P1P, P1S), whose reported
  chamber value is not a measurement.

- <span id="modelquirks-nozzle-layout"></span>`fn nozzle_layout(&self) -> NozzleLayout` — [`NozzleLayout`](#nozzlelayout)

  Returns how this model's hotends are arranged.

- <span id="modelquirks-physical-nozzle-count"></span>`fn physical_nozzle_count(&self) -> u8`

  Returns the number of physical hotends: `1` single, `2` IDEX, `7` on the H2C's rack (1 fixed + 6 interchangeable), `9` on the H3C's, `7` on the P3C's.

- <span id="modelquirks-extruder-count"></span>`fn extruder_count(&self) -> u8`

  Returns the number of extruders: `2` on the H2D, H2D Pro, X2D and H2C, `1` elsewhere, the H3C and P3C included.

- <span id="modelquirks-has-nozzle-rack"></span>`fn has_nozzle_rack(&self) -> bool`

  Returns true if the model mounts its hotends from a swappable tool-changer rack (H2C, H3C, P3C) — see [`NozzleLayout::Rack`](#nozzlelayout).

- <span id="modelquirks-rack-nozzle-ids"></span>`fn rack_nozzle_ids(&self) -> Option<core::ops::RangeInclusive<u8>>`

  Returns the physical nozzle ids of this model's rack docks, or `None` without a rack.

  `RACK_NOZZLE_ID_BASE ..= RACK_NOZZLE_ID_BASE + docks - 1`: `16..=21` on the H2C, `16..=24` on the H3C, `16..=22` on the P3C.

- <span id="modelquirks-external-spool-ids"></span>`fn external_spool_ids(&self) -> core::ops::RangeInclusive<u8>`

  Returns the ids this model's external spool inputs report: `247..=255` on the H3C and `249..=255` on the P3C (one per rack dock), `254..=255` elsewhere.

  The model-free `ams::ids::is_external_spool_id` predicate answers only `254`/`255`; use this
  wherever the model is known.

- <span id="modelquirks-is-external-spool-id"></span>`fn is_external_spool_id(&self, id: u8) -> bool`

  Returns true if `id` names one of this model's external spool inputs, per [`external_spool_ids`](#modelquirks).

- <span id="modelquirks-external-spool-rack-address"></span>`fn external_spool_rack_address(&self, id: u8) -> Option<u8>`

  Returns the rack address the external input `id` feeds, `255 - id`, or `None` unless this model has a per-dock input there.

  Only a rack with no fixed hotend (H3C, P3C) has per-hotend inputs. BambuStudio's
  `DevAmsTray::get_nozzle_addr_id` (`DevFilaSystem.cpp`), `EXT_SPOOL` branch.

- <span id="modelquirks-external-spool-nozzle-id"></span>`fn external_spool_nozzle_id(&self, id: u8) -> Option<u8>`

  Returns the physical nozzle id of the hotend the external input `id` feeds, `RACK_NOZZLE_ID_BASE + (255 - id)`, or `None` as for [`external_spool_rack_address`](#modelquirks).

  `247` feeds nozzle `24` and `255` feeds nozzle `16` on the H3C. BambuStudio's
  `DevAmsTray::get_nozzle_pos_id` (`DevFilaSystem.cpp`), `EXT_SPOOL` branch.

- <span id="modelquirks-external-input-source"></span>`fn external_input_source(&self, id: u8) -> Option<crate::ams::MaterialSource>` — [`MaterialSource`](../ams/mapping/index.md#materialsource)

  Returns the `ams_mapping2` feed source for the external input `id`, or `None` if this model has no such input.

  `Some` for `254..=255` on any model, plus `247..=253` on the H3C and `249..=253` on the P3C.
  The source's entry is `{ams_id: id, slot_id: 0}`, as BambuStudio builds it for an external
  tray.

- <span id="modelquirks-ams-pool-composition"></span>`fn ams_pool_composition(&self) -> crate::ams::AmsPoolComposition` — [`AmsPoolComposition`](../ams/mapping/index.md#amspoolcomposition)

  Returns this model's physical AMS unit pool structure.

  Whether standard AMS and AMS-HT units share one combined pool or draw from independent
  pools, each pool's unit-count ceiling, and whether an AMS Lite attaches alongside or
  instead of the shared pool. Confirmed against `MODEL_MATRIX.csv`'s "AMS Unit Limits" row.
  Size a per-unit UI from
  `AmsPoolComposition::max_units`.

- <span id="modelquirks-supports-nozzle-offset-calibration"></span>`fn supports_nozzle_offset_calibration(&self) -> bool`

  Returns true if the model runs nozzle offset calibration — every model with more than one hotend.

- <span id="modelquirks-supports-heatbed-thermal-calibration"></span>`fn supports_heatbed_thermal_calibration(&self) -> bool`

  Returns true if the model runs heatbed leveling and thermal profile calibration (`calibration` option bit 5).

  False on every model so far. Observed inert on a P1S: the firmware accepts the bit,
  acknowledges the command `"result": "success"`, and queues no stage for it
  [REF-MQTT-LIFECYCLE]. Since the wire reports success either way, a model is assumed not to
  support this until a capture shows a stage queued for it: guessing wrong toward
  "unsupported" costs a rejected command rather than a silently skipped calibration.

- <span id="modelquirks-supported-calibration"></span>`fn supported_calibration(&self) -> CalibrationOption` — [`CalibrationOption`](../types/control/index.md#calibrationoption)

  Returns the `calibration` routines this model actually executes [REF-MQTT-LIFECYCLE].

  Bed leveling, vibration compensation and motor noise (bits 1–3) are supported everywhere
  observed. Nozzle height (bit 4) follows [`Self::supports_nozzle_offset_calibration`](#modelquirks) and
  heatbed thermal (bit 5) follows [`Self::supports_heatbed_thermal_calibration`](#modelquirks). Bits 0 and
  6 are internal/undocumented and never included.

- <span id="modelquirks-is-bed-on-z"></span>`fn is_bed_on_z(&self) -> bool`

  Returns true if the build plate moves along the Z-axis (CoreXY bed-on-Z platforms) [REF-MOTO-GCODE].

- <span id="modelquirks-validate-gcode"></span>`fn validate_gcode(&self, gcode: &str, mains_220v: Option<bool>) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Checks raw G-code against this model's limits: what `PrinterClient::send_gcode` enforces.

  Rejects, with [`Error::ModelMismatch`]:

  - axis-constrained `G28` (Z, X or Y) on a bed-on-Z model, which risks a nozzle-to-plate
    collision; bed-slingers allow every homing variant [REF-MOTO-GCODE];
  - an `M104`/`M109` `S`/`R`/`B` above [`Self::nozzle_temp_max`](#modelquirks);
  - an `M140`/`M190` `S`/`R` above [`Self::bed_temp_max`](#modelquirks) for `mains_220v`;
  - any `M141`/`M191` on a model without an active chamber heater, and an `S`/`R` above
    [`Self::chamber_heater_temp_max`](#modelquirks) on one with a heater.

  A temperature argument that isn't a plain decimal (`S3e2`, `S0x1F`) is rejected with
  [`Error::InvalidArgument`](../error/index.md#error) rather than interpreted. Unlike the typed setters, nothing is
  clamped: the G-code is either sent as written or refused.

  Every statement is checked independently, splitting on `\n` and a bare `\r` —
  multi-statement payloads are a documented, supported wire shape (see `GCodeRequest`).
  Comments and a leading `M117` message are skipped; `G28X`, `G 28 Z` and `G028 Z` are all
  recognized as `G28`, since the firmware's parser is undocumented and the scan resolves
  every ambiguity toward rejecting.

  Relative moves are **not** bounded — the printer reports no absolute position, so there is
  nothing to bound them against; `move_relative` caps a single move's distance instead.

- <span id="modelquirks-build-volume"></span>`fn build_volume(&self) -> BuildVolume` — [`BuildVolume`](#buildvolume)

  Returns this model's maximum safe travel per axis.

- <span id="modelquirks-is-valid-nozzle-id"></span>`fn is_valid_nozzle_id(&self, id: u8) -> bool`

  Whether `id` addresses a nozzle on this model, as `PrinterClient::set_nozzle_temperature` and the print-job nozzle mapping use it.

  On a tool changer ([`has_nozzle_rack`](#modelquirks), H2C, H3C and P3C) that is `0` or
  a dock id in [`rack_nozzle_ids`](#modelquirks) (`16..=21` on the H2C, `16..=24` on
  the H3C, `16..=22` on the P3C) — *not* `0..physical_nozzle_count()`, even though that count is `7` or `9` there.
  Elsewhere it is `0..physical_nozzle_count()`.

  **`0` stays valid on every rack model, the H3C included, though the H3C has no fixed
  hotend** and its telemetry lists only ids `16..=24`. `0` addresses the extruder, meaning
  whichever hotend is currently mounted. It is not a `T` word to put in the G-code: an H3C
  ignores `M104 T0 S<t>` (bambuddy #3962), so on a model with one
  [extruder](#modelquirks) `set_nozzle_temperature` sends plain `M104 S<t>` for `0`.

  `reference/04_toolhead_thermal_motion.md` §4 confirms `16..=21` for the H2C rack slots'
  telemetry `stat` field only, not that a write to a passively stored tool does anything, so
  this is a permissive address check, not a statement about effect.

- <span id="modelquirks-relative-move-gcode"></span>`fn relative_move_gcode(&self, axis: Axis, distance: f32, feedrate: u32) -> Option<String>` — [`Axis`](#axis)

  Generates a bounded relative move on one axis [REF-MOTO-GCODE].

  `None` when `distance` is zero, non-finite, or exceeds the axis's travel in
  [`build_volume()`](#modelquirks). The cap bounds a single command, not the toolhead's
  position — see `format_move_gcode`.

- <span id="modelquirks-requires-wallclock-rtsp-timestamps"></span>`fn requires_wallclock_rtsp_timestamps(&self) -> bool`

  Returns true if the model's RTSP camera stream requires wallclock timestamps instead of embedded RTP clock ticks to avoid frame freezing [REF-CAM-RTSPS].

- <span id="modelquirks-has-auxiliary2-fan"></span>`fn has_auxiliary2_fan(&self) -> bool`

  Returns true if the model has a second auxiliary fan (port 10) [REF-CLIM-FANS].

  Its side is per model: right on the X2D, left on the P2S; see `FanTarget::Auxiliary2`.

- <span id="modelquirks-has-auxiliary-fan"></span>`fn has_auxiliary_fan(&self) -> bool`

  Returns true if the model has a primary auxiliary fan (port 2) [REF-CLIM-FANS].

  Its side is per model: left on the X2D, right on the P2S; see `FanTarget::Auxiliary`.

  Every model except A1, A1 Mini, A2L (open-frame bed-slingers lacking this fan), P1P
  (`MODEL_MATRIX.csv` lists it `Optional`, not guaranteed present) and the plain X1
  (BambuStudio's X1 profile sets `auxiliary_fan` to `0`).

- <span id="modelquirks-has-chamber-exhaust-fan"></span>`fn has_chamber_exhaust_fan(&self) -> bool`

  Returns true if the model has a chamber exhaust/filtration fan (port 3): H2S, H2D, H2D Pro, H2C, P3C, X2D [REF-CLIM-FANS].

- <span id="modelquirks-supports-airduct-mode"></span>`fn supports_airduct_mode(&self) -> bool`

  Returns true if the model switches climate modes with airduct dampers: H2S, H2D, H2D Pro, H2C, H3C, P2S, P3C, X2D [REF-CLIM-FANS].

- <span id="modelquirks-prompt-sound-support"></span>`fn prompt_sound_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer can play prompt sound notifications, with its provenance.

  Reported by `fun` bit 8, else `home_flag` bit 18 (BambuStudio `ParseDetectionV1_0`).
  Otherwise the model rule: A1, A1 Mini and A2L only, BambuStudio's per-model
  `support_prompt_sound` (`N1.json`, `N2S.json`, `N9.json`).

- <span id="modelquirks-auto-recovery-support"></span>`fn auto_recovery_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer can set step-loss auto-recovery, with its provenance.

  No telemetry bit reports it. BambuStudio's per-model `support_auto_recovery_step_loss` is
  true on every model, but on the X1 and X1C only from firmware `01.01.01.00`; with that
  version unread, they are assumed supported.

- <span id="modelquirks-filament-backup-support"></span>`fn filament_backup_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer can set AMS Filament Backup, with its provenance.

  The same model rule as [`auto_recovery_support`](#modelquirks), from
  BambuStudio's per-model `support_filament_backup`. BambuStudio additionally hides the
  control without an AMS attached (`DevFilaSystem::CanShowFilamentBackup`); this does not
  check for one.

- <span id="modelquirks-filament-tangle-detect-support"></span>`fn filament_tangle_detect_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer can detect filament tangles, with its provenance.

  Reported by `fun` bit 9, else `home_flag` bit 19. No model rule exists, so nothing
  reported means `Assumed(false)`.

- <span id="modelquirks-nozzle-blob-detect-support"></span>`fn nozzle_blob_detect_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer has on/off nozzle blob detection, with its provenance.

  Reported by `fun` bit 13, else `home_flag` bit 25. No model rule exists, so nothing
  reported means `Assumed(false)`.

- <span id="modelquirks-smart-nozzle-blob-detect-support"></span>`fn smart_nozzle_blob_detect_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer has the off/on/auto smart nozzle blob detection, with its provenance.

  Reported by `fun2` bit 15 only. No model rule exists, so nothing reported means
  `Assumed(false)` — always the case on P1 and A1, which send no `fun2`.

- <span id="modelquirks-air-print-detect-support"></span>`fn air_print_detect_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer has non-visual air-printing detection, with its provenance.

  Reported by `home_flag` bit 29 (`DeviceManager.cpp`). No model rule exists, so
  nothing reported means `Assumed(false)`. BambuStudio also forces it off while the AMS
  runs its AMS2/AMS-HT firmware (`DeviceManager.cpp`); this crate doesn't decode
  which AMS firmware runs, so that override isn't applied.

- <span id="modelquirks-air-purification-support"></span>`fn air_purification_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer can purify chamber air at print end, with its provenance.

  Reported by `fun2` bit 4 only. No model rule exists, so nothing reported means
  `Assumed(false)`.

- <span id="modelquirks-door-open-check-support"></span>`fn door_open_check_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer can warn or pause when its door opens mid-print, with its provenance.

  Reported by `fun` bit 12 (`DeviceManager.cpp`). Otherwise inferred from the model's
  door sensor: a printer without one can't check its door.

- <span id="modelquirks-idle-heating-protection-support"></span>`fn idle_heating_protection_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer has idle heating protection, with its provenance.

  Reported by `fun` bit 62 (`DevPrintOptions.cpp`). No model rule exists, so nothing
  reported means `Assumed(false)` — always the case on P1 and A1, which send no `fun`.

- <span id="modelquirks-file-tunnel-support"></span>`fn file_tunnel_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer serves the port-6000 file tunnel, with its provenance [REF-FILESVC].

  Reported by `fun` bit 31, BambuStudio's `is_support_brtc` ("support tcp and upload
  protocol"). Studio uses that bit to choose the tunnel over FTPS for uploads
  (`SendToPrinterDialog`) and to enable its skip-objects button
  (`PrintingTaskPanel::enable_partskip_button`).

  Without a reported bit: a chamber-image model ([`CameraProtocol::BinaryJpeg`](../camera/index.md#cameraprotocol)) is
  `Inferred(false)`. Those printers send no `fun`, and their port 6000 is the camera server,
  which ignores the tunnel's login (P1S, `01.10.00.00`). Any other model is `Assumed(true)`,
  unlike Studio, which defaults the flag to false until telemetry arrives: every captured
  RTSPS model that sends `fun` sets the bit, and a client that tries and fails the handshake
  falls back to FTPS.

- <span id="modelquirks-internal-storage-support"></span>`fn internal_storage_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer has internal storage (`emmc`) to upload to and print from, with its provenance [REF-FILESVC].

  For a printer not yet connected, such as one in a list of upload targets. A connected
  client asks the printer itself with
  [`PrinterClient::upload_storages`](../client/index.md#printerclient), which
  reads the file tunnel's storage list.

  Reported by `fun2` bit 0, BambuStudio's `is_support_print_with_emmc` (`DeviceManager.cpp`,
  `parse_new_info`). In LAN mode Studio's print dialog lets a job start with no card when it
  is set (`SelectMachineDialog::update_show_status`), and passes it to the print job as
  `could_emmc_print`. The captured P2S, H2C and X2D set it.

  Without a reported bit, the model rule is `Inferred`. No upstream records a model's
  storages directly, so it follows BambuStudio's per-model `support_print_without_sd`
  (`resources/printers/*.json`, from each model's first firmware). That is true for X1, X1C,
  X1E, X2D, P2S, P3C, H2S, H2D, H2D Pro, H2C and H3C, and false for P1P, P1S, A1, A1 mini and
  A2L. bambuddy agrees for the H2 series, P2S and X2D, whose firmware keeps sent files on
  eMMC (`services/print_storage.py`). It says nothing of the X1 series, P3C or H3C, so those
  rows rest on Studio alone. The false models also don't serve the file tunnel
  ([`file_tunnel_support`](#modelquirks)), the only way to reach internal
  storage. A model with no rule, such as an unrecognized one, is `Assumed(false)`.

- <span id="modelquirks-external-storage-support"></span>`fn external_storage_support(&self) -> Support` — [`Support`](#support)

  Returns whether the printer has external storage (a microSD card slot or a USB port), with its provenance.

  Always `Assumed(true)`. No upstream records it per model, and no telemetry reports the
  slot rather than the medium. Both upstreams treat every model as having one: bambuddy
  states that port 990 "on every Bambu model" serves external storage, the SD card or USB
  stick (`services/print_storage.py`), and BambuStudio's LAN send over FTPS (`SendJob`), the
  path for every model without the file tunnel, targets it. Over the tunnel, Studio's send
  dialog (`SendToPrinterDialog::update_storage_list`) shows each non-`emmc` storage label as
  "External", greyed out when the card state is `NO_SDCARD`. Whether a medium is in the slot is
  `Telemetry::sdcard_status`. Nothing says
  whether the slot takes a card or a USB stick.

- <span id="modelquirks-supports-store-sent-files"></span>`fn supports_store_sent_files(&self) -> bool`

  Returns true if the model can keep sent print files on external storage: X1, X1C, X2D, P2S, P3C, H2S, H2D, H2D Pro, H2C, H3C.

  No telemetry bit reports it. BambuStudio's per-model
  `support_save_remote_print_file_to_storage` (`resources/printers/*.json`) is true from
  each listed model's first firmware and absent elsewhere.

- <span id="modelquirks-supports-filament-weight-edit"></span>`fn supports_filament_weight_edit(&self, rfid_spool: bool) -> bool`

  Returns true if a tray's spool weight can be edited on this model: H3C, P3C.

  `rfid_spool` asks about a tray holding a Bambu RFID spool, which BambuStudio's per-model
  profile flags separately: `support_filament_remain_edit` and
  `support_filament_remain_edit_rfid` (`resources/printers/*.json`), both `true` in
  `N10.json` and `N11.json` and absent elsewhere. bambuddy keeps the same model list
  (`FILAMENT_REMAIN_EDIT_MODELS`, `FILAMENT_REMAIN_EDIT_RFID_MODELS`).
  `Telemetry::filament_weight_edit_support`
  also honors a flag the printer reports.

- <span id="modelquirks-xcam-module-support"></span>`fn xcam_module_support(&self, module: XcamModule, ctx: &QuirkContext<'_>) -> Support` — [`XcamModule`](../types/control/index.md#xcammodule), [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer runs one camera detector that `xcam_control_set` can switch, with its provenance.

  Per module, following BambuStudio (`DevPrintOptions.cpp` `ParseDetectionV1_0`, per-model
  `resources/printers/*.json`):

  * **AI monitoring** — reported by `xcam.cfg` being present, else the model rule below.
  * **Build plate marker detection** — the model rule below.
  * **Spaghetti, pile-up, nozzle clumping, air printing** — `fun` bits 42-45, else
    `Assumed(false)`.
  * **Build plate alignment, foreign object, displacement** — `fun2` bits 2, 13, 14, else
    `Assumed(false)`.
  * **First-layer inspection** — per-model `support_first_layer_inspect`: X1, X1C, X1E only.

  The model rule for AI monitoring and plate markers is `support_ai_monitoring` /
  `support_build_plate_marker_detect`, true on X1, X1C, X1E, X2D, P2S, P3C and the H2 family (H3C included), and
  on X1/X1C only from the release in [`auto_recovery_support`](#modelquirks).
  P1 and A1 profiles mark every camera detector unsupported.

- <span id="modelquirks-pa-calibration-support"></span>`fn pa_calibration_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer can run flow dynamics (pressure advance) calibration as part of a print job, with its provenance.

  This gates [`PrintJobConfig::flow_calibration`](../mqtt/index.md),
  the printer-side automatic PA calibration; BambuStudio's Send dialog hides that control
  without it (`SelectMachine.cpp`, `update_option_opts`). Resolved as BambuStudio's
  `is_support_pa_calibration` (`DeviceManager.cpp`):

  * `print.support_flow_calibration`, a plain boolean, wins when the printer sends it. No
    capture shows one doing so: in BambuStudio the value comes from its printer profile
    (`resources/printers/<type>.json`), and the bits below overwrite it whenever they are
    reported, so the profile value is not used as a model rule here.
  * Otherwise `fun` bit 7, else `home_flag` bit 16. **P1P and P1S ignore both bits**:
    BambuStudio forces the result false on `series_p1p` because those printers push the
    bit set without supporting the calibration (the P1S fixture's `home_flag` has bit 16
    set), so the answer there is `Inferred(false)`.
  * Nothing reported means `Assumed(false)`, BambuStudio's initializer.

- <span id="modelquirks-pa-calibration-auto-support"></span>`fn pa_calibration_auto_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether per-job flow dynamics calibration can be set to Auto, with its provenance.

  Auto calibrates only when the filament or nozzle changed since the last calibration
  (Bambu Lab wiki, *Flow Dynamics Calibration*). It needs
  [`pa_calibration_support`](#modelquirks) first, whose answer is returned
  unchanged when it denies. Otherwise the model rule: BambuStudio's per-model
  `support_auto_flow_calibration` (`resources/printers/*.json`), true on H2S, H2D, H2D Pro,
  H2C, H3C, P2S, P3C, X2D and A2L. The wiki lists the same models, less the A2L, as offering
  Auto/On/Off (its listing for the H3C and P3C has not been checked); X1 and A1 offer On/Off
  only.

  BambuStudio also refuses Auto for filaments in a model's `auto_cali_not_support_filaments`,
  but every model with that list (`GFU03`, `GFU04`) lacks Auto anyway, so this doesn't check
  filaments.

- <span id="modelquirks-pa-mode-support"></span>`fn pa_mode_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer accepts the per-job PA profile mode, with its provenance.

  This gates [`PrintJobConfig::pa_profile_shared_by_type`](../mqtt/index.md).
  Reported by `fun2` bit 3 only, BambuStudio's `is_support_pa_mode`; its only use upstream
  is to show that option in the Send dialog (`SelectMachine.cpp`). No model rule exists,
  so nothing reported means `Assumed(false)`, always the case on P1 and A1, which send no
  `fun2`.

- <span id="modelquirks-door-open-check-slow-down-support"></span>`fn door_open_check_slow_down_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer has the door-open check's slow-down mode, with its provenance.

  Reported by `fun2` bit 27 only, BambuStudio's `is_support_door_open_check_slow_down`
  (`DeviceManager.cpp`, `parse_new_info`); `MachineObject::command_set_door_open_check` says
  never to push the mode to a firmware not reporting it. No model rule exists, so nothing
  reported means `Assumed(false)`, always the case on P1 and A1, which send no `fun2`.

- <span id="modelquirks-non-visual-air-print-detect-support"></span>`fn non_visual_air_print_detect_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer has the second, non-visual air-printing detection, with its provenance.

  This is the `print_option` `air_printing_detection` setting (`cfg` bit 41), separate from
  the `air_print_detect` one [`air_print_detect_support`](#modelquirks)
  covers. Reported by `fun2` bit 32 only, BambuStudio's `is_support_detect`
  (`DevPrintOptions.cpp`). No model rule exists, so nothing reported means
  `Assumed(false)`.

- <span id="modelquirks-internal-model-read-support"></span>`fn internal_model_read_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer serves file-tunnel reads of its internal-storage models, with its provenance.

  Reported by `fun2` bit 17 only, BambuStudio's `is_support_model_internal_storage`
  (`DeviceManager.cpp`, `parse_new_info`), which shows the Internal tab for models only when
  it is set. Listing internal models works regardless; a printer with the bit clear answers
  `SUB_FILE` and `FILE_DOWNLOAD` of one with `2` (`reference/08_file_service.md` §8.4,
  single source). No model rule exists, so nothing reported means `Assumed(false)`, always
  the case on P1 and A1, which send no `fun2`.

- <span id="modelquirks-light-support"></span>`fn light_support(&self, node: LedNode, ctx: &QuirkContext<'_>) -> Support` — [`LedNode`](../types/control/index.md#lednode), [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether the printer has the light `node`, with its provenance.

  Answered from telemetry, not a per-model table. BambuStudio has no per-model light data
  (`DevLamp::CtrlSetChamberLight`, `DeviceCore/DevLampCtrl.cpp`, always sends both
  `chamber_light` and `chamber_light2` and never `work_light`), and ha-bambulab's model
  table (`Features.CHAMBER_LIGHT_2`, `pybambu/models.py`) conflicts with its own X2D
  capture, whose `lights_report` lists only `chamber_light` and `work_light`
  (`pybambu/mock_data/MOCK-X2D.json`).

  [`Reported(true)`](#support) once any frame's `lights_report` has named the node;
  [`Reported(false)`](#support) once a full status report has carried a list
  without it, since an incremental frame may name only the node that changed and never
  settles absence. Otherwise [`Assumed(true)`](#support): nothing settles it, so
  the command is not refused.

  `heatbed_light` is not modelled: [`LedNode`](../types/control/index.md#lednode) has no variant for it.

- <span id="modelquirks-k-profile-selection-support"></span>`fn k_profile_selection_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether a loaded filament's PA (K-value) can be set by choosing a stored PA profile, with its provenance.

  Reported by `print.cali_version`: BambuStudio's AMS slot editor shows its PA profile
  picker when the printer has reported a version above `-1` (`DevCalib::IsVersionInited`,
  `AMSMaterialsSetting::Popup`). Select a profile with
  [`select_k_profile`](../client/index.md#printerclient). Without it
  BambuStudio offers a raw K input instead, so `false` means "no stored-profile picker", not
  "no per-filament PA". Nothing reported means `Assumed(false)`.

  **A slot's K-value applies only to a job sent with flow dynamics calibration Off.** With
  it On or Auto the printer uses the calibrated value instead; the Bambu Lab wiki
  (*Flow Dynamics Calibration*) says a selected profile's K "will still be displayed, but
  will only be effective in the 'Off' position". A slot with no profile uses the printer's
  default compensation.

- <span id="modelquirks-card-mount-path"></span>`fn card_mount_path(&self) -> Option<&'static str>`

  Where the printer mounts its card or USB drive in its own file system, such as `/sdcard`; `None` where it isn't known.

  The printer's own path to a file on external storage is this + the file's FTPS path
  (`/cache/x.3mf` is `/sdcard/cache/x.3mf` on a P1S, `/media/usb0/cache/x.3mf` on an H2D).
  `/sdcard` is BambuStudio's `"ftp_folder": "sdcard/"` in `resources/printers/<id>.json`
  (P1P, P1S, A1, A1 mini, A2L), measured on a P1S (#765), and ha-bambulab's url for the X1,
  X1C and X1E, unmeasured. `/media/usb0` is observed on the H2D, H2C and X2D only; on the H2C
  it is seen in file listings and downloads, not yet in a print start. Every other model is
  `None` until a source shows its mount; `MODEL_MATRIX.csv`'s "Card Mount Path" row records
  what was searched.

  [`PrintJobConfig::for_file`](../mqtt/index.md) starts a card file
  listed over FTPS as `file://` + this + the listed path, because `ftp://<path>` reaches only
  the card root on a P1S (#765). Where it is `None`, a root file is still sent as
  `ftp://<name>`, and [`start_print`](../client/index.md#printerclient) refuses a file
  in a folder.

- <span id="modelquirks-has-buzzer"></span>`fn has_buzzer(&self) -> bool`

  Returns true if the model has a fire alarm buzzer module: H2S, H2D, H2D Pro, H2C (per pybambu).

- <span id="modelquirks-ams-remote-drying-support"></span>`fn ams_remote_drying_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether `ams_filament_drying` sent over MQTT is honored by this printer, with its provenance.

  "Honored" rather than "accepted": an unsupported printer acks `result: success` and
  silently discards the command.

  Resolved in two stages. First, `ctx.fun2` bit 5 — the printer's own answer
  (`DeviceManager.cpp`) — wins where it is present, in both directions, since a
  per-model rule is a claim about every unit of that model while `fun2` is the machine in
  front of you speaking. Second, when `fun2` is absent, the model's rule decides.

  **The second stage is the one that usually runs.** Only BambuStudio reads `fun2` at all,
  and the P1 and A1 families send no `fun2` (`reference/03_mqtt_telemetry.md`), so on a
  large share of real hardware the reported bit never appears.

  Model rules, sourced from Bambu Lab's per-model firmware release histories and its
  *Filament drying guide for AMS 2 Pro and AMS HT* wiki page (thresholds and rejected values
  tabulated in `reference/05_materials_ams.md` §5.4). BambuStudio has no model rule of its
  own — its `is_support_remote_dry` is a bare `false` initializer that only `fun2` ever sets:

  * **A1 / A1 Mini — never.** Not a hardware limit: these models take AMS 2 Pro and AMS-HT
    units from the shared pool. No known firmware path exposes a remote-dry command; the
    drying guide lists them as "not supported yet", and bambuddy lists them in
    `_DRYING_UNSUPPORTED_MODELS`. The gate is about the command channel, not the attachable
    hardware.
  * **P1P / P1S — never.** The AMS can dry, but only from the printer's own screen: P1
    `01.08.00.00` (2025-04-29) says drying starts "from the printer's screen", no later P1
    release adds remote drying, and the drying guide names both as unsupported. Bambu's P1
    manual agrees ("P1S connected AMS drying functions may only be controlled from the P1S
    screen"), bambuddy lists them in `_DRYING_SCREEN_ONLY_MODELS` citing its #2533, and this
    crate's own drying command was tested against a P1S directly.
  * **X1, X1C — never.** The drying guide names the X1C alongside P1 and A1 as "not supported
    yet"; X1 `01.09.00.00` (2025-04-29) carries the same screen-only sentence as P1
    `01.08.00.00`, and no X1/X1C release through `01.12.00.00` mentions remote drying.
  * **H2D, H2D Pro, H2S, H2C, P2S, X2D — firmware-gated.** The capability shipped in a
    specific release; see each model's constant for the version and its release history.
  * **A2L — always.** Its earliest published release, `01.01.00.00`, already has it.
  * **Everything else (X1E, unrecognized models) — assumed allowed.** No vendor source states
    either way; the printer answers `result: "fail"` if it can't.

  Takes a [`QuirkContext`](context/index.md#quirkcontext) so there is one answer to this question and not two that can
  disagree — the failure #240 fixed. Prefer
  `Telemetry::capabilities`, which builds
  the context from cached telemetry for you.

- <span id="modelquirks-ams-drying-while-printing-support"></span>`fn ams_drying_while_printing_support(&self, ctx: &QuirkContext<'_>) -> Support` — [`QuirkContext`](context/index.md#quirkcontext), [`Support`](#support)

  Returns whether an AMS drying cycle can run while a print is in progress, with its provenance.

  A separate, strictly narrower capability than
  [`ams_remote_drying_support`](#modelquirks). During a print the firmware
  lowers the drying temperature below the printed filament's softening point; this crate does
  not reimplement that clamp. On an unsupported printer the firmware refuses mid-print with
  `dry_sf_reason` `0`.

  Sourced from the drying guide's "Introduction to Simultaneous Drying and Printing Function"
  list plus each model's release history ("Added support for printing while filament is
  drying" / "Print While Drying"). **Defaults to deny**, unlike idle remote drying. No `fun2`
  bit reports it, but a reported *clear* remote-dry bit refuses it.

- <span id="modelquirks-nozzle-temp-max"></span>`fn nozzle_temp_max(&self) -> u16`

  Returns the maximum safe nozzle/hotend temperature in °C for this model.

- <span id="modelquirks-bed-temp-max"></span>`fn bed_temp_max(&self, mains_220v: Option<bool>) -> u16`

  Returns the maximum safe heated bed temperature in °C for this model.

  `mains_220v` is `Some(true)`/`Some(false)` when the printer's mains voltage region is
  known (from `PrinterTelemetry::is_220v_power()`, derived from `home_flag` bit 3), or
  `None` before any `home_flag` telemetry has been received. Only the X1 and X1C have a
  voltage-dependent ceiling, per the official spec sheet ("Max Build Plate Temperature:
  110°C @220V, 120°C @110V"); with the region unknown they return the lower one. Every
  other model ignores the parameter.

- <span id="modelquirks-chamber-heater-temp-max"></span>`fn chamber_heater_temp_max(&self) -> Option<u16>`

  Returns this model's active chamber heater ceiling in °C (M141), or `None` if it has no active chamber heater [REF-MOTO-GCODE].

  Supported on: X1E, X2D, H2S, H2D, H2D Pro, H2C, H3C. One `Option` rather than a "has heater"
  flag plus a ceiling, so the two facts can't be stated inconsistently.

#### Trait Implementations

##### `impl Clone for ModelQuirks`

- <span id="modelquirks-clone"></span>`fn clone(&self) -> ModelQuirks` — [`ModelQuirks`](#modelquirks)

##### `impl Copy for ModelQuirks`

##### `impl Debug for ModelQuirks`

- <span id="modelquirks-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `Axis`

```rust
enum Axis {
    X,
    Y,
    Z,
}
```

A motion axis.

#### Variants

- **`X`**

  X.

- **`Y`**

  Y.

- **`Z`**

  Z.

#### Implementations

- <span id="axis-const-all"></span>`const ALL: [Axis; 3]`

- <span id="axis-letter"></span>`const fn letter(self) -> char`

  The G-code letter for this axis.

#### Trait Implementations

##### `impl Clone for Axis`

- <span id="axis-clone"></span>`fn clone(&self) -> Axis` — [`Axis`](#axis)

##### `impl Copy for Axis`

##### `impl Debug for Axis`

- <span id="axis-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for Axis`

- <span id="axis-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for Axis`

##### `impl FromStr for Axis`

- <span id="axis-fromstr-type-err"></span>`type Err = Error`

- <span id="axis-fromstr-from-str"></span>`fn from_str(s: &str) -> Result<Self, Error>` — [`Error`](../error/index.md#error)

  Parses `x`/`y`/`z`, case-insensitively.

##### `impl Hash for Axis`

- <span id="axis-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for Axis`

- <span id="axis-partialeq-eq"></span>`fn eq(&self, other: &Axis) -> bool` — [`Axis`](#axis)

##### `impl ToString for Axis`

- <span id="axis-tostring-to-string"></span>`fn to_string(&self) -> String`

### `DoorSensor`

```rust
enum DoorSensor {
    None,
    HomeFlag,
    Stat,
}
```

Where a model reports its front door state, if it has a door sensor at all [REF-NET-DOOR].

#### Variants

- **`None`**

  No electronic door sensor, so no door state is ever reported.

- **`HomeFlag`**

  `home_flag` bit 23 (X1 series) — see
  `PrinterTelemetry::is_door_open_from_home_flag`.

- **`Stat`**

  `stat` (H2, P2S and X2D series) — see
  `PrinterTelemetry::is_door_open_from_stat`.

#### Trait Implementations

##### `impl Clone for DoorSensor`

- <span id="doorsensor-clone"></span>`fn clone(&self) -> DoorSensor` — [`DoorSensor`](#doorsensor)

##### `impl Copy for DoorSensor`

##### `impl Debug for DoorSensor`

- <span id="doorsensor-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DoorSensor`

##### `impl PartialEq for DoorSensor`

- <span id="doorsensor-partialeq-eq"></span>`fn eq(&self, other: &DoorSensor) -> bool` — [`DoorSensor`](#doorsensor)

### `NozzleLayout`

```rust
enum NozzleLayout {
    Single,
    Dual,
    Rack {
        docks: u8,
        fixed_hotend: bool,
    },
}
```

How a model's hotends are arranged.

#### Variants

- **`Single`**

  One hotend.

- **`Dual`**

  Two hotends on independent carriages (IDEX).

- **`Rack`**

  Hotends mounted from a swappable tool-changer rack, with or without a fixed hotend
  (H2C: 6 rack docks + 1 fixed hotend; H3C: 9 rack docks, P3C: 7 rack docks, no fixed hotend on either).
  
  A rack model addresses nozzles by *physical ID* rather than by extruder index, and the two
  namespaces overlap in a way that makes an untranslated value silently wrong rather than
  obviously wrong — see [`resolve_rack_nozzle_mapping`](../mqtt/commands/print_job/index.md#resolve-rack-nozzle-mapping).

#### Implementations

- <span id="nozzlelayout-nozzle-count"></span>`fn nozzle_count(self) -> u8`

  Returns the number of physical hotends, rack docks and the fixed hotend included.

- <span id="nozzlelayout-extruder-count"></span>`fn extruder_count(self) -> u8`

  Returns the number of extruders: `2` on an IDEX and on a rack with a fixed hotend (H2C), otherwise `1`.

  A rack with no fixed hotend (H3C, P3C) swaps all its hotends onto one extruder, so this is
  `1` there although [`nozzle_count`](#nozzlelayout) is `9` or `7`.

- <span id="nozzlelayout-rack-nozzle-ids"></span>`fn rack_nozzle_ids(self) -> Option<core::ops::RangeInclusive<u8>>`

  Returns the physical nozzle ids of a rack's docks, or `None` for a layout without a rack.

  `RACK_NOZZLE_ID_BASE ..= RACK_NOZZLE_ID_BASE + docks - 1`: `16..=21` for 6 docks, `16..=24` for 9.

- <span id="nozzlelayout-external-spool-ids"></span>`fn external_spool_ids(self) -> core::ops::RangeInclusive<u8>`

  Returns the ids the layout's external spool inputs report in `vt_tray` / `vir_slot`.

  A rack with no fixed hotend (H3C, P3C) has one input per dock, ids `256 - docks ..= 255`
  (`247..=255` on the H3C, `249..=255` on the P3C). Every other layout answers `254..=255`, the
  single-nozzle main and IDEX deputy holders; the H2C's per-hotend inputs are unrecorded, so
  it is not widened.

#### Trait Implementations

##### `impl Clone for NozzleLayout`

- <span id="nozzlelayout-clone"></span>`fn clone(&self) -> NozzleLayout` — [`NozzleLayout`](#nozzlelayout)

##### `impl Copy for NozzleLayout`

##### `impl Debug for NozzleLayout`

- <span id="nozzlelayout-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleLayout`

##### `impl PartialEq for NozzleLayout`

- <span id="nozzlelayout-partialeq-eq"></span>`fn eq(&self, other: &NozzleLayout) -> bool` — [`NozzleLayout`](#nozzlelayout)

### `Support`

```rust
enum Support {
    Reported(bool),
    Inferred(bool),
    Assumed(bool),
}
```

How a capability answer was reached — the printer's own report, an inference, or a default.

A plain `bool` collapses "this X1C reported the bit clear" and "no telemetry has arrived, so
yes was assumed" into the same value, though they warrant opposite handling: the first is
settled, the second means "ask again once connected". [`is_supported`](#support)
collapses back to that `bool` for callers that don't need the distinction.

Only capabilities that resolve a reported value against model rules against a default carry
this type. Static model facts (build volume, camera protocol, …) have no provenance question.

#### Variants

- **`Reported`**

  The printer said so itself, e.g. through a `fun2` capability bit.

- **`Inferred`**

  Derived from what is known about this printer without it saying so: its firmware version
  against a documented threshold, or a documented rule for its model.

- **`Assumed`**

  Nothing about this printer settles it, so this is the capability's default.

#### Implementations

- <span id="support-is-supported"></span>`fn is_supported(self) -> bool`

  The answer with its provenance discarded.

#### Trait Implementations

##### `impl Clone for Support`

- <span id="support-clone"></span>`fn clone(&self) -> Support` — [`Support`](#support)

##### `impl Copy for Support`

##### `impl Debug for Support`

- <span id="support-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for Support`

##### `impl PartialEq for Support`

- <span id="support-partialeq-eq"></span>`fn eq(&self, other: &Support) -> bool` — [`Support`](#support)


---

## Functions

### `firmware_at_least`

```rust
fn firmware_at_least(have: &str, want: &str) -> bool
```

Compares two Bambu firmware version strings, returning true if `have` is at least `want`.

Versions are dotted numeric quads (`"01.09.00.00"`). Compared component-wise as integers
rather than lexicographically: upstream's zero-padded strings happen to sort correctly as
text, but a single unpadded component (`"1.9.0.0"`) would silently compare wrong, and nothing
guarantees the padding.

Missing trailing components read as `0`, so `"01.09"` and `"01.09.00.00"` are equal. A
component that isn't a number makes the whole comparison `false` — an unparseable version
cannot be shown to meet a minimum, and claiming a capability on a string we failed to read is
the wrong direction to fail.

### `decode_fan_percentage`

```rust
fn decode_fan_percentage(raw: Option<&str>) -> Option<u8>
```

Decodes a raw fan-speed telemetry string (`cooling_fan_speed`/`big_fan1_speed`/ `big_fan2_speed`/`heatbreak_fan_speed`) into a 0-100 percentage via [`fan_step_to_percentage()`](#fan-step-to-percentage).
Returns `None` if `raw` is absent or not a valid `u8`.

### `fan_step_to_percentage`

```rust
fn fan_step_to_percentage(step: u8) -> u8
```

Converts a discrete fan speed step (0 to 15) to an integer percentage (0 to 100) [REF-CLIM-FANS].

Implements standard mathematical rounding logic: `Round(Step * 100 / 15)`.


---

## Constants

### `RACK_NOZZLE_ID_BASE`
```rust
const RACK_NOZZLE_ID_BASE: u8 = 16u8;
```

Physical nozzle id of a tool changer's first rack dock; dock `n` (from 0) is `RACK_NOZZLE_ID_BASE + n` [REF-THER-DECODE].

