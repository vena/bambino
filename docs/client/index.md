*[bambino](../index.md) / [client](index.md)*

---

# Module `client`

# Printer Client

This is the main entry point for most users. [`PrinterClient`](#printerclient) wraps an MQTT session
(and optionally an FTPS connection) into a single coordinated interface with methods
for thermal control, motion, print management, AMS operations, and hardware queries.

The client applies model-aware safety checks automatically:

- **Homing safety** — On CoreXY (bed-on-Z) printers, partial homing commands like
  `G28 Z` can crash the nozzle into the plate. The client enforces bare `G28` only.
- **Z-axis travel limits** — Relative Z moves are clamped to the model's mechanical
  bounds and wrapped in reference-mode push/pop (`M1002`) to prevent bed crashes.
- **Chamber heater guards** — `set_chamber_temperature()` rejects requests on models
  without an active PTC heater (open-frame machines like A1/P1).
- **Fan routing** — Fan commands are directed to the correct controller, including
  the second auxiliary fan (port 10) on models that have one (P2S, X2D, etc.).

## Contents

- [Modules](#modules)
  - [`capabilities`](#capabilities)
  - [`command`](command/index.md)
  - [`drying`](drying/index.md)
  - [`dummy`](dummy/index.md)
  - [`types`](#types)
- [Types](#types)
  - [`PrinterClient`](#printerclient)
- [Traits](#traits)
- [Constants](#constants)
  - [`DEFAULT_COMMAND_TIMEOUT`](#default-command-timeout)
  - [`DEFAULT_CONNECT_TIMEOUT`](#default-connect-timeout)
  - [`KEEPALIVE_TICK_SECS`](#keepalive-tick-secs)
  - [`SEQUENCE_ID_FLOOR`](#sequence-id-floor)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`capabilities`](#capabilities) | mod | # Client-Scoped Capabilities |
| [`command`](command/index.md) | mod | # Command Handles and Outcomes |
| [`drying`](drying/index.md) | mod | # Drying Cycle Builder |
| [`dummy`](dummy/index.md) | mod | Zero-cost dummy implementations for [`PrinterClient`](#printerclient)'s type parameters. |
| [`types`](#types) | mod | Client-facing helper types (telemetry events, print progress, calibration options). |
| [`PrinterClient`](#printerclient) | struct | High-level client for controlling a Bambu Lab printer, and the entry point for every channel it coordinates. |
| [`DEFAULT_COMMAND_TIMEOUT`](#default-command-timeout) | const | Default command timeout; override with [`PrinterClient::with_command_timeout`](#printerclient). |
| [`DEFAULT_CONNECT_TIMEOUT`](#default-connect-timeout) | const | Default bound on each channel's dial+TLS+handshake; override with [`PrinterClient::with_connect_timeout`](#printerclient). |
| [`KEEPALIVE_TICK_SECS`](#keepalive-tick-secs) | const | How often to call [`PrinterClient::keepalive_tick`]: half the 30s keepalive this client advertises in CONNECT, so a missed tick still leaves margin before the broker's 45s cutoff. |
| [`SEQUENCE_ID_FLOOR`](#sequence-id-floor) | const | Lowest `sequence_id` this client mints, above every range another party on the shared report topic is known to use. |

## Modules

- [`capabilities`](capabilities/index.md#capabilities) — # Client-Scoped Capabilities
- [`command`](command/index.md) — # Command Handles and Outcomes
- [`drying`](drying/index.md) — # Drying Cycle Builder
- [`dummy`](dummy/index.md) — Zero-cost dummy implementations for [`PrinterClient`](#printerclient)'s type parameters.
- [`types`](types/index.md#types) — Client-facing helper types (telemetry events, print progress, calibration options).


---

## Types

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

- <span id="calibrationoption-clone"></span>`fn clone(&self) -> CalibrationOption` — [`CalibrationOption`](../types/control/index.md#calibrationoption)

##### `impl Copy for CalibrationOption`

##### `impl Debug for CalibrationOption`

- <span id="calibrationoption-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for CalibrationOption`

- <span id="calibrationoption-default"></span>`fn default() -> CalibrationOption` — [`CalibrationOption`](../types/control/index.md#calibrationoption)

##### `impl Eq for CalibrationOption`

##### `impl FromIterator<CalibrationOption> for CalibrationOption`

- <span id="calibrationoption-fromiterator-from-iter"></span>`fn from_iter<I: IntoIterator<Item = CalibrationOption>>(iter: I) -> Self`

##### `impl Hash for CalibrationOption`

- <span id="calibrationoption-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for CalibrationOption`

- <span id="calibrationoption-partialeq-eq"></span>`fn eq(&self, other: &CalibrationOption) -> bool` — [`CalibrationOption`](../types/control/index.md#calibrationoption)

### `XcamDetectorState`

```rust
struct XcamDetectorState {
    pub enabled: Option<bool>,
    pub sensitivity: Option<XcamHaltSensitivity>,
}
```

One camera detector's last reported state, as `Telemetry::xcam_detector_state` answers it.

Either field is `None` when no report has carried it yet, when the module's source never
carries it on this printer's generation, or (for `sensitivity`) when the module takes none
([`XcamModule::takes_sensitivity`](../types/control/index.md#xcammodule)).

#### Fields

- **`enabled`**: `Option<bool>`

  Whether the detector is on.

- **`sensitivity`**: `Option<XcamHaltSensitivity>`

  How eagerly it halts the print. Only AI monitoring reports [`XcamHaltSensitivity::NeverHalt`](../types/control/index.md#xcamhaltsensitivity).

#### Trait Implementations

##### `impl Clone for XcamDetectorState`

- <span id="xcamdetectorstate-clone"></span>`fn clone(&self) -> XcamDetectorState` — [`XcamDetectorState`](../types/control/index.md#xcamdetectorstate)

##### `impl Copy for XcamDetectorState`

##### `impl Debug for XcamDetectorState`

- <span id="xcamdetectorstate-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for XcamDetectorState`

- <span id="xcamdetectorstate-default"></span>`fn default() -> XcamDetectorState` — [`XcamDetectorState`](../types/control/index.md#xcamdetectorstate)

##### `impl Eq for XcamDetectorState`

##### `impl Hash for XcamDetectorState`

- <span id="xcamdetectorstate-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for XcamDetectorState`

- <span id="xcamdetectorstate-partialeq-eq"></span>`fn eq(&self, other: &XcamDetectorState) -> bool` — [`XcamDetectorState`](../types/control/index.md#xcamdetectorstate)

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

- <span id="heatertemps-clone"></span>`fn clone(&self) -> HeaterTemps` — [`HeaterTemps`](#heatertemps)

##### `impl Copy for HeaterTemps`

##### `impl Debug for HeaterTemps`

- <span id="heatertemps-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for HeaterTemps`

- <span id="heatertemps-default"></span>`fn default() -> HeaterTemps` — [`HeaterTemps`](#heatertemps)

##### `impl Eq for HeaterTemps`

##### `impl Hash for HeaterTemps`

- <span id="heatertemps-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for HeaterTemps`

- <span id="heatertemps-partialeq-eq"></span>`fn eq(&self, other: &HeaterTemps) -> bool` — [`HeaterTemps`](#heatertemps)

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

- <span id="nozzletemps-clone"></span>`fn clone(&self) -> NozzleTemps` — [`NozzleTemps`](#nozzletemps)

##### `impl Copy for NozzleTemps`

##### `impl Debug for NozzleTemps`

- <span id="nozzletemps-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleTemps`

##### `impl Hash for NozzleTemps`

- <span id="nozzletemps-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for NozzleTemps`

- <span id="nozzletemps-partialeq-eq"></span>`fn eq(&self, other: &NozzleTemps) -> bool` — [`NozzleTemps`](#nozzletemps)

### `TrayFilamentWithKProfile`

```rust
struct TrayFilamentWithKProfile {
    pub setting: super::CommandOutcome,
    pub selection: Option<super::CommandHandle>,
}
```

What [`PrinterClient::set_tray_filament_with_k_profile`](#printerclient) did.

#### Fields

- **`setting`**: `super::CommandOutcome`

  The printer's answer to the filament setting.

- **`selection`**: `Option<super::CommandHandle>`

  The K-profile selection, sent only when `setting` is `CommandOutcome::Accepted`.
  
  Its own outcome is still to come, from [`poll_telemetry`](#printerclient)
  or [`await_ack`](#printerclient).

#### Trait Implementations

##### `impl Clone for TrayFilamentWithKProfile`

- <span id="trayfilamentwithkprofile-clone"></span>`fn clone(&self) -> TrayFilamentWithKProfile` — [`TrayFilamentWithKProfile`](#trayfilamentwithkprofile)

##### `impl Debug for TrayFilamentWithKProfile`

- <span id="trayfilamentwithkprofile-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for TrayFilamentWithKProfile`

##### `impl PartialEq for TrayFilamentWithKProfile`

- <span id="trayfilamentwithkprofile-partialeq-eq"></span>`fn eq(&self, other: &TrayFilamentWithKProfile) -> bool` — [`TrayFilamentWithKProfile`](#trayfilamentwithkprofile)

### `Capabilities<'a>`

```rust
struct Capabilities<'a> {
    // [REDACTED: Private Fields]
}
```

Capability answers for one printer, with its cached telemetry already supplied.

Created by `Telemetry::capabilities()`. See the
[module docs](self) for what is and isn't forwarded here.

#### Implementations

- <span id="capabilities-context"></span>`fn context(&self) -> &QuirkContext<'a>` — [`QuirkContext`](../quirks/context/index.md#quirkcontext)

  The context these answers are resolved against.

  Useful for asking the same question of a different model, or for seeing which inputs were
  actually available — an answer resolved with `firmware: None` rests on a model rule
  rather than on anything the printer said.

- <span id="capabilities-quirks"></span>`fn quirks(&self) -> &'static ModelQuirks` — [`ModelQuirks`](../quirks/index.md#modelquirks)

  The underlying model quirks, for the capabilities that take no context.

- <span id="capabilities-supports-ams-remote-drying"></span>`fn supports_ams_remote_drying(&self) -> bool`

  Whether this printer honors `ams_filament_drying` sent over MQTT.

  Resolves the printer's reported `fun2` bit 5 against the model's own rules — never
  supported on A1/A1 Mini, P1P/P1S and X1/X1C, firmware-gated on
  H2D/H2D Pro/H2S/H2C/H3C/P2S/P3C/X2D,
  always on A2L, assumed allowed elsewhere. See
  [`ModelQuirks::ams_remote_drying_support`](../quirks/index.md#modelquirks)
  for the sourcing.

  **Gate UI on this rather than on a model check.** It is the same value
  `DryingCycle::send` tests, so a control offered on the
  strength of it will not then be refused.

  On a firmware-gated model an unread version does **not** deny the capability — it falls
  back to the model's answer, and only a version actually read and found older refuses.
  [`connect_mqtt()`](#printerclient) and
  [`connect_all()`](#printerclient) fetch the version for you, so a
  normally-connected client has it; a caller relying on lazy connection gets the
  model-rule answer instead.

- <span id="capabilities-ams-remote-drying-support"></span>`fn ams_remote_drying_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Remote-drying support with its provenance attached.

  The same answer as [`supports_ams_remote_drying`](capabilities/index.md#capabilities), plus
  whether it came from the printer ([`Support::Reported`](../quirks/index.md#support)), from its firmware version or a
  model rule ([`Support::Inferred`](../quirks/index.md#support)), or is the default because nothing was known yet
  ([`Support::Assumed`](../quirks/index.md#support)). Use it to tell "this printer can't" from "ask again once
  connected".

- <span id="capabilities-supports-ams-drying-while-printing"></span>`fn supports_ams_drying_while_printing(&self) -> bool`

  Whether an AMS drying cycle can run while a print is in progress.

  Strictly narrower than [`supports_ams_remote_drying`](capabilities/index.md#capabilities),
  and defaults to `false` when the firmware version is unknown — except on X2D and A2L,
  whose earliest firmware already has the feature, so they report `true` before
  `get_version()` completes. See
  [`ModelQuirks::ams_drying_while_printing_support`](../quirks/index.md#modelquirks) for the sourcing.

- <span id="capabilities-ams-drying-while-printing-support"></span>`fn ams_drying_while_printing_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Drying-while-printing support with its provenance attached.

  The same answer as
  [`supports_ams_drying_while_printing`](capabilities/index.md#capabilities).

- <span id="capabilities-file-tunnel-support"></span>`fn file_tunnel_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Port-6000 file tunnel support — see [`ModelQuirks::file_tunnel_support`](../quirks/index.md#modelquirks).

  Gate [`PrinterClient::file_tunnel`](#printerclient) and anything
  built on it on this; an `Assumed(true)` printer may still fail the handshake, which is the
  signal to use FTPS instead.

- <span id="capabilities-light-support"></span>`fn light_support(&self, node: LedNode) -> Support` — [`LedNode`](../types/control/index.md#lednode), [`Support`](../quirks/index.md#support)

  Whether the printer has the light `node` — see [`ModelQuirks::light_support`](../quirks/index.md#modelquirks).

  `Assumed(true)` until a full status report has listed the printer's lights.

- <span id="capabilities-prompt-sound-support"></span>`fn prompt_sound_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Prompt sound support — see [`ModelQuirks::prompt_sound_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-auto-recovery-support"></span>`fn auto_recovery_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Step-loss auto-recovery support — see [`ModelQuirks::auto_recovery_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-filament-backup-support"></span>`fn filament_backup_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  AMS Filament Backup support — see [`ModelQuirks::filament_backup_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-filament-tangle-detect-support"></span>`fn filament_tangle_detect_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Filament tangle detection support — see [`ModelQuirks::filament_tangle_detect_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-nozzle-blob-detect-support"></span>`fn nozzle_blob_detect_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  On/off nozzle blob detection support — see [`ModelQuirks::nozzle_blob_detect_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-smart-nozzle-blob-detect-support"></span>`fn smart_nozzle_blob_detect_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Smart nozzle blob detection support — see [`ModelQuirks::smart_nozzle_blob_detect_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-air-print-detect-support"></span>`fn air_print_detect_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Non-visual air-printing detection support — see [`ModelQuirks::air_print_detect_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-air-purification-support"></span>`fn air_purification_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  End-of-print air purification support — see [`ModelQuirks::air_purification_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-door-open-check-support"></span>`fn door_open_check_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Door-open check support — see [`ModelQuirks::door_open_check_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-door-open-check-slow-down-support"></span>`fn door_open_check_slow_down_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Door-open check slow-down mode support — see [`ModelQuirks::door_open_check_slow_down_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-non-visual-air-print-detect-support"></span>`fn non_visual_air_print_detect_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Non-visual air-printing detection (`air_printing_detection`) support — see [`ModelQuirks::non_visual_air_print_detect_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-idle-heating-protection-support"></span>`fn idle_heating_protection_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Idle heating protection support — see [`ModelQuirks::idle_heating_protection_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-pa-calibration-support"></span>`fn pa_calibration_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Per-job flow dynamics (pressure advance) calibration support — see [`ModelQuirks::pa_calibration_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-pa-calibration-auto-support"></span>`fn pa_calibration_auto_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Auto mode for per-job flow dynamics calibration — see [`ModelQuirks::pa_calibration_auto_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-internal-storage-support"></span>`fn internal_storage_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Internal storage (`emmc`) — see [`ModelQuirks::internal_storage_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-external-storage-support"></span>`fn external_storage_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  External storage — see [`ModelQuirks::external_storage_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-internal-model-read-support"></span>`fn internal_model_read_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  File-tunnel reads of internal-storage models — see [`ModelQuirks::internal_model_read_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-pa-mode-support"></span>`fn pa_mode_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Per-job PA profile mode support — see [`ModelQuirks::pa_mode_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-k-profile-selection-support"></span>`fn k_profile_selection_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Stored PA (K-value) profile selection for a loaded filament — see [`ModelQuirks::k_profile_selection_support`](../quirks/index.md#modelquirks).

- <span id="capabilities-refill-info-support"></span>`fn refill_info_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Whether the printer reports its AMS refill groups as `print.RefillInfo`, with its provenance.

  Reported by `fun2` bit 25 only, BambuStudio's switch to `RefillVersion::RefillInfo`
  (`DeviceManager.cpp`, `parse_new_info`). No model rule exists, so nothing reported means
  `Assumed(false)`, always the case on P1 and A1, which send no `fun2`. Single-source.

- <span id="capabilities-refill-manual-edit-support"></span>`fn refill_manual_edit_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Whether the refill groups may be read through the `refill` command and edited, with its provenance.

  Reported by `fun2` bits 25 and 26 together: BambuStudio's `IsSupportManualEdit` is
  `RefillInfo` version (bit 25) and the manual-edit bit (26), and every `refill` command it
  sends, queries included, sits behind it. Nothing reported means `Assumed(false)`.
  This is what gates [`PrinterClient::refill_query`](#printerclient)
  and the other `refill_*` methods.

- <span id="capabilities-manual-multi-color-support"></span>`fn manual_multi_color_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Whether the printer takes a slot's colour from `ams_filament_setting`'s `cols`/`ctype`, with its provenance.

  Reported by `fun2` bit 23 only (BambuStudio `is_support_filament_manual_multi_color`,
  bambuddy `manual_multi_color`). Such a printer keeps the slot's old colour when it gets
  `tray_color` alone, so
  [`PrinterClient::set_tray_filament`](#printerclient) adds
  the two fields when this is supported. Nothing reported means `Assumed(false)`.

- <span id="capabilities-timelapse-memory-support"></span>`fn timelapse_memory_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Whether the printer supports what BambuStudio calls timelapse memory, with its provenance.

  Reported by `fun2` bit 36, else by `flag3` bit 20: BambuStudio reads both into
  `is_support_timelapse_memory`, `fun2` last (`DeviceManager.cpp`). Its send dialog forces
  timelapse off on a bed-slinger (A1, A1 mini, A2L) without this. Nothing reported means
  `Assumed(false)`. Informational: `start_print` sends
  [`PrintJobConfig::timelapse`](../mqtt/commands/index.md) as given.

- <span id="capabilities-filament-setting-while-printing-support"></span>`fn filament_setting_while_printing_support(&self) -> Support` — [`Support`](../quirks/index.md#support)

  Whether filament settings can be edited while a print runs, with its provenance.

  Reported by `flag3` bit 3 only, BambuStudio's `is_support_filament_setting_inprinting`
  (`DeviceManager.cpp`). Without it, its material dialog is disabled for every slot, external
  spools included, while a print runs or is paused. No `flag3` reported means
  `Assumed(false)`, BambuStudio's default. Single-source.

  Informational: it doesn't predict the printer's answer for a given slot, and
  [`PrinterClient::set_tray_filament`](#printerclient)
  doesn't check it. The slot feeding the running print can still refuse a setting when this
  is supported, and `Assumed(false)` doesn't show that a setting would be refused. See
  `reference/05_materials_ams.md` ("When `ams_filament_setting` Is Refused").

- <span id="capabilities-xcam-module-support"></span>`fn xcam_module_support(&self, module: XcamModule) -> Support` — [`XcamModule`](../types/control/index.md#xcammodule), [`Support`](../quirks/index.md#support)

  Camera detector support — see [`ModelQuirks::xcam_module_support`](../quirks/index.md#modelquirks).

#### Trait Implementations

##### `impl Clone for Capabilities<'a>`

- <span id="capabilities-clone"></span>`fn clone(&self) -> Capabilities<'a>` — [`Capabilities`](capabilities/index.md#capabilities)

##### `impl Copy for Capabilities<'a>`

##### `impl Debug for Capabilities<'_>`

- <span id="capabilities-debug-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

### `Channels<'a, MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>`

```rust
struct Channels<'a, MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO> {
    pub mqtt: super::MqttView<'a, MqttRawIO, MqttTls, MqttFactory, Timer>,
    pub file_tunnel: super::FileTunnelView<'a, CameraRawIO, CameraTls, CameraFactory, Timer>,
    pub ftps: super::FtpsView<'a, FtpsRawIO, FtpsTls, FtpsFactory, Timer>,
}
```

One view per channel of a [`PrinterClient`](#printerclient), from [`PrinterClient::channels`](#printerclient).

Each field borrows a different part of the client, so the views can be used at the same time
on one task with `join` or `select!`. Take the ones you need; the rest are dropped unused and
never touch the network.

#### Fields

- **`mqtt`**: `super::MqttView<'a, MqttRawIO, MqttTls, MqttFactory, Timer>`

  The MQTT session: telemetry, command outcomes and print control.

- **`file_tunnel`**: `super::FileTunnelView<'a, CameraRawIO, CameraTls, CameraFactory, Timer>`

  The port-6000 file tunnel, on printers that serve it.

- **`ftps`**: `super::FtpsView<'a, FtpsRawIO, FtpsTls, FtpsFactory, Timer>`

  The FTPS session to the SD card, on printers configured with it.

#### Trait Implementations

### `CommandHandle`

```rust
struct CommandHandle {
    // [REDACTED: Private Fields]
}
```

Names a command this client published, for matching the printer's answer to it.

Only a [`PrinterClient`](#printerclient) mints one, so a handle always refers to a
`sequence_id` this client actually sent.

#### Implementations

- <span id="commandhandle-command"></span>`fn command(&self) -> &str`

  Returns the wire command name, e.g. `"gcode_line"` or `"ams_filament_drying"`.

- <span id="commandhandle-sequence-id"></span>`fn sequence_id(&self) -> u32`

  Returns the `sequence_id` the command was published under, which the printer echoes back.

- <span id="commandhandle-ack"></span>`fn ack(&self) -> AckExpectation` — [`AckExpectation`](command/index.md#ackexpectation)

  Returns whether an echo is coming for this command.

#### Trait Implementations

##### `impl Clone for CommandHandle`

- <span id="commandhandle-clone"></span>`fn clone(&self) -> CommandHandle` — [`CommandHandle`](command/index.md#commandhandle)

##### `impl Debug for CommandHandle`

- <span id="commandhandle-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for CommandHandle`

##### `impl Hash for CommandHandle`

- <span id="commandhandle-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for CommandHandle`

- <span id="commandhandle-partialeq-eq"></span>`fn eq(&self, other: &CommandHandle) -> bool` — [`CommandHandle`](command/index.md#commandhandle)

### `CommandRefusal`

```rust
struct CommandRefusal {
    pub result: Option<String>,
    pub reason: Option<String>,
    pub err_code: Option<u32>,
    pub errno: Option<i32>,
}
```

The printer's stated reasons for refusing a command.

Every field is as the printer sent it, and any of them may be absent: `result`/`reason` are
the generic pair, `err_code` a device error code, and `errno` a per-command code.

#### Fields

- **`result`**: `Option<String>`

  The echoed `result` string (`"fail"`, `"failed"`, …), when present.

- **`reason`**: `Option<String>`

  The echoed free-text `reason`, e.g. `"mqtt message verify failed"` when LAN developer
  mode is off. `None` when absent or empty.

- **`err_code`**: `Option<u32>`

  Non-zero device error code.
  
  BambuStudio shows it through the same dialog as the `print_error` register
  (`DeviceManager.cpp`), so it decodes the same way — see
  [`decoded_error()`](command/index.md#commandrefusal).

- **`errno`**: `Option<i32>`

  Non-zero per-command code.
  
  For `ams_change_filament`, `-2` means the chamber and `-4` the AMS is too hot to load the
  filament without softening it; the echo's `soft_temp` field, when present, is the limit
  in °C (BambuStudio `DeviceManager.cpp`).

#### Implementations

- <span id="commandrefusal-signing-refusal"></span>`fn signing_refusal(&self) -> Option<SigningRefusal>` — [`SigningRefusal`](command/index.md#signingrefusal)

  Returns why the printer refused the command over its signature, or `None` for any other refusal.

  Decided by the [`err_code`](command/index.md#commandrefusal), unless the printer gave a
  [`reason`](command/index.md#commandrefusal) that isn't about verification: BambuStudio's H2D catalog
  (`hms_en_094.json`) gives the same code an unrelated filament-loading text. A P1S refuses
  an unsigned command with the code alone, and no reason or an empty one.

- <span id="commandrefusal-decoded-error"></span>`fn decoded_error(&self) -> Option<DecodedPrintError>` — [`DecodedPrintError`](../diagnostics/hms/index.md#decodedprinterror)

  Decodes [`err_code`](command/index.md#commandrefusal) into its `MMMM_CCCC` short code.

#### Trait Implementations

##### `impl Clone for CommandRefusal`

- <span id="commandrefusal-clone"></span>`fn clone(&self) -> CommandRefusal` — [`CommandRefusal`](command/index.md#commandrefusal)

##### `impl Debug for CommandRefusal`

- <span id="commandrefusal-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for CommandRefusal`

##### `impl PartialEq for CommandRefusal`

- <span id="commandrefusal-partialeq-eq"></span>`fn eq(&self, other: &CommandRefusal) -> bool` — [`CommandRefusal`](command/index.md#commandrefusal)

### `CommandResolution`

```rust
struct CommandResolution {
    pub handle: CommandHandle,
    pub outcome: CommandOutcome,
}
```

A command paired with its terminal outcome.

#### Fields

- **`handle`**: `CommandHandle`

  The command, as returned when it was published.

- **`outcome`**: `CommandOutcome`

  What became of it.

#### Trait Implementations

##### `impl Clone for CommandResolution`

- <span id="commandresolution-clone"></span>`fn clone(&self) -> CommandResolution` — [`CommandResolution`](command/index.md#commandresolution)

##### `impl Debug for CommandResolution`

- <span id="commandresolution-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for CommandResolution`

##### `impl PartialEq for CommandResolution`

- <span id="commandresolution-partialeq-eq"></span>`fn eq(&self, other: &CommandResolution) -> bool` — [`CommandResolution`](command/index.md#commandresolution)

### `ConnectAllOutcome`

```rust
struct ConnectAllOutcome {
    pub mqtt: Option<Result<super::ControlAccess, crate::error::Error>>,
    pub ftps: Option<Result<(), crate::error::Error>>,
    pub camera: Option<Result<(), crate::error::Error>>,
}
```

Per-channel outcome of [`PrinterClient::connect_all`](#printerclient), one field per connection channel.

Each field distinguishes three states, which is the whole reason this is a struct rather
than a plain `Result`:

- `None` — the channel was **not attempted**. Either it was already connected, it was
  never configured (no `.with_ftps()`/`.with_camera()`), or it cannot apply to this
  printer at all (the camera on an RTSPS model). Not an error, and not a failure to
  report to a user.
- `Some(Ok(..))` — connected, and the session is installed on the client. For MQTT it carries
  the [`ControlAccess`](#controlaccess), as [`connect_mqtt()`](#printerclient) returns it.
- `Some(Err(e))` — that channel's own error, including its own
  [`SocketError::TimedOut`](../io/index.md#socketerror) if it alone exceeded the connect timeout.

Every channel is reported independently and none of them short-circuits the others, so
partial success is a normal result rather than an edge case: a client whose MQTT session
came up and whose camera refused the connection has a usable MQTT session, and the
camera error is still visible instead of being swallowed or masking the success.

#### Fields

- **`mqtt`**: `Option<Result<super::ControlAccess, crate::error::Error>>`

  MQTT channel result — see the struct docs for what each state means.

- **`ftps`**: `Option<Result<(), crate::error::Error>>`

  FTPS channel result — see the struct docs for what each state means.

- **`camera`**: `Option<Result<(), crate::error::Error>>`

  Camera channel result — see the struct docs for what each state means.

#### Implementations

- <span id="connectalloutcome-errors"></span>`fn errors(&self) -> impl Iterator<Item = (Channel, &Error)>` — [`Channel`](#channel), [`Error`](../error/index.md#error)

  Every channel that was attempted and failed, with its error.

  A view over the per-channel fields for the "did everything I configured connect?"
  question; channels not attempted (`None`) aren't failures and don't appear.

- <span id="connectalloutcome-into-result"></span>`fn into_result(self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  `Ok(())` if no attempted channel failed, else the first failure in MQTT, FTPS, camera order.

  For callers that treat a partial connect as a failed one. The per-channel fields stay
  available for those that don't.

  **This drops the [`ControlAccess`](#controlaccess) in [`mqtt`](connect/index.md#connectalloutcome).** `connect_all()` counts it as
  delivered, so `poll_telemetry()` reports only later changes: read the field first if a
  read-only printer matters to you.

#### Trait Implementations

##### `impl Clone for ConnectAllOutcome`

- <span id="connectalloutcome-clone"></span>`fn clone(&self) -> ConnectAllOutcome` — [`ConnectAllOutcome`](#connectalloutcome)

##### `impl Debug for ConnectAllOutcome`

- <span id="connectalloutcome-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `DryingCycle<'a, MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>`

```rust
struct DryingCycle<'a, MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO> {
    // [REDACTED: Private Fields]
}
```

A drying cycle being configured, returned by [`PrinterClient::dry`](#printerclient).

Nothing is sent until [`send()`](drying/index.md#dryingcycle), which runs the same validation the command
always did — host capability, unit model, temperature and duration ranges — and publishes.

```rust,ignore
client
    .dry(0)
    .material(DryingMaterial::Petg, AmsUnitModel::Ams2Pro)
    .rotate_tray(true)
    .send()
    .await?;
```

#### Implementations

- <span id="dryingcycle-material"></span>`fn material(self, material: DryingMaterial, unit: AmsUnitModel) -> Self` — [`DryingMaterial`](../types/drying/index.md#dryingmaterial), [`AmsUnitModel`](../types/telemetry/ams/index.md#amsunitmodel)

  Uses the vendor's published parameters for `material` on `unit` for temperature,
  duration, cooling temperature and the filament name.

  These are defaults, resolved in [`send()`](drying/index.md#dryingcycle): an explicit
  [`temp()`](drying/index.md#dryingcycle), [`duration_hours()`](drying/index.md#dryingcycle),
  [`cooling_temp()`](drying/index.md#dryingcycle) or [`filament()`](drying/index.md#dryingcycle) wins regardless
  of call order. Calling this again replaces the material.

  The cooling temperature sent is the material's
  [`softening_temp`](../types/drying/index.md#dryingmaterial) on `unit`, which is what the wire field
  carries (see its doc). The original AMS, the AMS Lite and the external spool have no
  published parameters, so temperature and duration stay unset and [`send()`](drying/index.md#dryingcycle)
  rejects rather than publishing a guess. The AMS 3P has published values, for the optional
  `ht` module that dries its spools, but `send()` refuses the unit.

  `unit` must be the addressed unit's type: `send()` refuses a cycle where it isn't (see
  its errors).

- <span id="dryingcycle-printing"></span>`fn printing(self) -> Self`

  Reads the material's defaults from the lower while-printing column, which exists because
  the AMS sits in the print's thermal envelope.

  Affects only defaults from [`material()`](drying/index.md#dryingcycle), in either call order; explicit
  values are sent as set.

- <span id="dryingcycle-temp"></span>`fn temp(self, temp: u32) -> Self`

  Sets the drying temperature in °C, overriding any material default.

- <span id="dryingcycle-duration-hours"></span>`fn duration_hours(self, hours: u32) -> Self`

  Sets the cycle duration in whole hours, overriding any material default.

  [`send()`](drying/index.md#dryingcycle) refuses one outside [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`](../types/telemetry/ams/index.md#amsunitmodel).

- <span id="dryingcycle-filament"></span>`fn filament(self, filament: &str) -> Self`

  Sets the filament type string sent as the wire `dry_filament` field.

  Free-form by design — the wire field is arbitrary text and BambuStudio sends the tray's
  own `filament_type`. Use this for a material [`DryingMaterial`](../types/drying/index.md#dryingmaterial) does not name.

- <span id="dryingcycle-humidity"></span>`fn humidity(self, humidity: u32) -> Self`

  Sets the target humidity. `0`, the default, means "firmware default / no target".

- <span id="dryingcycle-rotate-tray"></span>`fn rotate_tray(self, rotate: bool) -> Self`

  Whether to rotate trays during the cycle. Defaults to `false`.

- <span id="dryingcycle-cooling-temp"></span>`fn cooling_temp(self, cooling_temp: u32) -> Self`

  Sets the cooling temperature sent with the command.

  Defaults to the [`material()`](drying/index.md#dryingcycle)'s softening temperature on its unit, else
  [`DEFAULT_COMMAND_COOLING_TEMP`](../types/drying/index.md#default-command-cooling-temp), BambuStudio's own fallback.

- <span id="dryingcycle-with-zone"></span>`fn with_zone(self, zone_id: u8) -> Self`

  Names the drying zone to start, for a unit that has several (the AMS 3H). Defaults to `0`.

  `0` is what BambuStudio sends for a unit without zones (`m_dry_zone_id.value_or(0)` in
  `AMSDryControl.cpp`). On an AMS 3H, [`send()`](drying/index.md#dryingcycle) checks the zone against
  the unit's reported `zone_info` and refuses one that does not exist or cannot dry (a zone
  dries only with exactly two slots). An AMS 3P runs the same zone check but is then refused
  with [`Error::ModelMismatch`](../error/index.md#error), because no temperature range is recorded for it. On any
  other unit the value is sent as set.

- <span id="dryingcycle-printer-model-unchecked"></span>`fn printer_model_unchecked(self) -> Self`

  Sends the cycle even when `supports_ams_remote_drying()` says that this printer ignores the command.

  Skips that check and no other: the AMS unit's own heater, its temperature range, its zones
  and [`material()`](drying/index.md#dryingcycle)'s unit are checked as usual.

  **Don't add this casually.** It is for finding out whether a refused printer dries after
  all (the X1C, #809). Such a printer answers `success` whether it dries or not, so watch the
  unit's [`dry_status`](../types/telemetry/ams/index.md#amsunit) and whether `dry_time` counts down, and be ready
  to call [`stop_drying`](#printerclient). `bambino-cli control <IP> <SERIAL> ams
  dry-test` does all of that.

- <span id="dryingcycle-block-reasons-unchecked"></span>`fn block_reasons_unchecked(self) -> Self`

  Sends the cycle even when the unit reports a reason it won't dry.

  Skips that check and no other. The firmware is expected to ignore such a start, so this is
  for testing that (`bambino-cli control <IP> <SERIAL> ams dry-test`), or for a cached reason
  known to be out of date. Check
  [`drying_start_result`](../types/telemetry/ams/index.md#amsunit) afterwards.

- <span id="dryingcycle-send"></span>`async fn send(self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Validates and publishes the cycle, returning the published command's [`CommandHandle`](command/index.md#commandhandle) [REF-AMS-DRYER].

  Every gate lives here — this is the only path that publishes `ams_filament_drying`, so it
  is the only place a future check has to be added.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when no temperature or duration was set. These deliberately
  have no default: silently picking one would start a real heating cycle the caller never
  asked for. Set them with [`material()`](drying/index.md#dryingcycle) or explicitly.

  [`Error::ModelMismatch`](../error/index.md#error) on a host where
  `supports_ams_remote_drying()` is `false` —
  the printer's own `fun2` bit 5 where it reported one, else the model's rule: never on
  A1/A1 Mini, P1P/P1S or X1/X1C, and below the minimum firmware on
  H2D/H2D Pro/H2S/H2C/H3C/P2S/P3C/X2D. Such
  firmware acks this command `result: success` and silently discards it rather than driving
  the AMS heater. [`printer_model_unchecked()`](drying/index.md#dryingcycle) skips this
  check only.

  [`Error::ModelMismatch`](../error/index.md#error) also when the addressed unit has no drying chamber — an
  external-spool sentinel (`254`/`255`), an AMS Lite on an A2L (`6`/`16`, an id only that
  heaterless unit takes), or a cached [`AmsUnitModel`](../types/telemetry/ams/index.md#amsunitmodel) whose
  [`supports_drying`](../types/telemetry/ams/index.md#amsunitmodel) is `false`.
  These are two independent gates on purpose, matching the pair BambuStudio writes out
  longhand at `Widgets/AMSControl.cpp`: the printer must act on the command *and* the
  attached box must have a heater.

  [`Error::InvalidArgument`](../error/index.md#error) for an `ams_id` outside the documented address space.

  [`Error::InvalidArgument`](../error/index.md#error) when [`material()`](drying/index.md#dryingcycle) named a unit other than the
  one addressed, even if every value was also set explicitly: the published parameters
  differ per unit, and one unit's can exceed another's heat-distortion temperature. The
  cached unit's type decides; where none is reported, only what `ams_id` rules out is
  refused (`0..=3` can't be an AMS-HT or a rack unit, `128..=135` is only an AMS-HT).

  On an AMS 3H or AMS 3P, whose type alone does not settle drying, the cached unit decides:
  [`Error::ModelMismatch`](../error/index.md#error) when its `zone_info` has not been reported yet (this includes an
  unobserved unit `32` or `33`), or when the [`with_zone()`](drying/index.md#dryingcycle) zone cannot dry;
  [`Error::InvalidArgument`](../error/index.md#error) when no reported zone has that id. An AMS 3H then has its
  temperature checked against `45..=85` (`AMS_DRY_TEMP_MIN..=AMS_3H_DRY_TEMP_MAX`). An AMS 3P
  has no recorded range, so once the zone check passes it is refused with
  [`Error::ModelMismatch`](../error/index.md#error) rather than sent an unbounded heater target.

  [`Error::InvalidArgument`](../error/index.md#error) when the temperature falls outside the unit's
  [`dry_temp_range`](../types/telemetry/ams/index.md#amsunitmodel). **Both bounds are rejected, not
  clamped**: BambuStudio refuses a temperature below the floor exactly as it refuses one
  above the ceiling (`AMSDryControl.cpp`), and silently rewriting a caller's value
  would start a heating cycle they did not ask for.

  [`Error::InvalidArgument`](../error/index.md#error) when the duration falls outside
  [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`](../types/telemetry/ams/index.md#amsunitmodel), rejected rather than clamped for the same
  reason.

  [`Error::DryingBlocked`](../error/index.md#error) when the cached unit, or on an AMS 3H the zone being started,
  reports a reason it won't dry ([`dry_block_reasons`](../types/telemetry/ams/index.md#amsunit)): the
  firmware ignores such a start without saying so. It is checked last, so a permanent refusal
  is reported before one that may clear. An empty list, or none (P1 firmware sends none), lets
  the start through. **A cached reason stays until the printer sends a new list**, so one that
  has cleared keeps refusing until then; ask for a full report with
  [`request_pushall()`](#printerclient) if that seems to be the case.
  [`block_reasons_unchecked()`](drying/index.md#dryingcycle) skips this check only.

  A returned handle, and the printer's `success`, still don't show that the unit dries. Check
  [`AmsUnit::drying_start_result`](../types/telemetry/ams/index.md#amsunit) on the reports that follow.

  The unit-model gate reads the **cached** AMS snapshot, so a unit this client has never
  observed passes through — the rule [`skip_objects`](#printerclient)
  established, and for the same reason: an idle printer's incremental pushes frequently
  carry no `ams` block at all, and refusing there would break a caller that connects and
  commands without polling. Call [`poll_telemetry()`](#printerclient) first
  to arm it. When the unit is unobserved the temperature range falls back to the
  `ams_id`-derived ceiling, the best guess the address alone supports.

  A temperature above the filament's heat-distortion temperature on the addressed unit
  ([`DryingMaterial::heat_distortion_temp`](../types/drying/index.md#dryingmaterial), for a filament string
  [`DryingMaterial::from_filament_type`](../types/drying/index.md#dryingmaterial) recognizes) is sent as asked but logged with
  `log::warn!`. BambuStudio refuses such a cycle on a loaded tray; here an explicit
  [`temp()`](drying/index.md#dryingcycle) is the caller's call. [`material()`](drying/index.md#dryingcycle) never picks
  one for the unit it names, and a unit other than the addressed one is refused as above.

#### Trait Implementations

### `FileTunnelView<'a, CameraRawIO, CameraTls, CameraFactory, Timer>`

```rust
struct FileTunnelView<'a, CameraRawIO, CameraTls, CameraFactory, Timer>
where
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
    Timer: TimerProvider {
    // [REDACTED: Private Fields]
}
```

`PrinterClient`'s port-6000 file tunnel, borrowed apart from its other channels.

Holds the tunnel slot, the state the tunnel writes, the read-only settings, the port-6000
connector and the timer. It borrows nothing else, so it can run beside another channel of
the same client; get one with [`PrinterClient::channels`](#printerclient). `PrinterClient`'s tunnel methods
run through it.

**The gate is checked when the view is made.**
[`Capabilities::file_tunnel_support`](capabilities/index.md#capabilities) is copied in
then, because the view never reads the telemetry cache. A printer that reports `fun` bit 31
clear while the view is alive is still dialed by it; before the first report the client
dials anyway, as [`file_tunnel`](../file_tunnel/index.md) documents.

[`file_tunnel()`](file_tunnel/index.md#filetunnelview) hands out the [`FileTunnel`](../file_tunnel/client/index.md#filetunnel) operations, as
[`file_tunnel`](../file_tunnel/index.md) does, rather than the view repeating each one: the session
poisons itself after a failure that may have left it unusable, or an operation dropped
part-way (a losing `select!` branch), and the next `file_tunnel()` redials it.

#### Implementations

- <span id="filetunnelview-connect"></span>`async fn connect(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Same as [`PrinterClient::connect_file_tunnel`](#printerclient).

- <span id="filetunnelview-is-connected"></span>`fn is_connected(&self) -> bool`

  Same as [`PrinterClient::is_file_tunnel_connected`](#printerclient).

- <span id="filetunnelview-disconnect"></span>`async fn disconnect(&mut self)`

  Same as [`PrinterClient::disconnect_file_tunnel`](#printerclient).

- <span id="filetunnelview-file-tunnel"></span>`async fn file_tunnel(&mut self) -> Result<FileTunnel<'_, <CameraTls as >::Stream, Timer>, Error>` — [`FileTunnel`](../file_tunnel/client/index.md#filetunnel), [`TlsConnector`](../io/index.md#tlsconnector), [`Error`](../error/index.md#error)

  Same as [`file_tunnel`](../file_tunnel/index.md): the file tunnel's operations, connecting first if needed.

  The handle borrows this view for one use. A session poisoned by a failure or a dropped
  operation is disconnected and redialed here rather than handed back.

#### Trait Implementations

### `FolderListing`

```rust
struct FolderListing {
    pub entries: Vec<FolderEntry>,
}
```

The entries [`PrinterClient::list_folder`](#printerclient) found in one directory.

An empty `entries` means the directory is empty.

#### Fields

- **`entries`**: `Vec<FolderEntry>`

  The folders and files of the directory, in the order the printer listed them.

#### Trait Implementations

##### `impl Clone for FolderListing`

- <span id="folderlisting-clone"></span>`fn clone(&self) -> FolderListing` — [`FolderListing`](#folderlisting)

##### `impl Debug for FolderListing`

- <span id="folderlisting-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FolderListing`

##### `impl PartialEq for FolderListing`

- <span id="folderlisting-partialeq-eq"></span>`fn eq(&self, other: &FolderListing) -> bool` — [`FolderListing`](#folderlisting)

### `FtpsFolder`

```rust
struct FtpsFolder {
    pub name: String,
    pub path: String,
    pub modified: FileTime,
}
```

A folder in an FTPS listing from [`PrinterClient::list_folder`](#printerclient).

Pass its [`path`](files/index.md#ftpsfolder) back to [`PrinterClient::list_folder`](#printerclient) to open it.

#### Fields

- **`name`**: `String`

  The folder name, without its parent directory.

- **`path`**: `String`

  The folder's full card path, such as `/cache/sub`.

- **`modified`**: `FileTime`

  Modification time, rebuilt like a file's from [`PrinterClient::list_folder`](#printerclient)'s clock reference.

#### Trait Implementations

##### `impl Clone for FtpsFolder`

- <span id="ftpsfolder-clone"></span>`fn clone(&self) -> FtpsFolder` — [`FtpsFolder`](#ftpsfolder)

##### `impl Debug for FtpsFolder`

- <span id="ftpsfolder-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FtpsFolder`

##### `impl PartialEq for FtpsFolder`

- <span id="ftpsfolder-partialeq-eq"></span>`fn eq(&self, other: &FtpsFolder) -> bool` — [`FtpsFolder`](#ftpsfolder)

### `PlateImages<'b>`

```rust
struct PlateImages<'b> {
    pub plate: Option<u32>,
    pub from_file: bool,
    pub plate_image: Option<&'b [u8]>,
    pub small_image: Option<&'b [u8]>,
    pub pick_image: Option<&'b [u8]>,
    pub gcode_plates: Option<Vec<u32>>,
}
```

A plate's images from the front of a print file's `.3mf`, from [`PrinterClient::read_plate_images`](#printerclient), borrowed from the caller's buffer.

#### Fields

- **`plate`**: `Option<u32>`

  The 1-based plate read, or `None` when none could be told, and then every image is `None`.

- **`from_file`**: `bool`

  `true` when `plate` came from the file's own G-code list rather than the argument.

- **`plate_image`**: `Option<&'b [u8]>`

  `Metadata/plate_<N>.png`, or `None` when the file has none for this plate.

- **`small_image`**: `Option<&'b [u8]>`

  `Metadata/plate_<N>_small.png`, the 128×128 thumbnail a file browser shows, or `None`
  when the file has none for this plate.

- **`pick_image`**: `Option<&'b [u8]>`

  `Metadata/pick_<N>.png`, or `None` when the file has none for this plate. Decode its
  pixels with [`pick_identify_id`](../ftps/project/index.md#pick-identify-id).

- **`gcode_plates`**: `Option<Vec<u32>>`

  The plates the file holds G-code for, in archive order, or `None` when the call didn't
  read the list (it was given a plate, or the file isn't a `.3mf`).
  
  `Some` on every call made with `plate: None`, including when the list holds no plate or
  several and so `plate` and the images are `None`. A print-start screen can call
  [`read_plate_images(file, None)`](#printerclient) once: one plate
  gives its images, several give this list to offer, and a second call with `Some(n)`
  reads that plate's images.

#### Trait Implementations

##### `impl Debug for PlateImages<'b>`

- <span id="plateimages-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `PrinterClockReading`

```rust
struct PrinterClockReading {
    pub at: crate::ftps::FtpTimestamp,
    pub read_at_ms: u64,
}
```

The printer's clock as the listing probe read it, to keep past its FTPS session and supply again.

Get one from [`PrinterClient::printer_clock_reading`](#printerclient) after a listing ran the probe
([`with_printer_clock_probe`](#printerclient)), and hand it back with
[`PrinterClient::set_printer_clock_reading`](#printerclient) so later FTPS sessions list without probing, and
without writing to the card.

**Valid only until the printer's next reboot.** The printer's clock restarts from a fixed
base on every boot, so after one a kept reading puts files in the wrong year, with no sign
of it. bambino doesn't detect a reboot: clear the reading when you see one, by whatever
signal you have (an MQTT reconnect is one).

It is the printer's clock, not real time: in LAN mode it runs months behind (see
[`CurrentDateTime`](../ftps/parser/index.md#currentdatetime)).

**Only for the client that read it.** `read_at_ms` is on that client's timer, whose epoch is
its own: `TokioTimer`'s starts when it is built, so a reading handed to another client is
advanced by the wrong amount. Giving the client a new timer
([`with_timer`](#printerclient)) drops a supplied reading and an open session's
probed one for the same reason.
New FTPS connectors and sessions keep it.

#### Fields

- **`at`**: `crate::ftps::FtpTimestamp`

  The printer's date and time when it was read, to the second.

- **`read_at_ms`**: `u64`

  The client's timer ([`TimerProvider::now_millis`](../io/index.md#timerprovider)) when `at` was read.

#### Trait Implementations

##### `impl Clone for PrinterClockReading`

- <span id="printerclockreading-clone"></span>`fn clone(&self) -> PrinterClockReading` — [`PrinterClockReading`](#printerclockreading)

##### `impl Copy for PrinterClockReading`

##### `impl Debug for PrinterClockReading`

- <span id="printerclockreading-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PrinterClockReading`

##### `impl PartialEq for PrinterClockReading`

- <span id="printerclockreading-partialeq-eq"></span>`fn eq(&self, other: &PrinterClockReading) -> bool` — [`PrinterClockReading`](#printerclockreading)

### `PrinterFile`

```rust
struct PrinterFile {
    pub name: String,
    pub size: u64,
    pub modified: FileTime,
    pub storage: StorageKind,
    pub sliced_for: Option<String>,
    // [REDACTED: Private Fields]
}
```

One file from [`PrinterClient::list_folder`](#printerclient), [`PrinterClient::list_folder_each`](#printerclient), [`PrinterClient::tunnel_list_files`](#printerclient), [`PrinterClient::tunnel_list_files_each`](#printerclient), [`PrinterClient::job_file`](#printerclient) or [`PrinterClient::upload_file`](#printerclient).

It carries no kind: the file's name and folder say what it is, and a caller of
[`PrinterClient::tunnel_list_files`](#printerclient) already knows the kind it asked for.

Pass it back to [`PrinterClient::download_file`](#printerclient), [`PrinterClient::delete_file`](#printerclient),
[`PrinterClient::read_thumbnail`](#printerclient) or [`PrinterClient::read_plate_images`](#printerclient). It can't be built
by hand: it carries the service and address it was listed from, which aren't
public, so a file is always reached the way it was found.

#### Fields

- **`name`**: `String`

  The file name, without its directory.

- **`size`**: `u64`

  Size in bytes.

- **`modified`**: `FileTime`

  Modification time.

- **`storage`**: `StorageKind`

  Where the file is stored.

- **`sliced_for`**: `Option<String>`

  The printer type id the file was sliced for, as [`PrinterClient::upload_file`](#printerclient) read it from
  the file it sent; `None` from a listing, which doesn't read the file, and for an upload
  whose file records none.
  
  Pass it to [`PrintJobConfig::sliced_for`](../mqtt/index.md) so
  [`PrinterClient::start_print`](#printerclient) checks it.

#### Implementations

- <span id="printerfile-path"></span>`fn path(&self) -> &str`

  The service's own path for the file, which tells apart two listed files with the same name.

  Over FTPS it is the full card path, such as `/cache/job.3mf`. Over the file tunnel it is
  the `path` the printer listed (`/media/usb0/...`, `/userdata/model/...`), or the file's
  name when the printer gave none. It is for display and comparison; pass the `PrinterFile`
  itself back to reach the file, or to [`PrintJobConfig::for_file`](../mqtt/index.md) to print it.

#### Trait Implementations

##### `impl Clone for PrinterFile`

- <span id="printerfile-clone"></span>`fn clone(&self) -> PrinterFile` — [`PrinterFile`](#printerfile)

##### `impl Debug for PrinterFile`

- <span id="printerfile-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PrinterFile`

##### `impl PartialEq for PrinterFile`

- <span id="printerfile-partialeq-eq"></span>`fn eq(&self, other: &PrinterFile) -> bool` — [`PrinterFile`](#printerfile)

### `UploadStorages`

```rust
struct UploadStorages {
    pub external: Option<crate::types::SdcardState>,
    pub internal: bool,
}
```

The storages [`PrinterClient::upload_storages`](#printerclient) found, for offering a printer's upload targets.

Neither field names the medium: bambino can't tell a card from a USB stick (see
[`StorageKind`](#storagekind)).

#### Fields

- **`external`**: `Option<crate::types::SdcardState>`

  External storage's state, as `crate::client::Telemetry::sdcard_status` reports it; `None` until telemetry has carried it.
  
  An H2S has reported `sdcard: true` for its eMMC, so where [`internal`](files/index.md#uploadstorages)
  is `true` this may describe internal storage instead.

- **`internal`**: `bool`

  Whether the printer has internal storage: the file tunnel's storage list holds `emmc`.
  
  `false`, with nothing asked, on a printer that doesn't serve the file tunnel.

#### Implementations

- <span id="uploadstorages-from-storage-list"></span>`fn from_storage_list(external: Option<SdcardState>, storage_list: &[String]) -> Self` — [`SdcardState`](../types/telemetry/report/index.md#sdcardstate)

  Combines external storage's state with the file tunnel's storage list, as [`PrinterClient::upload_storages`](#printerclient) does.

  For a consumer that read the list itself, through
  [`FileTunnelView::file_tunnel`](file_tunnel/index.md#filetunnelview) and
  [`FileTunnel::media_ability`](../file_tunnel/index.md) beside other work,
  and the external state from `crate::client::Telemetry::sdcard_status`. Internal storage is present
  when `storage_list` holds `emmc`. Pass an empty list for a printer that doesn't serve the
  tunnel.

- <span id="uploadstorages-accepts"></span>`fn accepts(&self, storage: StorageKind) -> bool` — [`StorageKind`](#storagekind)

  Whether [`PrinterClient::upload_file`](#printerclient) can send to `storage` now, by BambuStudio's test.

  External storage must read [`SdcardState::Normal`]: BambuStudio's LAN `SendJob` sends to
  it only when `has_sdcard`, which is `HAS_SDCARD_NORMAL`, and otherwise stops with
  "Storage needs to be inserted". Its send dialog is looser, greying out the External
  target only for `NO_SDCARD`. Internal storage must be [`internal`](files/index.md#uploadstorages).

#### Trait Implementations

##### `impl Clone for UploadStorages`

- <span id="uploadstorages-clone"></span>`fn clone(&self) -> UploadStorages` — [`UploadStorages`](#uploadstorages)

##### `impl Copy for UploadStorages`

##### `impl Debug for UploadStorages`

- <span id="uploadstorages-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for UploadStorages`

##### `impl PartialEq for UploadStorages`

- <span id="uploadstorages-partialeq-eq"></span>`fn eq(&self, other: &UploadStorages) -> bool` — [`UploadStorages`](#uploadstorages)

### `JobImages<'b>`

```rust
struct JobImages<'b> {
    pub plate: Option<JobPlate>,
    pub file: Option<super::files::PrinterFile>,
    pub plate_image: Option<&'b [u8]>,
    pub small_image: Option<&'b [u8]>,
    pub pick_image: Option<&'b [u8]>,
}
```

A running job's plate and its images, from [`PrinterClient::read_running_job_images`](#printerclient).

#### Fields

- **`plate`**: `Option<JobPlate>`

  The plate the images belong to; `None` when no source could tell, and then every image
  is `None` too.

- **`file`**: `Option<super::files::PrinterFile>`

  The job's file the images were read from on the file route; `None` on the by-name file
  tunnel route, which reads the running job's members without learning its file, and when
  no file was found.

- **`plate_image`**: `Option<&'b [u8]>`

  `Metadata/plate_<N>.png`, or `None` when the file has none for this plate.

- **`small_image`**: `Option<&'b [u8]>`

  `Metadata/plate_<N>_small.png`, the 128×128 thumbnail, or `None` when the file has none
  for this plate.

- **`pick_image`**: `Option<&'b [u8]>`

  `Metadata/pick_<N>.png`, or `None` when the file has none for this plate. Decode its
  pixels with [`pick_identify_id`](../ftps/project/index.md#pick-identify-id).

#### Trait Implementations

##### `impl Debug for JobImages<'b>`

- <span id="jobimages-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `JobPlate`

```rust
struct JobPlate {
    pub plate: u32,
    pub source: PlateSource,
}
```

A running job's plate number and the source that gave it.

#### Fields

- **`plate`**: `u32`

  The 1-based plate number, as the `.3mf`'s `Metadata/plate_<N>.png` names it.

- **`source`**: `PlateSource`

  Which link of the chain answered.

#### Trait Implementations

##### `impl Clone for JobPlate`

- <span id="jobplate-clone"></span>`fn clone(&self) -> JobPlate` — [`JobPlate`](#jobplate)

##### `impl Copy for JobPlate`

##### `impl Debug for JobPlate`

- <span id="jobplate-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for JobPlate`

##### `impl PartialEq for JobPlate`

- <span id="jobplate-partialeq-eq"></span>`fn eq(&self, other: &JobPlate) -> bool` — [`JobPlate`](#jobplate)

### `MqttView<'a, MqttRawIO, MqttTls, MqttFactory, Timer>`

```rust
struct MqttView<'a, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider {
    // [REDACTED: Private Fields]
}
```

`PrinterClient`'s MQTT session, borrowed apart from its other channels.

Holds the MQTT slot, the state the session writes (sequence ids, command tracking, the
telemetry cache), the read-only settings, the MQTT connector and the timer. It borrows
nothing else, so it can run beside another channel of the same client. `PrinterClient`'s
MQTT methods run through it, so each is implemented once.

While a view is alive the client is borrowed, but the telemetry cache stays readable
through [`telemetry()`](mqtt_view/index.md#mqttview), for instance
[`print_status()`](telemetry/index.md#telemetry).

[`poll_telemetry()`](mqtt_view/index.md#mqttview) is safe to cancel, so a wait is built from it with
the executor's own timeout or `select!`, which also keeps a stop one branch away. A command's
send is not: a publish cancelled part-way poisons the session, and the command may not have
gone out. Await [`stop_print()`](mqtt_view/index.md#mqttview) and the other commands in full, and put a
timeout on waiting for the outcome ([`await_ack()`](mqtt_view/index.md#mqttview)) instead.

#### Implementations

- <span id="supermqttview-connect"></span>`async fn connect(&mut self) -> Result<ControlAccess, Error>` — [`ControlAccess`](#controlaccess), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::connect_mqtt`](#printerclient).

- <span id="supermqttview-stop-drying"></span>`async fn stop_drying(&mut self, ams_id: u8) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::stop_drying`](#printerclient).

- <span id="mqttview-telemetry"></span>`fn telemetry(&self) -> Telemetry<'_>` — [`Telemetry`](#telemetry)

  Returns a read-only [`Telemetry`](#telemetry) handle over the cache this view writes.

  A snapshot, as [`PrinterClient::telemetry()`](#printerclient) returns: reports carry only changed fields,
  so merged state such as [`sdcard_status()`](telemetry/index.md#telemetry) comes from here.

- <span id="supermqttview-pause-print"></span>`async fn pause_print(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::pause_print`](#printerclient).

- <span id="supermqttview-resume-print"></span>`async fn resume_print(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::resume_print`](#printerclient).

- <span id="supermqttview-stop-print"></span>`async fn stop_print(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::stop_print`](#printerclient).

- <span id="supermqttview-cancel-calibration"></span>`async fn cancel_calibration(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::cancel_calibration`](#printerclient).

- <span id="supermqttview-ignore-error-and-resume"></span>`async fn ignore_error_and_resume(&mut self, error_code: impl Into<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::ignore_error_and_resume`](#printerclient).

- <span id="supermqttview-resume-print-after-error"></span>`async fn resume_print_after_error(&mut self, error_code: impl Into<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::resume_print_after_error`](#printerclient).

- <span id="supermqttview-stop-print-after-error"></span>`async fn stop_print_after_error(&mut self, error_code: impl Into<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::stop_print_after_error`](#printerclient).

- <span id="supermqttview-poll-telemetry"></span>`async fn poll_telemetry(&mut self) -> Result<TelemetryEvent, Error>` — [`TelemetryEvent`](types/index.md#telemetryevent), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::poll_telemetry`](#printerclient).

- <span id="supermqttview-await-ack"></span>`async fn await_ack(&mut self, handle: &CommandHandle) -> Result<CommandOutcome, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`CommandOutcome`](command/index.md#commandoutcome), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::await_ack`](#printerclient).

- <span id="supermqttview-poll-raw"></span>`async fn poll_raw(&mut self) -> Result<MqttMessage, Error>` — [`MqttMessage`](../mqtt/client/index.md#mqttmessage), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::poll_raw`](#printerclient).

- <span id="mqttview-request-pushall"></span>`async fn request_pushall(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Same as [`PrinterClient::request_pushall`](#printerclient).

- <span id="mqttview-keepalive-tick"></span>`async fn keepalive_tick(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Same as [`PrinterClient::keepalive_tick`](#printerclient).

#### Trait Implementations

### `PrintStarted`

```rust
struct PrintStarted {
    pub handle: super::CommandHandle,
    pub findings: Vec<crate::ams::MappingFinding>,
}
```

What [`PrinterClient::start_print`](#printerclient) returns: the published command and what the material check found.

#### Fields

- **`handle`**: `super::CommandHandle`

  The published start command.

- **`findings`**: `Vec<crate::ams::MappingFinding>`

  The non-blocking findings of the material check.
  
  Empty unless the config called
  [`require_matching_materials`](../mqtt/commands/print_job/index.md#printjobconfig); the blocking
  ones refused the job instead.

#### Trait Implementations

##### `impl Debug for PrintStarted`

- <span id="printstarted-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `FtpsView<'a, FtpsRawIO, FtpsTls, FtpsFactory, Timer>`

```rust
struct FtpsView<'a, FtpsRawIO, FtpsTls, FtpsFactory, Timer>
where
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    Timer: TimerProvider {
    // [REDACTED: Private Fields]
}
```

`PrinterClient`'s FTPS session, borrowed apart from its other channels.

Holds the FTPS slot, the FTPS connector and data-channel factory, the read-only settings and
the timer. It borrows nothing else, so it can run beside another channel of the same client,
for example a transfer while [`MqttView::poll_telemetry`](mqtt_view/index.md#mqttview)
reads and a stop stays one `select!` branch away; get one with [`PrinterClient::channels`](#printerclient).
`PrinterClient`'s FTPS connect and disconnect run through it.

[`ftps()`](storage/index.md#ftpsview) hands out the [`Ftps`](../ftps/client/index.md#ftps) operations, as [`ftps`](../ftps/index.md#ftps) does,
rather than the view repeating each one: the session poisons itself after a failure that may
have left it unusable, or an operation dropped part-way (a losing `select!` branch), and the
next `ftps()` redials it. The listings that rebuild a file's
year or overlay the tunnel's times, [`PrinterClient::list_folder`](#printerclient) and its kin, stay on
`PrinterClient`, since they read the printer clock or the tunnel.

#### Implementations

- <span id="ftpsview-connect"></span>`async fn connect(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Same as [`PrinterClient::connect_ftps`](#printerclient).

- <span id="ftpsview-is-connected"></span>`fn is_connected(&self) -> bool`

  Same as [`PrinterClient::is_ftps_connected`](#printerclient).

- <span id="ftpsview-disconnect"></span>`async fn disconnect(&mut self)`

  Same as [`PrinterClient::disconnect_ftps`](#printerclient).

- <span id="ftpsview-ftps"></span>`async fn ftps(&mut self) -> Result<Ftps<'_, FtpsRawIO, FtpsTls, FtpsFactory, Timer>, Error>` — [`Ftps`](../ftps/client/index.md#ftps), [`Error`](../error/index.md#error)

  Same as [`ftps`](../ftps/index.md#ftps): the FTPS operations, connecting first if needed.

  The handle borrows this view for one use. A session poisoned by a transport failure or a
  dropped operation is disconnected and redialed here rather than handed back.

#### Trait Implementations

### `Telemetry<'a>`

```rust
struct Telemetry<'a> {
    // [REDACTED: Private Fields]
}
```

A read-only snapshot of the telemetry cache, with the model's quirks.

Obtain it from [`PrinterClient::telemetry()`](#printerclient) or, while the client is split by
[`channels()`](#printerclient), from [`MqttView::telemetry()`](mqtt_view/index.md#mqttview). Reports carry only
changed fields, so merged state such as [`sdcard_status()`](telemetry/index.md#telemetry) comes from
here rather than from the last report. The handle is `Copy`, and the references its getters
return outlive it.

#### Implementations

- <span id="supertelemetry-supports-ams-remote-drying"></span>`fn supports_ams_remote_drying(&self) -> bool`

  Whether this printer supports remote AMS drying — the printer-side half of the gate.

  Supplies this client's [`quirk_context()`](telemetry/index.md#telemetry) to
  [`ModelQuirks::ams_remote_drying_support`](../quirks/index.md#modelquirks),
  which resolves the printer's own reported answer against the model's rules. This is the
  call to gate a UI on: it is the identical value a drying cycle's
  `send()` checks, so a control offered on the strength
  of it cannot then be refused.

  Shorthand for
  `capabilities().supports_ams_remote_drying()`;
  see there for how the answer is resolved and what has to be polled first.

- <span id="supertelemetry-load-extruder-requirement"></span>`fn load_extruder_requirement(&self) -> LoadExtruderRequirement` — [`LoadExtruderRequirement`](../ams/index.md#loadextruderrequirement)

  Returns what a filament load's `extruder_id` must be, from the cached Filament Track Switch and AMS state.

  One answer covers every load address, external spools included, since BambuStudio asks
  for a hotend on every load once a switch is installed. Unloads need no `extruder_id`.
  [`change_filament`](#printerclient) applies this before publishing a load. It is
  read from `print.aux` bit 29 ([`filament_switch_installed`](telemetry/index.md#telemetry))
  and each unit's inlet binding ([`AmsUnit::filament_switch_inlet`](../types/telemetry/index.md)),
  so poll telemetry first. Before either has been seen, the answer is
  [`Unknown`](../ams/fila_switch/index.md#loadextruderrequirement).

  **Unverified on hardware here.** The `aux` bit and the readiness rule follow
  BambuStudio's `DevFilaSwitch` (`DevFilaSwitch.cpp`); bambuddy's load path agrees and
  was tested on an H2C, though it detects the switch from `device.fila_switch` instead.

- <span id="supertelemetry-ams-unit-model"></span>`fn ams_unit_model(&self, ams_id: u8) -> Option<AmsUnitModel>` — [`AmsUnitModel`](../types/telemetry/ams/index.md#amsunitmodel)

  Looks up the cached [`AmsUnitModel`](../types/telemetry/ams/index.md#amsunitmodel) for the unit at `ams_id`, if one has been observed.

  `None` covers three distinct cases that all mean the same thing to a caller — no AMS
  snapshot has arrived yet, no unit answers to this address, or the unit reports a type
  newer than this crate knows — and all three read as "don't assume a capability".

  Matches on the unit's own `id`, which is already normalized on deserialize (the A2L's AMS
  Lite reports physical `16` and is stored as `6`), so a caller-supplied physical `16` is
  normalized the same way before comparing.

- <span id="supertelemetry-filament-tab-auto-read-rfid"></span>`fn filament_tab_auto_read_rfid(&self) -> Option<bool>`

  The AMS "filament tab auto read RFID" option's current value, from `print.cfg` bit 54.

  `None` until a `cfg` has been seen (printers without `cfg` never report it). This is the
  option's state, not whether a unit supports it; see
  [`ams_supports_filament_tab_auto_read_rfid`](telemetry/index.md#telemetry).

- <span id="supertelemetry-ams-supports-filament-tab-auto-read-rfid"></span>`fn ams_supports_filament_tab_auto_read_rfid(&self) -> Option<bool>`

  Whether any reported AMS unit supports the filament-tab auto-read RFID option.

  `None` until AMS telemetry has been seen; `Some(false)` when units were seen and none has
  `info` bit 32. BambuStudio's `DevAmsSystemSetting::SupportsFilamentTabAutoReadRfid`
  (`DevFilaAmsSetting.cpp`) is the same any-unit test.

- <span id="supertelemetry-filament-weight-edit-support"></span>`fn filament_weight_edit_support(&self, rfid_spool: bool) -> Support` — [`Support`](../quirks/index.md#support)

  Whether the printer lets this tray's weight be edited, as BambuStudio decides it.

  BambuStudio's `AMSMaterialsSetting::can_edit_filament_weight` needs
  `support_filament_remain_edit`, and for a Bambu RFID spool (`rfid_spool`, a non-zero
  `tag_uid`) also `support_filament_remain_edit_rfid`. Both come from BambuStudio's printer
  profile, so the answer is normally the model rule
  ([`ModelQuirks::supports_filament_weight_edit`](../quirks/index.md#modelquirks)),
  as [`Support::Inferred`](../quirks/index.md#support), and needs no telemetry. A flag the printer did send overrides
  the rule, as in BambuStudio, and is [`Support::Reported`](../quirks/index.md#support). This is the check
  [`set_filament_weight`](#printerclient) applies.

- <span id="supertelemetry-job-plate"></span>`fn job_plate(&self) -> Option<JobPlate>` — [`JobPlate`](#jobplate)

  Returns the running job's plate from the sources that need no file read, or `None` when none of them knows it.

  Reads cached telemetry only. `None` is common on P1/A1 for a print started before this
  client connected; [`read_running_job_images`](#printerclient) then falls
  back to the job's file. See the module doc for the chain.

- <span id="supertelemetry-is-axis-homed"></span>`fn is_axis_homed(&self, axis: Axis) -> Option<bool>` — [`Axis`](../quirks/index.md#axis)

  Returns whether `axis` was homed as of the last-observed `home_flag` telemetry.

  `None` means no telemetry carrying `home_flag` has been observed **on the current MQTT
  connection** (via [`poll_telemetry()`](#printerclient)) — not "unhomed". A
  disconnect/reconnect resets this to `None` until the printer reports again; the two
  cases are deliberately not distinguished, since a caller must handle `None` either way.
  Advisory only: the firmware does not reject motion on unhomed axes [REF-MOTO-HOME].

- <span id="supertelemetry-is-all-axes-homed"></span>`fn is_all_axes_homed(&self) -> Option<bool>`

  Returns whether X, Y, and Z were all homed as of the last-observed `home_flag` telemetry.

  `None` means no telemetry carrying `home_flag` has been observed on the current MQTT
  connection — see [`is_axis_homed()`](telemetry/index.md#telemetry).

- <span id="supertelemetry-extruding-nozzle-temperature"></span>`fn extruding_nozzle_temperature(&self) -> Option<u16>`

  Returns the last-known actual temperature of the nozzle a manual extrusion would feed.

  That is the active extruder's (`device.extruder.state`, as BambuStudio's
  `GetCurrentExtder()`), or nozzle 0 when the printer reports no extruder state. `None`
  when no temperature has been seen, when a dual-nozzle model has reported only the flat
  fields, whose per-nozzle routing is not reliable enough to gate on, when the reported
  extruder entries give none for the active one, or when the flat `nozzle_temper` it would
  use was sent unreadable. Another extruder's temperature never stands in. With one
  extruder and no hotend rack, a `nozzle_temper` newer than the entry's `temp` is used
  instead of it. A rack printer's flat `nozzle_temper` is never used: it can be a parked
  hotend's. No extruder is active while they switch;
  [`extrude()`](#printerclient) refuses that before asking.

  `extrude()` refuses when this is below 170 °C. `None` here doesn't always make it refuse:
  in some cases, such as before any temperature has been reported, it sends with a warning.
  Check for `None` first if a cold extrusion must not go out.

  On a P3C or H3C this can be the parked hotend's temperature for a while after a swap.
  `extrude()` therefore also judges the mounted hotend's own entry in `device.nozzle.info`
  there, which this doesn't return: it can refuse although this is 170 °C or more.

- <span id="supertelemetry-prompt-sound-enabled"></span>`fn prompt_sound_enabled(&self) -> Option<bool>`

  Whether prompt sounds are on, as last reported (`print.cfg` bit 22, else `home_flag` bit 17).

  `None` before any telemetry carrying the setting. See the module docs for the settle
  window after a change.

- <span id="supertelemetry-auto-recovery-enabled"></span>`fn auto_recovery_enabled(&self) -> Option<bool>`

  Whether step-loss auto-recovery is on, as last reported (`print.cfg` bit 16, else `home_flag` bit 4).

- <span id="supertelemetry-filament-backup-enabled"></span>`fn filament_backup_enabled(&self) -> Option<bool>`

  Whether AMS Filament Backup is on, as last reported (`print.cfg` bit 18, else `home_flag` bit 10).

- <span id="supertelemetry-filament-tangle-detect-enabled"></span>`fn filament_tangle_detect_enabled(&self) -> Option<bool>`

  Whether filament tangle detection is on, as last reported (`print.cfg` bit 23, else `home_flag` bit 20).

- <span id="supertelemetry-nozzle-blob-detect-enabled"></span>`fn nozzle_blob_detect_enabled(&self) -> Option<bool>`

  Whether on/off nozzle blob detection is on, as last reported (`print.cfg` bit 24, else `home_flag` bit 24).

- <span id="supertelemetry-air-print-detect-enabled"></span>`fn air_print_detect_enabled(&self) -> Option<bool>`

  Whether non-visual air-printing detection is on, as last reported (`home_flag` bit 28).

- <span id="supertelemetry-non-visual-air-print-detect-enabled"></span>`fn non_visual_air_print_detect_enabled(&self) -> Option<bool>`

  Whether the second non-visual air-printing detection is on, as last reported (`print.cfg` bit 41).

  Not [`air_print_detect_enabled()`](telemetry/index.md#telemetry). `None` before any
  `cfg`, always on P1 and A1 (which send none).

- <span id="supertelemetry-smart-nozzle-blob-detect-mode"></span>`fn smart_nozzle_blob_detect_mode(&self) -> Option<NozzleBlobDetectMode>` — [`NozzleBlobDetectMode`](../types/control/index.md#nozzleblobdetectmode)

  The smart nozzle blob detection mode, as last reported (`print.cfg` bits 43-44).

  `None` before any `cfg`, always on P1 and A1 (which send none), and for the unassigned
  code `3`.

- <span id="supertelemetry-air-purification-mode"></span>`fn air_purification_mode(&self) -> Option<AirPurificationMode>` — [`AirPurificationMode`](../types/control/index.md#airpurificationmode)

  The end-of-print air purification mode, as last reported (`print.cfg` bits 36-37).

  `None` before any `cfg`, always on P1 and A1 (which send none), and for the unassigned
  code `3`.

- <span id="supertelemetry-door-open-check"></span>`fn door_open_check(&self) -> Option<DoorOpenCheck>` — [`DoorOpenCheck`](../types/control/index.md#dooropencheck)

  The door-open check mode, as last reported (`print.cfg` bits 20-21).

  `None` before any `cfg`, and always on P1 and A1 (which send none).

- <span id="supertelemetry-idle-heating-protection"></span>`fn idle_heating_protection(&self) -> Option<IdleHeatingProtection>` — [`IdleHeatingProtection`](../types/control/index.md#idleheatingprotection)

  Idle heating protection, as last reported (`print.cfg` bits 32-33).

  `None` before any `cfg`, always on P1 and A1 (which send none), and for the unassigned
  code `3`.

- <span id="supertelemetry-first-layer-inspection-enabled"></span>`fn first_layer_inspection_enabled(&self) -> Option<bool>`

  Whether first-layer inspection is on, as last reported (`print.cfg` bit 12, else `xcam.first_layer_inspector`).

- <span id="supertelemetry-xcam-detector-state"></span>`fn xcam_detector_state(&self, module: XcamModule) -> XcamDetectorState` — [`XcamModule`](../types/control/index.md#xcammodule), [`XcamDetectorState`](../types/control/index.md#xcamdetectorstate)

  One camera detector's last reported state: the read-side counterpart of [`set_xcam_detector`](#printerclient).

  Routes each module to the field that reports it on this printer's generation, following
  BambuStudio's `DevPrintOptionsParser::ParseDetectionV1_0`:

  - [`PrintingMonitor`](../types/control/index.md#xcammodule) (AI monitoring) reads `print.cfg` bit
    15 and bits 13-14 when `print.cfg` has been seen. Otherwise it reads `xcam.printing_monitor`,
    else `xcam.spaghetti_detector` (neither when `xcam.cfg` is present), with sensitivity from
    `xcam.halt_print_sensitivity`, else medium when the oldest generation reports
    `print_halt: true`. bambuddy calls `halt_print_sensitivity` always stale (`bambu_mqtt.py`);
    BambuStudio reads it anyway, and so does this.
  - The four AI failure detectors read their `xcam.cfg` triple. AI monitoring is a separate
    switch from [`SpaghettiDetector`](../types/control/index.md#xcammodule).
  - [`FirstLayerInspector`](../types/control/index.md#xcammodule) is
    [`first_layer_inspection_enabled()`](telemetry/index.md#telemetry).
  - [`BuildplateMarkerDetector`](../types/control/index.md#xcammodule) reads
    `xcam.buildplate_marker_detector`; the other three read their `xcam.cfg` bit.

  `xcam` arrives only in full status reports. Says nothing about support; ask
  [`Capabilities::xcam_module_support`](capabilities/index.md#capabilities) for that.

- <span id="supertelemetry-store-sent-files-enabled"></span>`fn store_sent_files_enabled(&self) -> Option<bool>`

  Whether sent files are kept on external storage, as last reported (`print.cfg` bit 19).

- <span id="telemetry-print-status"></span>`fn print_status(&self) -> Option<PrintStatus>` — [`PrintStatus`](../types/control/index.md#printstatus)

  Returns the printer's high-level activity classification as of the last-observed `gcode_state` telemetry (via [`poll_telemetry()`](#printerclient)).
  `None` means no telemetry carrying `gcode_state` has been observed yet.

- <span id="telemetry-has-full-report"></span>`fn has_full_report(&self) -> bool`

  Returns whether a full status report has arrived on the current MQTT connection.

  Incremental reports carry only changed fields, so before a full one a `None` from another
  getter may only mean "not sent yet". Poll until this holds before a command whose safety
  check reads the cache, such as [`extrude()`](#printerclient) or
  [`resume_print()`](#printerclient). A `pushall`
  ([`request_pushall()`](#printerclient)) asks for one, and each new
  connection the client makes sends one by itself. `false` without a session, or with one a
  failed write has broken, which the next poll replaces.

  Judged by size, more than 30 `print` keys, as bambuddy does: captured full reports carry
  63 to 108, and a P1S's incremental ones up to 13.

- <span id="telemetry-job-attr"></span>`fn job_attr(&self) -> Option<u32>`

  Returns the job attribute bitmask (`print.job_attr`) as of the last-observed telemetry that carried one.

  Its job state is what [`resume_print()`](#printerclient) refuses on, see
  [`PrinterTelemetry::job_attr`](../types/telemetry/report/index.md#printertelemetry). `None` before any telemetry carried it; captured P1 and A1
  full reports don't.

- <span id="telemetry-subtask-name"></span>`fn subtask_name(&self) -> Option<&'a str>`

  Returns the active job's name (`subtask_name`) as of the last-observed telemetry; `None` before any carried it.

- <span id="telemetry-legacy-nozzle"></span>`fn legacy_nozzle(&self) -> (Option<&'a str>, Option<&'a str>)`

  Returns the legacy single-nozzle `(nozzle_diameter, nozzle_type)` strings as of the last-observed telemetry.

  Pre-IDEX models report the fitted nozzle this way; newer ones report per-nozzle entries
  under [`device()`](telemetry/index.md#telemetry) instead.

- <span id="telemetry-sdcard-status"></span>`fn sdcard_status(&self) -> Option<SdcardState>` — [`SdcardState`](../types/telemetry/report/index.md#sdcardstate)

  Returns the SD-card state as of the last-observed telemetry that carried one — see [`PrinterTelemetry::sdcard_status`](../types/telemetry/report/index.md#printertelemetry).

- <span id="telemetry-device"></span>`fn device(&self) -> Option<&'a DeviceTelemetry>` — [`DeviceTelemetry`](../types/telemetry/device/index.md#devicetelemetry)

  Returns the merged `device` telemetry (nozzles, extruders, airduct, chamber controller) as of the last-observed telemetry.

  `None` before any telemetry carried a `device` object, from either wire location.

- <span id="telemetry-air-purifier"></span>`fn air_purifier(&self) -> Option<&'a AirPurifierTelemetry>` — [`AirPurifierTelemetry`](../types/telemetry/device/index.md#airpurifiertelemetry)

  Returns the air purifier (APS) state as of the last-observed `device.aps`.

  `None` until a `device` object carrying `aps` has been seen. Whether the accessory is
  fitted is [`air_purifier_present()`](telemetry/index.md#telemetry).

- <span id="telemetry-air-purifier-present"></span>`fn air_purifier_present(&self) -> Option<bool>`

  Returns whether an air purifier (APS) is fitted, from the last-observed `print.aux` bit 37.

  `None` until a frame carrying `aux` has been seen — distinct from `Some(false)`, a
  reported absence. Which printers accept the accessory is not recorded.

- <span id="telemetry-filament-switch-installed"></span>`fn filament_switch_installed(&self) -> Option<bool>`

  Returns whether a Filament Track Switch is installed, from the last-observed `print.aux` bit 29.

  `None` until a frame carrying `aux` has been seen, which is distinct from `Some(false)`,
  a reported absence. Whether a load must name its hotend also depends on the AMS units'
  inlet bindings; ask [`load_extruder_requirement()`](telemetry/index.md#telemetry).

- <span id="telemetry-nozzle-rack-supported"></span>`fn nozzle_rack_supported(&self) -> Option<bool>`

  Returns whether the printer reports a supported hotend rack, from the last-observed `print.fun` bit 60.

  `None` until a frame carrying `fun` has been seen.

- <span id="telemetry-is-door-open"></span>`fn is_door_open(&self) -> Option<bool>`

  Returns whether the door was open as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).

  Returns `None` on models without a door sensor (`ModelQuirks::door_sensor()` is
  `DoorSensor::None`, e.g. A1/A2) — distinct from `Some(false)`, which means a
  sensor-equipped model's telemetry confirms the door is closed. Also `None` before any
  telemetry carrying the model's door field has been observed.

- <span id="telemetry-is-top-cover-open"></span>`fn is_top_cover_open(&self) -> Option<bool>`

  Returns whether the top cover was open as of the last-observed `stat` telemetry (via [`poll_telemetry()`](#printerclient)).

  Reads `stat` bit 24 [REF-NET-DOOR], so `None` unless the model's door sensor is
  `DoorSensor::Stat` (H2/P2/X2 series), and before any `stat` has been observed. Distinct
  from `Some(false)`, which means the cover is closed. Left and right door sensors (bits
  25-26) are not exposed: no model is known to report them.

- <span id="telemetry-is-220v-power"></span>`fn is_220v_power(&self) -> Option<bool>`

  Returns the printer's mains region as of the last-observed `home_flag` telemetry.
  `None` means no telemetry carrying `home_flag` has been observed yet — distinct from
  `Some(false)`. Feed this straight into
  [`ModelQuirks::bed_temp_max`](../quirks/index.md#modelquirks) (reachable via
  [`PrinterClient::quirks()`](#printerclient)) to read a printer's bed
  ceiling before issuing a command; `set_bed_temperature` uses this same accessor.

- <span id="telemetry-active-fault"></span>`fn active_fault(&self) -> Option<DecodedPrintError>` — [`DecodedPrintError`](../diagnostics/hms/index.md#decodedprinterror)

  Returns the decoded active print-error fault as of the last-observed `print_error` telemetry (via [`poll_telemetry()`](#printerclient)).

  `None` covers both "no telemetry carrying `print_error` observed yet" and "the
  register reads 0 (no fault)" — both warrant the same caller action, so they are not
  distinguished here.

- <span id="telemetry-print-progress"></span>`fn print_progress(&self) -> PrintProgress` — [`PrintProgress`](types/index.md#printprogress)

  Returns the print progress snapshot as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).
  Each field independently tracks its own "last observed" value — see [`PrintProgress`](types/index.md#printprogress)'s doc
  comment.

  The printer keeps reporting the previous print's percentage while the next one prepares, so
  a new print can show 100 until it starts running. Treat the percentage as 0 while
  `gcode_state` is `PREPARE` or `SLICING`.

- <span id="telemetry-bed-temperatures"></span>`fn bed_temperatures(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](#heatertemps)

  Returns the bed's temperatures as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)); `None` before any telemetry carrying them.

  Shares its cross-model decode logic with
  `TelemetryReport::bed_temperatures()` —
  use that method instead if you already have a fresh `TelemetryReport` in hand.

- <span id="telemetry-ams"></span>`fn ams(&self) -> Option<&'a AmsStatusReport>` — [`AmsStatusReport`](../types/telemetry/ams/index.md#amsstatusreport)

  Returns the cached AMS/tray status report as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).
  `None` means no telemetry carrying `print.ams` has been observed yet.

  This is the **raw** merged cache — every field independently keeps its most recently
  observed value ([`AmsStatusReport::merge_from`](../types/telemetry/ams/index.md#amsstatusreport)-level
  detail), but stale per-tray material fields (`tray_type`, `tray_color`, `remain`, etc.)
  are **not** proactively cleared when a slot empties — confirmed against BambuStudio's
  own `DevFilaSystem.cpp`, whose structural equivalent (`DevAmsTray::reset()`) is dead
  code with zero call sites in its own current codebase; the shipped BambuStudio/
  OrcaSlicer UI instead gates every read of a tray's material fields on
  `is_exists`/`is_tray_info_ready()`-equivalent checks (`AmsTray::is_loaded()` here) and
  never scrubs the raw cache. This crate mirrors that design rather than
  [`clean_stale_tray_data`](../ams/parser/index.md#clean-stale-tray-data)'s proactive-clearing
  approach: wiring proactive clearing into this cache would make it *less* faithful to
  on-wire state than BambuStudio's own model. Two opt-in ways to get sanitized output
  without losing that raw fidelity:
  - Check `AmsTray::is_loaded()` (or
    `evaluate_spool_presence`) before trusting a
    tray's material fields — the same check-before-trust contract BambuStudio itself
    relies on.
  - Call [`sanitized_ams()`](telemetry/index.md#telemetry) for a cloned, scrubbed copy — mirrors
    [`hms()`](telemetry/index.md#telemetry)/[`active_hms_alerts()`](telemetry/index.md#telemetry)'s raw-cache +
    opt-in-decoded accessor split.

- <span id="telemetry-printing-tray-global-id"></span>`fn printing_tray_global_id(&self) -> Option<u8>`

  Returns the global tray ID of the spool currently feeding the active extruder, as of
  the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).

  Prefers `device.extruder.info[active].snow`, BambuStudio's own preferred resolution
  method (`ExtderSystemParser::ParseV2_0`, `DevExtruderSystem.cpp`) — no
  `ams_extruder_map` inversion needed, since `snow` self-identifies both the AMS unit and
  slot directly. `None` when `device.extruder` telemetry hasn't been observed yet (common
  on single-nozzle models, which may not populate this sub-object at all), the active
  extruder's `snow` is the unmapped sentinel, or the printer is switching extruders. With
  no extruder `state` reported, extruder 0 counts as active, as in BambuStudio.

- <span id="telemetry-sanitized-ams"></span>`fn sanitized_ams(&self) -> Option<AmsStatusReport>` — [`AmsStatusReport`](../types/telemetry/ams/index.md#amsstatusreport)

  Returns a cloned copy of the cached AMS status report with every tray's stale material
  fields cleared via [`clean_stale_tray_data`](../ams/parser/index.md#clean-stale-tray-data)
  (mirrors [`active_hms_alerts()`](telemetry/index.md#telemetry)'s raw-cache-decode-on-access
  shape). `None` under the same condition as [`ams()`](telemetry/index.md#telemetry) — no telemetry carrying
  `print.ams` observed yet. Does not mutate the underlying cache — [`ams()`](telemetry/index.md#telemetry)
  keeps returning the raw values; see its doc comment for why the raw cache is never
  proactively scrubbed.

- <span id="telemetry-vt-tray"></span>`fn vt_tray(&self) -> Option<&'a VirtualTray>` — [`VirtualTray`](../types/telemetry/ams/index.md#virtualtray)

  Returns the cached virtual/external spool holder state (single-nozzle models) as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).
  `None` means no telemetry carrying `print.vt_tray` has been observed yet — including on IDEX
  models, which send [`vir_slot()`](telemetry/index.md#telemetry) instead.

- <span id="telemetry-vir-slot"></span>`fn vir_slot(&self) -> Option<&'a [VirtualTray]>` — [`VirtualTray`](../types/telemetry/ams/index.md#virtualtray)

  Returns the cached IDEX external spool holder array as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).
  `None` means no telemetry carrying `print.vir_slot` has been observed yet — including on
  single-nozzle models, which send [`vt_tray()`](telemetry/index.md#telemetry) instead.

- <span id="telemetry-nozzle-temperatures"></span>`fn nozzle_temperatures(&self) -> Vec<NozzleTemps>` — [`NozzleTemps`](#nozzletemps)

  Returns the nozzle temperatures as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)), one entry per nozzle; empty before any telemetry carrying them.

  Single-nozzle models return one entry (`id` 0); IDEX models return one entry per physical
  nozzle. Same decode as
  `TelemetryReport::nozzle_temperatures()`,
  including the undocumented IDEX flat-field routing quirk. With one extruder and no
  hotend rack, a flat `nozzle_temper` newer than the entry's `temp` replaces that entry's
  `actual`.

  On rack printers (P3C, H3C) this can be the temperature of the tool just parked, for 20–40 s
  after a tool change and sometimes for minutes. The mounted tool's own entry in
  `device.nozzle.info` stays right. Reported on a P3C; not confirmed on an H3C.

- <span id="telemetry-chamber-temperature"></span>`fn chamber_temperature(&self) -> Option<HeaterTemps>` — [`HeaterTemps`](#heatertemps)

  Returns the chamber's temperatures as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).

  `None` on models without a chamber temperature sensor
  (`ModelQuirks::has_chamber_temperature_sensor()` is `false`, e.g. A1/A1 Mini/A2L/P1P/
  P1S), and before any telemetry carrying `chamber_temper` has been observed.

- <span id="telemetry-hms"></span>`fn hms(&self) -> Option<&'a [HmsEntry]>` — [`HmsEntry`](../types/telemetry/diagnostics/index.md#hmsentry)

  Returns the cached active hardware-alert (HMS) entries as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).
  `None` means no telemetry carrying `print.hms` has been observed yet.

- <span id="telemetry-ipcam"></span>`fn ipcam(&self) -> Option<&'a IpcamTelemetry>` — [`IpcamTelemetry`](../types/telemetry/diagnostics/index.md#ipcamtelemetry)

  Returns the cached camera/recording state as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).
  `None` means no telemetry carrying `print.ipcam` has been observed yet.

- <span id="telemetry-refill-info"></span>`fn refill_info(&self) -> Option<&'a RefillInfo>` — [`RefillInfo`](../types/telemetry/refill/index.md#refillinfo)

  Returns the cached AMS refill groups as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).

  `None` means no telemetry carrying `print.RefillInfo` has been observed yet: printers
  without `fun2` bit 25 never send it, so it is not evidence of there being no groups. See
  [`Capabilities::refill_info_support`](capabilities/index.md#capabilities). Single-source
  (BambuStudio); the only capture is an empty array from an H3C and a P3C.

- <span id="telemetry-xcam"></span>`fn xcam(&self) -> Option<&'a XcamTelemetry>` — [`XcamTelemetry`](../types/telemetry/xcam/index.md#xcamtelemetry)

  Returns the cached AI-detection and print-option settings as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).

  `None` means no telemetry carrying `print.xcam` has been observed yet. Because `xcam`
  appears to be pushall-only, that can persist for a long stretch of incremental frames — it
  is not evidence the model lacks these settings. Use
  [`XcamTelemetry::supports_ai_monitoring`](../types/telemetry/xcam/index.md#xcamtelemetry) for that question instead.

- <span id="telemetry-active-hms-alerts"></span>`fn active_hms_alerts(&self) -> Vec<DecodedHmsAlert>` — [`DecodedHmsAlert`](../diagnostics/hms/index.md#decodedhmsalert)

  Returns every cached HMS entry decoded and filtered to genuine faults (mirrors `active_fault()`'s raw-cache-decode-on-access shape).
  Empty when nothing is cached or nothing currently decodes as a genuine fault — there's no caller
  action that would differ between those two cases.

- <span id="telemetry-fan-speed"></span>`fn fan_speed(&self, fan: FanTarget) -> Option<u8>` — [`FanTarget`](../types/control/index.md#fantarget)

  Returns `fan`'s speed as a percentage (0-100), decoded from the last-observed telemetry (via [`poll_telemetry()`](#printerclient)); `None` before any telemetry carrying it.

  Read from `device.airduct.parts`, already a percentage, on a printer that lists airduct
  modes, else from the 0-15 step strings [REF-CLIM-FANS]. [`FanTarget::Auxiliary2`](../types/control/index.md#fantarget) (X2D/P2S,
  port 10; right on the X2D, left on the P2S) is only ever reported as an airduct part.

- <span id="telemetry-heatbreak-fan-speed"></span>`fn heatbreak_fan_speed(&self) -> Option<u8>`

  Returns the toolhead heatbreak fan speed as a percentage (0-100).

  Not independently controllable (no corresponding `FanTarget` variant/M106 port) — read-only
  telemetry.

- <span id="telemetry-print-speed"></span>`fn print_speed(&self) -> Option<PrintSpeed>` — [`PrintSpeed`](../types/control/index.md#printspeed)

  Returns the printer's current print-speed level as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).
  `None` before any telemetry carrying `spd_lvl` has been observed, or if the observed value is
  out of the known 1-4 range.

- <span id="telemetry-print-speed-magnitude"></span>`fn print_speed_magnitude(&self) -> Option<u16>`

  Returns the printer's current print-speed magnitude (percentage of nominal feedrate) as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).

- <span id="telemetry-wifi-signal"></span>`fn wifi_signal(&self) -> Option<&'a str>`

  Returns the raw wireless signal strength string (e.g. `"-52dBm"`) as of the last-observed telemetry (via [`poll_telemetry()`](#printerclient)).

- <span id="telemetry-is-ethernet-active-via-wifi-signal"></span>`fn is_ethernet_active_via_wifi_signal(&self) -> bool`

  Returns whether the printer is on wired Ethernet, per the cached `wifi_signal` sentinel (mirrors `PrinterTelemetry::is_ethernet_active_via_wifi_signal()` but works between polls off the cached value, the same way [`is_all_axes_homed()`](telemetry/index.md#telemetry) works off cached `home_flag`).

- <span id="telemetry-is-ethernet-active"></span>`fn is_ethernet_active(&self) -> bool`

  Returns whether the printer is on wired Ethernet, per the cached `print.net.conf` bit 0
  (mirrors `PrinterTelemetry::is_ethernet_active()`, the documented-preferred,
  confirmed-authoritative source) but works between polls off the cached
  value. `false` before any telemetry carrying `print.net.conf` has been observed; prefer
  `is_ethernet_active_via_wifi_signal()` as a fallback for firmware that doesn't send it.

- <span id="telemetry-quirk-context"></span>`fn quirk_context(&self) -> crate::quirks::QuirkContext<'a>` — [`QuirkContext`](../quirks/context/index.md#quirkcontext)

  Builds a [`QuirkContext`](../quirks/index.md) from this client's cached state.

  A snapshot of whatever has been observed so far: `fun` and `fun2` from the last telemetry
  carrying them, `home_flag` (see `settings_home_flag_this_connection`) and firmware (from
  [`get_version()`](#printerclient)) only as observed on the current connection. Fields
  never observed stay `None`, which quirks read as "the printer didn't say" rather than as
  a denial.

  Prefer [`capabilities()`](telemetry/index.md#telemetry) unless you need to hand the context to a
  quirk directly — for instance to ask what a *different* model would answer given this
  printer's report.

- <span id="telemetry-capabilities"></span>`fn capabilities(&self) -> Capabilities<'a>` — [`Capabilities`](capabilities/index.md#capabilities)

  Capability answers for this printer, with its cached telemetry already supplied.

  The entry point for "can this printer do X" — `client.telemetry().capabilities().foo()` needs no
  arguments and resolves against what the machine has actually reported, where
  `client.quirks().foo(..)` would make you assemble the context yourself. See
  [`Capabilities`](capabilities/index.md#capabilities) for which questions are answered here and which stay on
  [`quirks()`](#printerclient).

  Cheap to build and a snapshot of the cache, so call it per question rather than holding
  one across a [`poll_telemetry()`](#printerclient); see [`PrinterClient::telemetry()`](#printerclient).

#### Trait Implementations

##### `impl Clone for Telemetry<'a>`

- <span id="telemetry-clone"></span>`fn clone(&self) -> Telemetry<'a>` — [`Telemetry`](#telemetry)

##### `impl Copy for Telemetry<'a>`

### `PreheatHandles`

```rust
struct PreheatHandles {
    pub airduct: Option<super::CommandHandle>,
    pub chamber: Option<super::CommandHandle>,
}
```

The commands [`preheat_chamber()`](#printerclient) sent; `None` for one it didn't send.

#### Fields

- **`airduct`**: `Option<super::CommandHandle>`

  The `set_airduct` command moving the flap.

- **`chamber`**: `Option<super::CommandHandle>`

  The `M141` setting the chamber target.

#### Trait Implementations

##### `impl Clone for PreheatHandles`

- <span id="preheathandles-clone"></span>`fn clone(&self) -> PreheatHandles` — [`PreheatHandles`](#preheathandles)

##### `impl Debug for PreheatHandles`

- <span id="preheathandles-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for PreheatHandles`

- <span id="preheathandles-default"></span>`fn default() -> PreheatHandles` — [`PreheatHandles`](#preheathandles)

##### `impl Eq for PreheatHandles`

##### `impl PartialEq for PreheatHandles`

- <span id="preheathandles-partialeq-eq"></span>`fn eq(&self, other: &PreheatHandles) -> bool` — [`PreheatHandles`](#preheathandles)

### `PrintProgress`

```rust
struct PrintProgress {
    pub percent: Option<i32>,
    pub remaining_secs: Option<i32>,
    pub layer_num: Option<i32>,
    pub total_layers: Option<i32>,
}
```

Cached print-progress snapshot as of the last-observed telemetry carrying any of these fields (via [`poll_telemetry()`](#printerclient)).

Bundled into one struct rather than four separate cached scalars (unlike `home_flag`/
`gcode_state`/`is_door_open`/`print_error`, which answer four independent questions) because
`mc_percent`, `mc_remaining_time`, `layer_num`, and `total_layers` are always consumed
together as one "how's the print going" question. Each field updates independently and
keeps its last-observed value across a telemetry message that omits it — a `None` field
means "never observed," not "printer reports zero/none."

#### Fields

- **`percent`**: `Option<i32>`

  Motion controller progress percentage (0-100).

- **`remaining_secs`**: `Option<i32>`

  Estimated remaining print duration, in seconds.
  
  Converted on ingest from `mc_remaining_time`, which the wire reports in **minutes**.

- **`layer_num`**: `Option<i32>`

  Active layer progress tracker.

- **`total_layers`**: `Option<i32>`

  Total layers within the sliced print pipeline.

#### Trait Implementations

##### `impl Clone for PrintProgress`

- <span id="printprogress-clone"></span>`fn clone(&self) -> PrintProgress` — [`PrintProgress`](types/index.md#printprogress)

##### `impl Copy for PrintProgress`

##### `impl Debug for PrintProgress`

- <span id="printprogress-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for PrintProgress`

- <span id="printprogress-default"></span>`fn default() -> PrintProgress` — [`PrintProgress`](types/index.md#printprogress)

##### `impl Eq for PrintProgress`

##### `impl PartialEq for PrintProgress`

- <span id="printprogress-partialeq-eq"></span>`fn eq(&self, other: &PrintProgress) -> bool` — [`PrintProgress`](types/index.md#printprogress)

### `PrinterClient<MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>`

```rust
struct PrinterClient<MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO> {
    // [REDACTED: Private Fields]
}
```

High-level client for controlling a Bambu Lab printer, and the entry point for every channel it coordinates.

One `PrinterClient` covers MQTT (commands and telemetry, connected or lazy), FTPS (the SD
card), the port-6000 file tunnel (both storages, on printers that serve it) and the port-6000
binary camera. It routes each file call to the service that holds the file: the tunnel where
[`Capabilities::file_tunnel_support`](capabilities/index.md#capabilities) allows, FTPS otherwise, so `upload_file` sends
[`StorageKind::External`](files/index.md#storagekind) over FTPS and [`Internal`](https://docs.rs/core/latest/core/error/private/struct.Internal.html) over the tunnel. It applies the
printer model's quirks itself: temperature, feedrate and G-code limits, the camera protocol,
optional hardware, and the sliced-for-model check before an upload or print. The
[`mqtt`](../mqtt/index.md), [`ftps`](../ftps/index.md) and [`file_tunnel`](../file_tunnel/index.md) modules
are lower-level building blocks that do none of this routing or checking.

`MqttRawIO`/`MqttTls`/`MqttFactory` are MQTT's [`TlsConnector`](../io/index.md#tlsconnector)+
[`RawStreamFactory`](../io/index.md#rawstreamfactory) pair (mandatory — every `PrinterClient` needs MQTT);
`FtpsRawIO`/`FtpsTls`/`FtpsFactory` are FTPS's independent pair (defaulted, configured via
[`.with_ftps()`](#printerclient)). Use `PreConnected` for both MQTT slots when wrapping
an already-connected [`MqttClient`](../mqtt/client/index.md#mqttclient) (see [`from_mqtt()`](#printerclient)), or a
platform's `TlsConnector`+`RawStreamFactory` pair (e.g. `TokioTlsConnector`+
`TokioRawStreamFactory`) for lazy connection via [`new()`](#printerclient).

#### Implementations

- <span id="superprinterclient-change-filament"></span>`async fn change_filament(&mut self, ams_id: u8, slot_id: u8, curr_temp: i32, tar_temp: i32, extruder_id: Option<u8>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Triggers a filament load or unload sequence on a physical AMS unit or external spool [REF-AMS-MAP].

  * `ams_id`: AMS unit index (`0..=3`), AMS-HT unit bus ID (`128..=135`), an A2L-attached
    AMS Lite (`6` as telemetry reports it, or its physical `16`), or `254`/`255` for
    external spool (IDEX Ext-L/Ext-R or single-nozzle, respectively). The H3C and P3C also
    take their per-dock external inputs, `247..=253` and `249..=253`
    ([`ModelQuirks::external_spool_ids`](../quirks/index.md#modelquirks)).
    The H3C's AMS 3H is unit `32`; the P3C's AMS 3P is unit `33`.
  * `slot_id`: Slot within the AMS (`0..=3`, `0..=8` on the AMS 3H, `0..=6` on the AMS 3P), `254` for a
    single-nozzle external-spool load, or `255` to unload/retract (see `ams_change_filament`
    examples in `reference/05_materials_ams.md` §5.3 [REF-AMS-MAP]). A `255` unload on the
    rack AMS (unit `32` or `33`) is the plain sentinel and does not name a slot; use
    [`unload_rack_ams_slot`](#printerclient).
  * `curr_temp` / `tar_temp`: Nozzle temperatures (`-1` = let firmware decide).

  The wire's `target` field is derived, not caller-supplied — see
  [`AmsChangeFilamentRequest::load`](../mqtt/index.md).

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) for an address no unit answers to, or for a load with
  `extruder_id` `None` when [`load_extruder_requirement`](telemetry/index.md#telemetry)
  is [`Required`](../ams/fila_switch/index.md#loadextruderrequirement). [`Error::InvalidState`](../error/index.md#error) for any load
  while it is [`SwitchNotSetUp`](../ams/fila_switch/index.md#loadextruderrequirement). Nothing is
  published in either case.

  **A load on the AMS 3P (unit `33`) is accepted, but the printer then asks for the filament
  to be fed in by hand.** BambuStudio's `devAmsTypeUtil::CanAutoFeed` is false for `ZMULTI_B`,
  while bambuddy's `ams_load_filament` sends the load anyway (tested on a P3C). Either rack
  unit's unload ends with a hand pull; see
  [`unload_rack_ams_slot`](#printerclient).

  `extruder_id` names the hotend a load feeds: `Some(0)` for right/main, `Some(1)` for
  left/deputy. Ask [`load_extruder_requirement`](telemetry/index.md#telemetry) which a
  load needs. Without a Filament Track Switch, pass `None`: the firmware derives the
  hotend from the AMS's own extruder binding, and the payload is byte-identical to the
  pre-switch form. With a switch (an H2C, for example) every AMS can reach either hotend,
  and the firmware **discards a load without `extruder_id` in silence**, so such a load is
  refused here instead. A load while the requirement is still
  [`Unknown`](../ams/fila_switch/index.md#loadextruderrequirement) is published as given. An unload
  (`slot_id` `255`) needs no `extruder_id`: neither BambuStudio nor bambuddy sends one,
  with or without a switch.

- <span id="superprinterclient-confirm-filament-loaded"></span>`async fn confirm_filament_loaded(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Answers the filament-load prompt with "it came out of the nozzle, continue" (`ams_control` `done`).

  After loading an external spool the printer stops and asks whether filament came out of the
  nozzle: `print_error` `07FF_8007`, or `07FE_8007` for the left/deputy hotend (ha-bambulab
  `FILAMENT_LOAD_CONFIRMATION_ERRORS`). It waits there for this or
  [`retry_filament_load`](#printerclient). BambuStudio's error dialog
  (`DeviceErrorDialog::on_button_click`, `FILAMENT_EXTRUDED` and `DBL_CHECK_DONE`), bambuddy
  and ha-bambulab all send it.

  Not gated on the prompt being up: what the printer does with it at another time is
  unrecorded.

- <span id="superprinterclient-retry-filament-load"></span>`async fn retry_filament_load(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Answers the filament-load prompt with "not extruded yet, retry" (`ams_control` `resume`).

  The other answer to the prompt described on
  [`confirm_filament_loaded`](#printerclient); push the filament forward
  slightly first, as the prompt says. BambuStudio's dialog sends the same `resume` for its
  Continue and "problem solved" retry buttons, so outside this prompt it resumes whatever AMS
  step is waiting.

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when the job may only be resumed at the printer, as for
  [`resume_print`](#printerclient). Nothing is published.

- <span id="superprinterclient-abort-filament-change"></span>`async fn abort_filament_change(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Abandons the filament load or change in progress (`ams_control` `abort`).

  BambuStudio sends it from its filament-change stop button, after asking "Exit the filament
  loading process?" (`StatusBasePanel::on_fila_change_abort`), from its error dialog's abort
  button, and to quit a stuck extruder switch (`DevExtderSystem::CtrlQuitSwitching`). bambuddy
  sends it for the same error-dialog button. This method does not ask, and is not gated on a
  change being in progress.

  It is not [`stop_print`](#printerclient): what it does to a running print is unrecorded.

- <span id="superprinterclient-unload-rack-ams-slot"></span>`async fn unload_rack_ams_slot(&mut self, ams_id: u8, slot_id: u8, curr_temp: i32, tar_temp: i32, extruder_id: Option<u8>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Retracts one slot of a rack AMS: the H3C's AMS 3H (unit `32`) or the P3C's AMS 3P (unit `33`).

  Sends `slot_id` as `255 - slot_id`. [`change_filament`](#printerclient) with
  `slot_id` `255` sends the plain unload sentinel, which the firmware reads as "unload
  whatever is loaded"; a rack AMS slot needs the `255 - slot` encoding so that slot's own
  feeder retracts. BambuStudio's web device page does this for every AMS slot and keeps
  `255` only for an external spool (`PageFilament.cpp` `s_command_unload_filament`,
  `ViewModelActions.cpp` `command_unload_slot`), and its multi-slot unload encodes units
  `32` and `33` alike (`MachineObject::command_multi_slot_ams_change_filament`,
  `DeviceManager.cpp`). bambuddy sends it for the AMS 3H (tested on an H3C) and the AMS 3P
  (tested on a P3C) (`bambu_mqtt.py` `_rack_change_filament`). **Which other models need
  this encoding is unrecorded**, so no other unit has a method for it.

  **Neither unit can rewind the filament**, so the unload ends with pulling it out by hand
  (bambuddy's note on the same code). `extruder_id`, `curr_temp` and `tar_temp` are as for
  [`change_filament`](#printerclient).

  **Wire framing is unverified on hardware** (`slot_id` and `target` as above).

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when `ams_id` is not a rack unit (`32` or `33`) or `slot_id` is
  not one of that unit's slots (`0..=8` on the AMS 3H, `0..=6` on the AMS 3P).

- <span id="superprinterclient-unload-all-rack-ams-slots"></span>`async fn unload_all_rack_ams_slots(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Unloads every rack AMS slot (AMS 3H unit `32`, AMS 3P unit `33`) whose filament is in a hotend.

  Reads cached telemetry, so poll it first. How a slot is found differs by unit:

  * **AMS 3H:** the cached tray `state & 0x1F` is `27` (in the hotend); `26`, a spool held at
    the AMS inlet, does not count. The low-five-bit mask is inferred, not verified (see
    `TRAY_STATE_LOW_BITS_MASK`): the H3C capture in ha-bambulab's `MOCK-H3C.json` reports
    `283`, and bambuddy compares `== 27` exactly.
  * **AMS 3P:** the tray `state` is never read, because the AMS 3P reports low bits `27` on
    every slot, loaded or not (bambuddy's `test_p3c_ams3p.py` `FRAME`: `283` loaded, `27`
    empty, so the mask cannot tell them apart either). A slot counts when a cached
    `device.nozzle.info[]` entry's [`snow`](../types/telemetry/index.md) names it
    ([`current_ams_slot`](../types/telemetry/index.md)), as
    bambuddy's `rack_slot_in_hotend` does (tested on a P3C).

  One slot is sent as a plain `ams_change_filament` ([`unload_rack_ams_slot`](#printerclient)'s
  request, `-1` temperatures, no `extruder_id`), as BambuStudio falls back to for a single
  slot. Two or more are sent as one `multi_slot_ams_change_filament` with the entries in
  ascending (unit, slot) order.

  **Neither unit can rewind the filament**, so the printer asks for the end of each to be
  pulled out by hand (bambuddy). **Wire framing is unverified on hardware.**

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when no rack AMS slot reports filament in a hotend, including when
  no AMS snapshot, no rack unit, or (for the AMS 3P) no `device.nozzle` has been observed;
  nothing is published.

- <span id="superprinterclient-derive-ams-mapping"></span>`fn derive_ams_mapping(&self, filaments: &crate::ftps::project::PlateFilaments) -> crate::ams::AmsMappingResult` — [`PlateFilaments`](../ftps/project/index.md#platefilaments), [`AmsMappingResult`](../ams/auto_map/index.md#amsmappingresult)

  Derives an `ams_mapping2` for `filaments` from the cached AMS telemetry, as BambuStudio does before every send; does no I/O.

  `filaments` is the plate's filament list, from
  [`ProjectRead::plate_filaments`](../ftps/project/index.md) from
  [`read_project`](../ftps/project/index.md) on a file the caller holds, or built by the caller. The whole result goes to
  [`PrintJobConfig::with_ams_mapping_result`](../mqtt/index.md).
  `ams()`, `vir_slot()` (the external spools of a dual-nozzle model, H3C or P3C; a single-nozzle
  model never maps to its own), `filament_switch_installed()` on a dual-nozzle model, and, on
  an H3C or P3C, `device().nozzle` (which slots each rack hotend reaches) are what it matches
  against, so poll telemetry first: with none cached,
  every filament is unmatched, which is not an error. The rack path is single-source
  (BambuStudio) and unverified on hardware.

  **[`start_print`](#printerclient) refuses a result with an
  `unmatched` filament**, with no override, as
  BambuStudio's send does (`DevMappingUtil::is_valid_mapping_result`, `DevMapping.cpp`).
  Check it first to say which filament is missing; the user's own mapping goes through
  [`with_ams_mapping2`](../mqtt/index.md), and printing from
  the external spool is chosen with
  [`external_spool`](../mqtt/index.md).
  `derive_ams_mapping` has the match rules and where they
  differ from BambuStudio.

- <span id="superprinterclient-scan-rfid"></span>`async fn scan_rfid(&mut self, ams_id: u8, slot_id: u8) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Scans proprietary RFID tag properties on a specific AMS tray [REF-AMS-MAP].

  * `ams_id`: AMS unit index (`0..=3`), AMS-HT unit bus ID (`128..=135`), or an A2L-attached
    AMS Lite (`6` or its physical `16`; sent as `16`). Only
    documented against a physical bus unit (`reference/03_mqtt_telemetry.md`
    `ams_get_rfid` example) — external spools have no RFID reader node, so no
    external-spool sentinel value applies here.
  * `slot_id`: Slot within the AMS (`0..=3`).

  **Two commands, chosen by firmware payload format** — BambuStudio's selector
  (`StatusPanel.cpp`). The MQTT transport is the same either way. A printer whose
  telemetry shows BambuStudio's "np" format
  (`PrinterTelemetry::reports_np_format`)
  gets `ams_get_rfid`; one whose `push_status` frames don't gets the G-code
  `M620 R<global tray>` (`command_ams_refresh_rfid`, `DeviceManager.cpp`), since
  older firmware acks `ams_get_rfid` and does nothing. Before any telemetry has arrived the
  format is unknown and `ams_get_rfid` is sent — call
  [`poll_telemetry()`](#printerclient) first on older firmware.

  **Refused while filament is loaded to the toolhead**, because the scan feeds filament to
  the reader: returns [`Error::InvalidState`](../error/index.md#error) when the cached `ams.tray_now` is anything but
  `255` (unloaded), matching bambuddy (`bambu_mqtt.py`). BambuStudio refuses the
  same case with a dialog (`StatusPanel.cpp`). An unobserved `tray_now` passes.

- <span id="superprinterclient-read-ams-rfid-tags"></span>`async fn read_ams_rfid_tags(&mut self, ams_id: u8) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Asks an AMS 3P to read the RFID tag of every slot now (`ams_get_slots_rfid`, `mode: 1`).

  Only the AMS 3P (unit `33`) is accepted: BambuStudio sends this command only to a
  `ZMULTI_B` unit, the AMS 3P's type. Other units are read one slot at a time with
  [`scan_rfid`](#printerclient). On a P3C the AMS 3P reads tags only on request, so this
  is how a loaded spool's tag is refreshed. The tags arrive in the next AMS push.

  Single-source (BambuStudio's `command_ams_read_all`); no ack evidence, so the command is
  not ack-correlated and the handle settles on publish. Wire framing is unverified on
  hardware.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) for any `ams_id` but `33`; nothing is published.

- <span id="superprinterclient-set-ams-user-option"></span>`async fn set_ams_user_option(&mut self, option: AmsUserOption, enabled: bool) -> Result<CommandHandle, Error>` — [`AmsUserOption`](../mqtt/commands/ams/index.md#amsuseroption), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Changes one of the AMS-wide options `ams_user_setting` carries, keeping the other two at their reported values.

  The command always sends all three, so the other two are read from telemetry: the
  `print.cfg` bit when the printer has sent `cfg` (bit 1 startup, bit 0 insert, bit 17
  remaining capacity), else the `ams` object's `power_on_flag`, `insert_flag` or
  `calibrate_remain_flag`. These are BambuStudio's two sources for the same values
  (`MachineObject::parse_new_info`, `DevFilaSystemParser::ParseV1_0`). The `ams` flags are
  named for other things elsewhere in this crate; BambuStudio reads them as these options.

  Applies to every AMS (`ams_id: -1`). `filament_tab_auto_read_rfid` is not sent. Single-source
  (BambuStudio's `command_ams_user_settings`), no ack evidence, wire framing unverified on
  hardware. Read the result back from telemetry.

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when either of the other two options has not been reported yet:
  sending a default for it would silently change the user's setting. Poll telemetry first.

- <span id="superprinterclient-set-filament-tab-auto-read-rfid"></span>`async fn set_filament_tab_auto_read_rfid(&mut self, enabled: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the AMS "filament tab auto read RFID" option, keeping the other three options as reported.

  Sends `ams_user_setting` with the three base options at their reported values (the same
  sources as [`set_ams_user_option`](#printerclient)) and
  `filament_tab_auto_read_rfid`, as BambuStudio's `AMSSetting::on_filament_tab_auto_read_rfid`
  does. Single-source, no ack evidence, wire framing unverified on hardware. Read the result
  back with [`filament_tab_auto_read_rfid`](telemetry/index.md#telemetry).

  # Errors

  * [`Error::InvalidState`](../error/index.md#error) when no AMS unit has been reported, or the other three options
    have not been reported. Poll telemetry first.
  * [`Error::ModelMismatch`](../error/index.md#error) when units were reported but none has `info` bit 32.

- <span id="superprinterclient-set-tray-filament"></span>`async fn set_tray_filament(&mut self, ams_id: u8, slot_id: u8, filament: FilamentSpec<'_>, details: TrayFilamentDetails<'_>) -> Result<CommandHandle, Error>` — [`FilamentSpec`](../mqtt/commands/ams/index.md#filamentspec), [`TrayFilamentDetails`](../mqtt/commands/ams/index.md#trayfilamentdetails), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the filament type, colour and nozzle temperature window of an AMS slot or external spool [REF-AMS-MAP].

  Takes the unit and its **local** slot, as [`select_k_profile`](#printerclient)
  does; the wire's `tray_id` is derived by
  [`AmsFilamentSettingRequest::new`](../mqtt/index.md).

  * `ams_id`: AMS unit index (`0..=3`), AMS-HT unit bus ID (`128..=135`), an A2L-attached
    AMS Lite (`6` or its physical `16`; sent as `16`), or an external spool (on the H3C
    and P3C, any of their inputs, `247..=255` and `249..=255`).
  * `slot_id`: Slot within the unit (`0..=3`, `0` on AMS-HT), or `0` for an external spool.
  * `filament` / `details`: what to store; see [`FilamentSpec`](../mqtt/commands/ams/index.md#filamentspec) and
    [`TrayFilamentDetails`](../mqtt/commands/ams/index.md#trayfilamentdetails). For a plain material, `DryingMaterial::generic_filament().spec()`
    (`DryingMaterial`) gives the generic preset BambuStudio
    writes, so the preset code needn't be guessed.

  **External-spool addressing cheat-sheet.** This command (`ams_filament_setting`) uses
  different `ams_id`/`tray_id` external-spool addressing than `extrusion_cali_sel`
  ([`select_k_profile`](#printerclient)) — do not reuse one rule for both:
  * `extrusion_cali_sel` — Single-Nozzle Platforms: `ams_id: 255` / `tray_id: 255`.
    Dual-Nozzle IDEX: Ext-L requires `ams_id: 254` / `tray_id: 254`; Ext-R requires
    `ams_id: 255` / `tray_id: 255`.
  * `ams_filament_setting` (this command) — Single-Nozzle Platforms: `ams_id: 255` /
    `tray_id: 254`. Dual-Nozzle IDEX: both Ext-L (`ams_id: 254`) and Ext-R
    (`ams_id: 255`) require `tray_id: 254`.

  So an external spool is `ams_id` `255` with `slot_id` `0` on every model, and `254` with
  `slot_id` `0` only on a model with more than one nozzle
  ([`physical_nozzle_count`](../quirks/index.md#modelquirks)). A
  single-nozzle model has only the main external spool, so `254` is refused there.

  **This does not change the slot's K-profile**, so the slot keeps the K value selected for
  the previous filament. Use
  [`set_tray_filament_with_k_profile`](#printerclient) to send both
  and wait for the first, or follow this command's ack with
  [`select_k_profile`](#printerclient), passing `cali_idx` `-1` for the default K.

  **The ack does not say the change took effect.** Read the tray back in the next AMS push:
  `tray_type`, `tray_color`, `tray_info_idx` and `nozzle_temp_min`/`nozzle_temp_max`. A P1S
  acks `success` while storing a corrupted colour (see
  [`AmsFilamentSettingRequest::with_color`](../mqtt/index.md)),
  and `reference/03_mqtt_telemetry.md` ("Effect Signals") lists this command's signal.

  **The printer refuses this in two situations where sending it again later works.** The
  refusal's `reason` is empty or meaningless, and this method doesn't check for either case:

  * The slot is feeding the running print (seen on a P3C and an A1 Mini). Send it again when
    the print is over.
  * A filament load or purge is running (one report, P3C only). Outside a print, wait until
    the main status in bits 8-15 of
    `PrinterTelemetry::ams_status` is `0`, with
    a time limit, then send it again. During a print it reads `3`, not `0`.

  See `reference/05_materials_ams.md` ("When `ams_filament_setting` Is Refused").

  **Poll a full status report before setting a colour.** A printer that reports `fun2` bit 23
  (the H3C does) keeps the slot's old colour unless the command also carries `cols`/`ctype`.
  They are added when
  `Capabilities::manual_multi_color_support`
  is supported, which is unknown, and so treated as false, until the printer has reported
  `fun2`.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) for an address no unit answers to, or for an invalid
  `details.color`; nothing is published in either case.

- <span id="superprinterclient-set-tray-filament-with-k-profile"></span>`async fn set_tray_filament_with_k_profile(&mut self, ams_id: u8, slot_id: u8, filament: FilamentSpec<'_>, details: TrayFilamentDetails<'_>, nozzle_diameter: &str, profile: Option<&KProfileEntry>) -> Result<TrayFilamentWithKProfile, Error>` — [`FilamentSpec`](../mqtt/commands/ams/index.md#filamentspec), [`TrayFilamentDetails`](../mqtt/commands/ams/index.md#trayfilamentdetails), [`KProfileEntry`](../diagnostics/kprofile/index.md#kprofileentry), [`TrayFilamentWithKProfile`](#trayfilamentwithkprofile), [`Error`](../error/index.md#error)

  Sets a slot's filament, then selects the K-profile it prints with, as BambuStudio's AMS material dialog does.

  Sends [`set_tray_filament`](#printerclient), waits for its ack as
  [`await_ack`](#printerclient) does, and on `CommandOutcome::Accepted` sends
  [`select_k_profile`](#printerclient). After any other outcome nothing more is sent
  and [`selection`](ams/index.md#trayfilamentwithkprofile) is `None`, because the slot may
  still hold the old filament. That includes [`CommandOutcome::NoVerdict`]: P1S firmware
  01.10.00.00 answers `ams_filament_setting` that way while refusing it (bambuddy #2732).
  BambuStudio sends the two back to back without waiting.

  * `ams_id`, `slot_id`, `filament`, `details`: as for
    [`set_tray_filament`](#printerclient). A single-nozzle model's external spool is
    `255`.
  * `nozzle_diameter`: the diameter of the nozzle the slot feeds, for example `"0.4"`.
  * `profile`: an entry from [`get_k_profiles`](#printerclient) stored for this
    filament and nozzle, or `None` for the default K. The selection carries the entry's own
    `filament_id`, which is not compared with `filament.preset`.

  **Blocks the caller's event loop for up to the command timeout.** An event loop that must
  not block sends the two commands itself.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) as for [`set_tray_filament`](#printerclient), with
  nothing published. A transport error can come from either command or the wait between them,
  so after one, read the tray back to see whether the filament changed.

- <span id="superprinterclient-set-filament-weight"></span>`async fn set_filament_weight(&mut self, ams_id: u8, slot_id: u8, total: i32, remain: i32) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets a tray's spool weight and the weight left on it, as BambuStudio's AMS material dialog does.

  Takes the unit and its **local** slot, addressed as [`set_tray_filament`](#printerclient)
  does.

  * `total`: the full spool weight in grams.
  * `remain`: the weight left in grams.

  The pair must satisfy BambuStudio's `DevFilamentWeight::Validate`: `remain <= total`, and
  both `1..=10000`, so a `remain` of `0` is refused. BambuStudio's dialog also caps `remain`
  at `1000` g on a Bambu RFID spool; that is an input limit, not a rule of the command, and
  is not enforced here.

  **Gated as BambuStudio's dialog is** (`AMSMaterialsSetting::can_edit_filament_weight`); see
  [`filament_weight_edit_support`](telemetry/index.md#telemetry). BambuStudio
  offers it on the H3C and P3C only. Whether the tray holds a Bambu spool comes from its
  cached `tag_uid`; an uncached tray counts as not Bambu.
  Read the result back from the tray's `remain_g` and `tray_weight` in the next AMS push;
  the ack is not tracked.

  **On a slot with no filament set, set the filament first.** Send
  [`set_tray_filament`](#printerclient) and wait for `CommandOutcome::Accepted`
  before this. BambuStudio does that for such a slot and drops the weight after any other
  answer (`DevFilaSystem::CtrlSetFilamentWeightAfter`). This method does not check it.

  **The printer may drop the weight when the spool is taken out**: bambuddy saw an untagged
  tray come back as `remain: -1`.

  BambuStudio and bambuddy send the same fields; bambino's own framing is unverified on
  hardware. An external spool is accepted because BambuStudio's dialog edits one with this
  command too, but its choice of `slot_id` is not verified; `0` is sent as for
  `ams_filament_setting`. bambuddy doesn't send this command for an external spool, because
  that addressing has not been captured.

  # Errors

  * [`Error::InvalidArgument`](../error/index.md#error) for an address no unit answers to, or a weight pair that
    breaks a rule above.
  * [`Error::ModelMismatch`](../error/index.md#error) when the model doesn't support it, or the printer reports the
    needed flag `false`.

  Nothing is published in any of these cases.

- <span id="superprinterclient-select-k-profile"></span>`async fn select_k_profile(&mut self, ams_id: u8, slot_id: u8, cali_idx: i32, filament_id: &str, nozzle_diameter: &str, rack_nozzle: Option<crate::diagnostics::RackNozzle<'_>>) -> Result<CommandHandle, Error>` — [`RackNozzle`](../diagnostics/kprofile/index.md#racknozzle), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Binds a stored K-profile calibration entry to an AMS material slot [REF-AMS-MAP].

  **IDEX External-Spool Addressing Cheat-Sheet:** this command (`extrusion_cali_sel`)
  uses different `ams_id`/`tray_id` external-spool addressing than
  `ams_filament_setting` (filament configuration) — do not reuse one rule for both:
  * `extrusion_cali_sel` (this command) — Single-Nozzle Platforms: `ams_id: 255` /
    `tray_id: 255`, as BambuStudio sends (`AMSMaterialsSetting::save_pa_profile_selection`);
    `254` is also accepted and sent as given. Dual-Nozzle IDEX: Ext-L requires `ams_id: 254` / `tray_id: 254`;
    Ext-R requires `ams_id: 255` / `tray_id: 255`. **Warning:** targeting the wrong
    address for Ext-R on IDEX machines mis-routes the pressure advance profile to
    the left carriage (Ext-L) EEPROM, leaving the primary right carriage completely
    uncalibrated.
  * `ams_filament_setting` — Single-Nozzle Platforms: `ams_id: 255` / `tray_id: 254`.
    Dual-Nozzle IDEX: both Ext-L (`ams_id: 254`) and Ext-R (`ams_id: 255`) require
    `tray_id: 254`.

  Takes the unit and its **local** slot; the global `tray_id` the wire carries is derived by
  [`CaliSelAddress`](../diagnostics/kprofile/index.md#caliseladdress). Taking the global id
  from the caller used to let `(2, 1)` bind unit 0's tray 1 while claiming unit 2 (#397).

  `rack_nozzle` is the physical nozzle the profile belongs to: pass the chosen entry's
  `KProfileEntry::rack_nozzle()`, which is
  `None` when the printer filed the profile under no nozzle.

- <span id="superprinterclient-get-version"></span>`async fn get_version(&mut self) -> Result<VersionInfo, Error>` — [`VersionInfo`](../types/version/index.md#versioninfo), [`Error`](../error/index.md#error)

  Queries the printer's expansion bus version database and returns typed module info.

  Sends a `get_version` command and waits for the response, buffering any
  telemetry messages that arrive in the interim. Wrap in a platform-specific
  timeout if you need a shorter deadline than the command timeout. An event loop
  that must not block uses [`request_version()`](#printerclient) instead.

  # Errors

  [`Timeout`](https://docs.rs/tokio/latest/tokio/time/timeout/struct.Timeout.html) when no reply arrives; [`Error::Serialization`](../error/index.md#error) when the reply matches
  the request but doesn't parse (issue #52).

- <span id="superprinterclient-request-version"></span>`async fn request_version(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends a `get_version` command without waiting, returning the handle that names it.

  The reply arrives from [`poll_telemetry()`](#printerclient) as
  [`TelemetryEvent::Command`](types/index.md#telemetryevent) carrying this handle and the
  message. Decode the message with [`VersionInfo::from_reply`](../types/version/index.md#versioninfo). The event's
  [`CommandOutcome`](command/index.md#commandoutcome) is not the answer: a `get_version` reply carries
  no `result`, so it reads as [`NoVerdict`](command/index.md#commandoutcome).

  The firmware version cache is updated when the reply is read by `poll_telemetry()`.

- <span id="superprinterclient-get-k-profiles"></span>`async fn get_k_profiles(&mut self, filament_id: Option<&str>, nozzle_diameter: Option<&str>) -> Result<ExtrusionCaliGetResponse, Error>` — [`ExtrusionCaliGetResponse`](../diagnostics/kprofile/index.md#extrusioncaligetresponse), [`Error`](../error/index.md#error)

  Requests a dump of the printer's stored K-profile calibration database [REF-DIAG-KPROF].

  Automatically sends a priming request on the first call after connection, because the
  firmware silently ignores the initial `extrusion_cali_get` command. Use
  [`set_k_profile_primed(true)`](#printerclient) to skip the automatic prime
  if you handle it yourself.

  `nozzle_diameter` scopes the query to one diameter; that reply is the complete table for
  the diameter *requested*, not a reflection of installed hardware. Passing `None` sends the
  bare request, which BambuStudio relies on to return the full table on multi-extruder and
  nozzle-rack machines. On other machines BambuStudio calls once per diameter the model
  supports and merges the results — see [REF-DIAG-KPROF].

  `filament_id` scopes the query the same way, to a single filament preset id. `None` omits
  the field entirely; `Some("")` is the "every filament" form `reference/07_diagnostics_hms.md`
  documents, and is distinct from omitting it. Exposed here because the alternative was to
  bypass this wrapper and hand-manage the priming quirk through
  [`set_k_profile_primed()`](#printerclient), forfeiting the automatic priming
  this method exists to guarantee.

  An event loop that must not block uses
  [`request_k_profiles()`](#printerclient) instead.

  # Errors

  [`Timeout`](https://docs.rs/tokio/latest/tokio/time/timeout/struct.Timeout.html) when no reply arrives; [`Error::Serialization`](../error/index.md#error) when the reply matches
  the request but doesn't parse; [`Error::ProtocolViolation`](../error/index.md#error) when the printer refuses the
  query because it isn't signed, which a printer with Developer Mode off does.

- <span id="superprinterclient-request-k-profiles"></span>`async fn request_k_profiles(&mut self, filament_id: Option<&str>, nozzle_diameter: Option<&str>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends an `extrusion_cali_get` command without waiting, returning the handle that names it.

  Takes the same arguments as [`get_k_profiles()`](#printerclient) and primes the
  firmware the same way: on the first call after connection, a priming request goes out
  first, with no handle. It carries no echo key, so the prime's lost answer cannot arm
  write-zombie detection (#718); the handle returned is the real request's.

  The reply arrives from [`poll_telemetry()`](#printerclient) as
  [`TelemetryEvent::Command`](types/index.md#telemetryevent) carrying this handle and the
  message. Decode the message with [`ExtrusionCaliGetResponse::from_reply`](../diagnostics/kprofile/index.md#extrusioncaligetresponse).

- <span id="superprinterclient-k-profile-scope"></span>`fn k_profile_scope(&self, ams_id: u8, slot_id: u8) -> Result<crate::diagnostics::KProfileScope, Error>` — [`KProfileScope`](../diagnostics/index.md#kprofilescope), [`Error`](../error/index.md#error)

  Returns what to pass [`get_k_profiles()`](#printerclient) and [`select_k_profile()`](#printerclient) for a slot, and how to filter the profiles it returns.

  Resolves the slot's filament id and the diameter string of the nozzle it feeds the way
  BambuStudio's AMS material dialog does (`AMSMaterialsSetting::get_slot_nozzle`,
  `slot_nozzle_diameter_str`); see `KProfileScope` and
  the `kprofile_scope` module for the rules. Takes either spelling of an A2L-attached AMS
  Lite. Does no I/O: it reads cached telemetry, so poll first.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when no tray answers to that address. [`Error::InvalidState`](../error/index.md#error)
  when a report the answer needs has not arrived, the slot is empty, the nozzle's diameter is
  unknown, or the nozzle cannot be determined from the slot: a unit behind a Filament Track
  Switch, a hotend rack that is not directly connected, a unit bound to no extruder.
  BambuStudio asks the user in those cases.

- <span id="superprinterclient-set-k-profile-primed"></span>`fn set_k_profile_primed(&mut self, primed: bool)`

  Controls whether `get_k_profiles()` and `request_k_profiles()` send an automatic priming request.

  Set to `true` to skip the firmware priming quirk — useful if you handle priming
  yourself or target firmware that does not require it. The setting holds across
  reconnects and may be made before the first connect. The firmware ignores the first
  `extrusion_cali_get` of every connection, so a caller that primes does so on each one.

  `false` (the default) restores automatic priming, and the next query primes again.

- <span id="superprinterclient-attach-camera"></span>`async fn attach_camera(&mut self, camera: BinaryCameraStream<<CameraTls as >::Stream>)` — [`BinaryCameraStream`](../camera/binary/index.md#binarycamerastream), [`TlsConnector`](../io/index.md#tlsconnector)

  Injects a pre-connected [`BinaryCameraStream`](../camera/binary/index.md#binarycamerastream) directly.

  Use this for test mocks or Embassy where the caller manages the camera
  connection. For lazy connection, use [`.with_camera()`](#printerclient). On a
  [`from_mqtt()`](#printerclient) client, whose camera type parameters are placeholders,
  use [`.with_attached_camera()`](#printerclient) instead.

  A session already in the slot is disconnected first, as
  [`disconnect_camera()`](#printerclient) does. The attached stream is closed on a
  later disconnect only if a connector is configured (`.with_camera()` or
  `.with_attached_camera()`); without one it is dropped without `close_notify`.

- <span id="superprinterclient-camera"></span>`async fn camera(&mut self) -> Result<&mut BinaryCameraStream<<CameraTls as >::Stream>, Error>` — [`BinaryCameraStream`](../camera/binary/index.md#binarycamerastream), [`TlsConnector`](../io/index.md#tlsconnector), [`Error`](../error/index.md#error)

  Returns direct access to the underlying [`BinaryCameraStream`](../camera/binary/index.md#binarycamerastream), auto-connecting if needed.

  Requires prior camera configuration via [`.with_camera()`](#printerclient),
  [`.attach_camera()`](#printerclient) or
  [`.with_attached_camera()`](#printerclient). Returns `Error::ModelMismatch`
  immediately for RTSPS models — see `ensure_camera()`'s doc
  comment.

- <span id="superprinterclient-read-camera-frame"></span>`async fn read_camera_frame(&mut self) -> Result<Vec<u8>, Error>` — [`Error`](../error/index.md#error)

  Reads and returns the next camera frame, auto-connecting (and authenticating) if needed.

  Fails with [`Error::Network`](../error/index.md#error) (`TimedOut`) once this client has waited 30 s for a frame,
  which needs a real clock ([`with_timer()`](#printerclient)). Calls cancelled in a
  `select!` count towards that; time spent not reading doesn't. Reading again starts a new
  30 s. Safe to cancel: a frame cut off part-way resumes on the next call.

- <span id="superprinterclient-disconnect-camera"></span>`async fn disconnect_camera(&mut self)`

  Disconnects the camera session, if one exists, and clears it from the client.

  A dead stream (`ConnectionReset`, bad markers, etc.) would otherwise leave `self.camera`
  stuck `Some(...)` forever, since `ensure_camera()`'s `is_some()` short-circuit would
  keep handing back the same broken stream.

  There is no protocol-level teardown on `BinaryCameraStream` to call, but the TLS session
  underneath it is shut down properly before the slot is cleared —
  [`TlsConnector::close`](../io/index.md#tlsconnector) sends `close_notify` so the
  printer sees an orderly teardown rather than a truncated stream (GitHub issue #293).
  Failure there is logged and ignored: the connection is going away either way. With a real
  clock ([`with_timer()`](#printerclient)) the close is given up after 30 s.

  Idempotent, and reconnectable like [`disconnect_ftps()`](#printerclient):
  `ensure_camera()` never consumes `camera_config` (nothing is moved out of it), so the
  next camera call redials.

- <span id="superprinterclient-set-liveview-camera"></span>`async fn set_liveview_camera(&mut self, camera_id: i32) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Selects which camera the live view shows.

  Read the selection back from `IpcamTelemetry::current_liveview`.
  **Unverified on hardware.**

  # Errors

  - [`Error::InvalidState`](../error/index.md#error) when the printer has not reported `support_liveview_cams`.
  - [`Error::InvalidArgument`](../error/index.md#error) when `camera_id` is not in that list.

- <span id="superprinterclient-set-camera-recording"></span>`async fn set_camera_recording(&mut self, camera_id: i32, enabled: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns recording on or off for one camera.

  Read the state back from
  `IpcamTelemetry::enable_record_cams`.
  **Unverified on hardware.**

  # Errors

  - [`Error::InvalidState`](../error/index.md#error) when the printer has not reported `support_record_cams`.
  - [`Error::InvalidArgument`](../error/index.md#error) when `camera_id` is not in that list.

- <span id="superprinterclient-set-camera-recording-all"></span>`async fn set_camera_recording_all(&mut self, enabled: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns whole-printer camera recording on or off.

  Pairs with `IpcamTelemetry::recording`, which
  reads `print.ipcam.ipcam_record`. BambuStudio's `command_ipcam_record` sends it with no
  guard, and so does this. **Unverified on hardware**, and the printer's ack is unverified.

- <span id="superprinterclient-channels"></span>`fn channels(&mut self) -> Channels<'_, MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>` — [`Channels`](#channels)

  Splits this client into one view per channel, so the channels can work at the same time.

  Every other method takes `&mut self`, so one channel's work waits for another's. The
  views borrow different parts of the client, so a consumer can drive them together on
  one task with `join` or `select!`: for example connect MQTT while the file tunnel
  connects and reads the storage list, or read telemetry and keep a stop ready while an
  FTPS transfer runs. Each handshake is mostly waiting on the printer,
  and the printers refuse TLS session resumption (`reference/01_network_discovery.md`),
  so overlapping them saves about one handshake. Both sessions are then open at once,
  which on an embedded target costs a TLS session's memory each.

  **Nothing is opened here.** A view connects when one of its methods is called, as this
  client does. The file tunnel's gate,
  [`Capabilities::file_tunnel_support`](capabilities/index.md#capabilities), is
  checked now and not again while the views live (see [`FileTunnelView`](#filetunnelview)). The client is
  usable again, with every session the views opened, once they are dropped.

  **Send print control through the view you read from.** A consumer that reads while it
  may need to stop a print sends [`MqttView::stop_print`](mqtt_view/index.md#mqttview) and the other print-control
  commands through `channels.mqtt`, not through a second client or MQTT session. On the
  same session the command's echo is matched to the command, so its outcome arrives as
  [`TelemetryEvent::Command`](types/index.md#telemetryevent) in the telemetry being read;
  a second session costs another TLS handshake, and this client would see the echo only
  as [`TelemetryEvent::Unknown`](types/index.md#telemetryevent).

  # Example

  A visit that reads the storage list while MQTT connects, then a loop that keeps a stop
  one branch away while a download runs on the tunnel (over FTPS, the download is
  `ftps.ftps().await?.download_file_each(path, sink)` on `channels.ftps`):

  ```rust,ignore
  let Channels { mut mqtt, mut file_tunnel, .. } = printer.channels();
  let storages = async { file_tunnel.file_tunnel().await?.media_ability().await };
  let (connected, storages) = join(mqtt.connect(), storages).await;

  let download = async {
      file_tunnel.file_tunnel().await?.download(&file, |chunk| sink.write(chunk)).await
  };
  let watch = async {
      loop {
          select! {
              event = mqtt.poll_telemetry() => handle(event?),
              _ = stop_button.wait() => {
                  // Await the send in full: a publish cancelled part-way may not go out.
                  let handle = mqtt.stop_print().await?;
                  // Bound the wait for the answer instead, with the executor's timeout.
                  return with_timeout(ANSWER_WAIT, mqtt.await_ack(&handle)).await;
              }
          }
      }
  };
  join(download, watch).await;
  ```

- <span id="superprinterclient-connect-mqtt"></span>`async fn connect_mqtt(&mut self) -> Result<ControlAccess, Error>` — [`ControlAccess`](#controlaccess), [`Error`](../error/index.md#error)

  Eagerly establishes the MQTT connection, and returns whether the printer accepts this client's commands.

  Idempotent: on a client already connected it returns the current [`ControlAccess`](#controlaccess).

  Most printers report the mode only in their first full report, so for them this is usually
  [`ControlAccess::Unknown`](access/index.md#controlaccess). P1 and A1 printers never report it, so with a real clock
  ([`with_timer()`](#printerclient)) this asks them with a harmless K-profile query, which
  adds about a second if the printer doesn't answer. A later change arrives from
  [`poll_telemetry()`](#printerclient) as
  [`TelemetryEvent::ControlAccess`](types/index.md#telemetryevent). A read-only
  printer is not an error: status, files and the camera still work.

- <span id="superprinterclient-is-mqtt-connected"></span>`fn is_mqtt_connected(&self) -> bool`

  Returns whether the MQTT session is currently established.

- <span id="superprinterclient-attach-mqtt"></span>`async fn attach_mqtt(&mut self, mqtt: MqttClient<<MqttTls as >::Stream>)` — [`MqttClient`](../mqtt/client/index.md#mqttclient), [`TlsConnector`](../io/index.md#tlsconnector)

  Injects a pre-connected [`MqttClient`](../mqtt/client/index.md#mqttclient) directly.

  Use this for test mocks or Embassy where the caller manages the MQTT connection,
  mirroring [`attach_camera()`](#printerclient)/
  [`attach_ftps()`](#printerclient).

  A session already in the slot is closed first, as
  [`disconnect_mqtt()`](#printerclient) does. The new one then gets every step a
  session this client dials itself gets: the connection-scoped cache is invalidated, the
  sequence counter is reseeded (under a timer with a real clock), and a `pushall` refills
  the cache.

- <span id="superprinterclient-disconnect-mqtt"></span>`async fn disconnect_mqtt(&mut self)`

  Disconnects the MQTT session, if one exists, and clears it from the client.

  There is no protocol-level (MQTT DISCONNECT) teardown on `MqttClient` to call, but the
  TLS session underneath it is shut down properly before the slot is cleared —
  [`TlsConnector::close`](../io/index.md#tlsconnector) sends `close_notify` so the
  printer sees an orderly teardown rather than a truncated stream (GitHub issue #293).
  Failure there is logged and ignored: the connection is going away either way. With a real
  clock ([`with_timer()`](#printerclient)) the close is given up after 30 s, and a
  poisoned session is dropped without one. Dropping the client is what releases the
  session's memory — on MbedTLS/embassy that is ~48 KB, freed in `Drop`, not in `close()`. Without this, a dead stream (a
  [`tick_zombie_check()`](../mqtt/index.md)-detected
  zombie) left `self.mqtt` stuck `Some(...)` forever, since `ensure_mqtt()` kept handing
  back the same broken connection. `ensure_mqtt()` now calls this itself for a poisoned
  session, so the next command redials; call it directly to drop a session that is dead
  but not poisoned (a zombie, a transport error).

  Idempotent. A [`from_mqtt()`](#printerclient)-built client can't redial: its
  `PreConnected` factory's `dial()` always errors, so `ensure_mqtt()`'s lazy dial only
  recovers a `new()`-built client. Reconnecting there requires
  [`.attach_mqtt()`](#printerclient) with a fresh `MqttClient`.

- <span id="superprinterclient-with-timer"></span>`fn with_timer<NewTimer: TimerProvider>(self, timer: NewTimer) -> PrinterClient<MqttRawIO, MqttTls, MqttFactory, NewTimer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>` — [`PrinterClient`](#printerclient)

  Sets a [`TimerProvider`](../io/index.md#timerprovider) for wall-clock command-response timeouts.

  Consuming builder — works on both [`new()`](#printerclient) and
  [`from_mqtt()`](#printerclient) construction paths. On a client already holding
  a session (`from_mqtt()`), the sequence counter is reseeded from the new timer's clock,
  which `from_mqtt()` itself cannot do under its `DummyTimer`.

  This timer also bounds every FTPS dial, handshake, read and write; FTPS has no timer of its own.

  A printer-clock reading is timed on the old timer, so both kinds are dropped: a supplied
  one ([`set_printer_clock_reading`](#printerclient)) is cleared, and one an
  open FTPS session probed
  ([`with_printer_clock_probe`](#printerclient)) is forgotten, so with the
  probe on, that session's next listing probes again, writing the throwaway file to the card
  once more. A session whose probe failed isn't probed again.

- <span id="superprinterclient-with-mqtt-port"></span>`fn with_mqtt_port(self, port: u16) -> Self`

  Overrides the default MQTT port (8883).

- <span id="superprinterclient-with-connect-timeout"></span>`fn with_connect_timeout(self, timeout: Option<Duration>) -> Self`

  Sets the bound on each channel's dial+TLS+handshake; `None` disables it.

  The default is [`DEFAULT_CONNECT_TIMEOUT`](#default-connect-timeout) (10s). Needs a
  real clock ([`with_timer()`](#printerclient)) to fire. Keeps the type parameters;
  chain onto any construction path.

  This is the only connect budget on every backend. `EspIdfTlsConnector` has its own
  handshake deadline for direct use, but it is disabled unless set, so it doesn't cap this
  one; leave it unset under `PrinterClient`.

- <span id="superprinterclient-with-ftps"></span>`fn with_ftps<NewFtpsRawIO, NewFtpsTls, NewFtpsFactory>(self, tls: NewFtpsTls, factory: NewFtpsFactory) -> PrinterClient<MqttRawIO, MqttTls, MqttFactory, Timer, NewFtpsRawIO, NewFtpsTls, NewFtpsFactory, CameraRawIO, CameraTls, CameraFactory>` — [`PrinterClient`](#printerclient)

  Configures FTPS for lazy connection on first storage method call.

  Consuming builder — changes the `FtpsRawIO`, `FtpsTls` and `FtpsFactory` type
  parameters. The FTPS [`TlsConnector`](../io/index.md#tlsconnector) is independent from MQTT's (some models
  require different TLS settings for FTPS, e.g. `TlsVersions::Tls12Only`).

  **FTPS dials, handshakes, reads and writes are bounded by this client's timer**, not one
  of their own, as the other channels are: chain [`with_timer()`](#printerclient), or
  every one of them is unbounded (`DummyTimer` never elapses).

  Call [`disconnect_ftps()`](#printerclient) first on a client with a
  connected FTPS session: this builder is synchronous and cannot close it, so the session is
  dropped without `close_notify` (see `.claude/rules/tls-session-teardown.md`).

  On a [`from_mqtt()`](#printerclient) client, which has no ip or access code to
  dial with, the first FTPS call returns [`Error::NotConfigured`](../error/index.md#error); use
  [`with_attached_ftps()`](#printerclient) there.

- <span id="superprinterclient-with-ftps-port"></span>`fn with_ftps_port(self, port: u16) -> Self`

  Overrides the default FTPS port (990).

- <span id="superprinterclient-with-ftps-allow-unverified-tls-1-2"></span>`fn with_ftps_allow_unverified_tls_1_2(self, allow: bool) -> Self`

  Overrides the default `false` for `FtpsClient`'s TLS-1.2-enforcement bypass.

  Rarely needed. Every backend can now *report* the negotiated version, so
  `require_tls_1_2_if_enforced` passes on its own whenever a P2S/X2D actually negotiates
  TLS 1.2 — see `src/ftps/CLAUDE.md` and `.claude/rules/io-embassy.md`. What differs between
  backends is the ability to *cap* the peer at 1.2: only `tokio` has that knob
  (`TlsVersions::Tls12Only` on `TokioTlsConnector::verified`/`unverified`). `esp-idf` and
  `embassy` set no maximum
  version — upstream exposes none on ESP-IDF, and this crate sets only `min_version` on
  embassy — so against a printer that insisted on TLS 1.3 they fail closed, and this
  bypass is the only way through. It skips the version check only; certificate
  verification is configured on the `TlsConnector` and is unaffected.
  Keeps the type parameters; chain onto any construction path.

- <span id="superprinterclient-connect-ftps"></span>`async fn connect_ftps(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Eagerly establishes the FTPS connection.

  Idempotent — returns `Ok(())` if already connected.

- <span id="superprinterclient-is-ftps-connected"></span>`fn is_ftps_connected(&self) -> bool`

  Returns whether a usable FTPS session is established (one that a transport failure poisoned is not).

- <span id="superprinterclient-connect-camera"></span>`async fn connect_camera(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Eagerly establishes the camera connection.

  Idempotent — returns `Ok(())` if already connected.

- <span id="superprinterclient-is-camera-connected"></span>`fn is_camera_connected(&self) -> bool`

  Returns whether the camera session is currently established.

- <span id="superprinterclient-connect-all"></span>`async fn connect_all(&mut self) -> ConnectAllOutcome` — [`ConnectAllOutcome`](#connectalloutcome)

  Connects every configured channel concurrently, overlapping their TLS handshakes.

  Same end state as calling [`connect_mqtt()`](#printerclient),
  [`connect_ftps()`](#printerclient) and [`connect_camera()`](#printerclient)
  in sequence, but the three dial+TLS sequences are interleaved on this task instead of
  running one after another, and the result is reported per channel via
  [`ConnectAllOutcome`](#connectalloutcome) rather than as a single `Result`.

  # Which channels are attempted

  Configuration *is* the selection — there is no channel argument. A channel is dialled
  only when it is configured and applicable, and is otherwise reported as `None`
  (not attempted) rather than as an error:

  - **MQTT** — attempted unless already connected, and carries the [`ControlAccess`](#controlaccess) as
    `connect_mqtt()` returns it. A poisoned session counts as not
    connected: it is disconnected and redialed. A session that was already connected still
    has its firmware version fetched if none is cached, as `connect_mqtt()` does.
  - **FTPS** — attempted only if `.with_ftps()` supplied a config and it is not already
    connected (a poisoned session is disconnected and redialed). A consumer that never configured FTPS simply gets `None`.
  - **Camera** — attempted only if `.with_camera()` supplied a config *and* the model's
    [`CameraProtocol`](../camera/index.md#cameraprotocol) is `BinaryJpeg`. Note the deliberate difference from
    [`connect_camera()`](#printerclient), which returns
    [`Error::ModelMismatch`](../error/index.md#error) on an RTSPS model: here an RTSPS camera is a channel
    that does not apply to this printer, not a failure, so reporting it as an error
    would hand every P2S/X2D consumer a guaranteed `Err` on an otherwise clean connect.
    Those models use `camera::rtsps::build_rtsps_url()` and have no client-managed
    connection to establish.

  # Timeouts

  The connect timeout is applied **per channel**, matching the individual
  `ensure_*` methods, so a slow or unreachable camera can never cause an otherwise
  healthy MQTT dial to be reported as timed out. Because the dials run concurrently
  they take at most one connect timeout between them, not three. A
  shared deadline around the joined future was rejected precisely because it cannot
  express partial success: it would discard an already-completed MQTT session when a
  hung camera pushed the *combined* future past the deadline.

  The firmware version fetch runs after the dials, outside the connect timeout, on any
  MQTT session with no cached version. If `get_version` goes unanswered:

  - With a real clock it adds up to the command timeout
    ([`set_command_timeout()`](#printerclient)); with `None`, it lasts until
    a reply or a link failure.
  - Without one, as on a `from_mqtt()` client by default, it lasts until 200 other
    messages have been read, or indefinitely on a silent link that doesn't fail.

  A P1 or A1 is then asked whether Developer Mode is on, as
  [`connect_mqtt()`](#printerclient) does, which adds about a second if it doesn't answer.

  A fetch that fails is only logged at debug level and doesn't change the outcome, even if the
  fetch found the link dead. It isn't remembered, so a later `connect_all()` tries, and
  can wait, again.

  # Cost

  This future holds all three handshakes alive at once, so it costs roughly 4x the
  stack of connecting individually — measured on an ESP32-C6, 20296 bytes against a
  4808-byte peak for the largest single `connect_*`, in exchange for ~1.3s. Irrelevant
  on desktop; on Embassy, where task stacks are sized up front, connect one at a time
  if stack is tighter than time.

  # Failure isolation

  A channel that fails installs nothing and leaves its config intact, so a later
  `connect_*`/`ensure_*` call retries it — the same "a failed attempt must not
  permanently report 'not configured'" rule the sequential paths follow. One channel's
  failure never prevents another from being installed.

  # Why this exists

  A handshake against a Bambu printer is dominated by waiting on the peer (~800ms,
  measured on an ESP32-C6 against a P1S and reproduced from a laptop on the same LAN,
  so it is the printer being slow rather than the client). That wait overlaps freely;
  only the smaller per-handshake compute term still serialises on a single core.
  Connecting three channels therefore costs roughly one peer wait plus three compute
  terms instead of three of each. TLS session resumption would have attacked the peer
  term directly, but the printer declines to resume its own session IDs, so overlapping
  the waits is the available lever.

- <span id="superprinterclient-with-camera"></span>`fn with_camera<NewCameraRawIO, NewCameraTls, NewCameraFactory>(self, tls: NewCameraTls, factory: NewCameraFactory) -> PrinterClient<MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, NewCameraRawIO, NewCameraTls, NewCameraFactory>` — [`PrinterClient`](#printerclient)

  Configures the binary-JPEG camera for lazy connection on first camera method call.

  Consuming builder — changes the `CameraRawIO`, `CameraTls`, and `CameraFactory` type
  parameters. Independent of MQTT's and FTPS's connectors, mirroring `.with_ftps()`. The
  same slot serves the file tunnel on printers that have one; see
  [`with_file_tunnel()`](#printerclient).

  Call [`disconnect_camera()`](#printerclient) (or
  [`disconnect_file_tunnel()`](#printerclient)) first on a client with a
  connected session, for the same reason as `.with_ftps()`. On a
  [`from_mqtt()`](#printerclient) client the first camera call returns
  [`Error::NotConfigured`](../error/index.md#error); use [`with_attached_camera()`](#printerclient) there.

- <span id="superprinterclient-with-file-tunnel"></span>`fn with_file_tunnel<NewRawIO, NewTls, NewFactory>(self, tls: NewTls, factory: NewFactory) -> PrinterClient<MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, NewRawIO, NewTls, NewFactory>` — [`PrinterClient`](#printerclient)

  Configures the port-6000 file tunnel for lazy connection on first use.

  The same builder as [`with_camera()`](#printerclient), under the name that fits a
  printer serving the file tunnel: no printer serves both the binary camera and the tunnel
  on port 6000, so one connector and dialer cover whichever applies. A connector already
  cloned for MQTT or FTPS serves here too. Call
  [`disconnect_file_tunnel()`](#printerclient) first on a client with a
  connected tunnel, for the same reason as `.with_ftps()`.

- <span id="superprinterclient-with-attached-camera"></span>`fn with_attached_camera<NewCameraRawIO, NewCameraTls>(self, tls: NewCameraTls, camera: BinaryCameraStream<<NewCameraTls as >::Stream>) -> PrinterClient<MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, NewCameraRawIO, NewCameraTls, super::PreConnected<NewCameraRawIO>>` — [`BinaryCameraStream`](../camera/binary/index.md#binarycamerastream), [`TlsConnector`](../io/index.md#tlsconnector), [`PrinterClient`](#printerclient)

  Installs a camera stream the caller connected, changing the camera type parameters to match it.

  The attach path for a [`from_mqtt()`](#printerclient) client: its camera slots
  are fixed to placeholder types, so [`attach_camera()`](#printerclient) cannot take a
  real stream there, and [`with_camera()`](#printerclient) needs the ip/access code such
  a client lacks. `tls` is the connector that produced the stream; it is kept so
  [`disconnect_camera()`](#printerclient) can send `close_notify`.

  There is no dialer, so after a disconnect camera calls fail until
  [`attach_camera()`](#printerclient) supplies a new stream: with
  [`Error::NotConfigured`](../error/index.md#error) on a client without an ip and access code, such as a
  `from_mqtt()` one, and with [`SocketError::NotConnected`](../io/index.md#socketerror) on a client that has both.

  Call [`disconnect_camera()`](#printerclient) first on a client with a connected
  camera session, for the same reason as `.with_ftps()`.

- <span id="superprinterclient-with-attached-ftps"></span>`fn with_attached_ftps<NewFtpsRawIO, NewFtpsTls, NewFtpsFactory>(self, tls: NewFtpsTls, factory: NewFtpsFactory, session: FtpsClient<<NewFtpsTls as >::Stream>) -> PrinterClient<MqttRawIO, MqttTls, MqttFactory, Timer, NewFtpsRawIO, NewFtpsTls, NewFtpsFactory, CameraRawIO, CameraTls, CameraFactory>` — [`FtpsClient`](../ftps/client/index.md#ftpsclient), [`TlsConnector`](../io/index.md#tlsconnector), [`PrinterClient`](#printerclient)

  Installs an FTPS session the caller connected, and the connector and factory it needs, changing the FTPS type parameters to match.

  The FTPS counterpart of [`with_attached_camera()`](#printerclient), for a
  [`from_mqtt()`](#printerclient) client whose FTPS slots are placeholders.
  `tls` must be the connector `session` was connected through: it closes the session on
  [`disconnect_ftps()`](#printerclient) and opens each data channel. `factory`
  dials them. Both are kept, so a later [`ftps()`](#printerclient) redials once the session
  is gone, if this client has an ip and access code to dial with.

  Call [`disconnect_ftps()`](#printerclient) first on a client with a
  connected FTPS session, for the same reason as `.with_ftps()`.

- <span id="superprinterclient-with-camera-port"></span>`fn with_camera_port(self, port: u16) -> Self`

  Overrides the default camera port (6000, binary-JPEG only).

- <span id="superprinterclient-with-file-tunnel-max-frame-size"></span>`fn with_file_tunnel_max_frame_size(self, bytes: usize) -> Self`

  Overrides the largest file tunnel frame accepted, 4 MiB by default (see [`FileTunnelClient::with_max_frame_payload`](../file_tunnel/client/index.md#filetunnelclient)).

  Lower it on embedded targets, whose heap is far smaller than the default. Applies from the
  next connect.

- <span id="superprinterclient-with-camera-max-frame-size"></span>`fn with_camera_max_frame_size(self, bytes: usize) -> Self`

  Overrides the default maximum accepted camera frame size (see `BinaryCameraStream::with_max_frame_size`).

- <span id="superprinterclient-dry"></span>`fn dry(&mut self, ams_id: u8) -> crate::client::DryingCycle<'_, MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>` — [`DryingCycle`](drying/index.md#dryingcycle)

  Configures a drying cycle for the unit at `ams_id`, to be sent with
  `send()`.

  The way to start drying. Names each parameter at the call site instead of ordering nine
  of them, defaults the four most callers don't set, and lets
  `material()` fill temperature, duration and
  cooling temperature from one choice:

  ```rust,ignore
  client
      .dry(0)
      .material(DryingMaterial::Petg, AmsUnitModel::Ams2Pro)
      .rotate_tray(true)
      .send()
      .await?;
  ```

  Nothing is published until `send()`, which is where
  every gate runs — host capability, AMS addressing, the external-spool sentinels, the
  attached unit's model, and the temperature and duration ranges [REF-AMS-DRYER].

- <span id="superprinterclient-stop-drying"></span>`async fn stop_drying(&mut self, ams_id: u8) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Terminates an active dry-chamber heating cycle on an AMS unit [REF-AMS-DRYER].

  Mirrors BambuStudio's `DevDryer::CtrlStopDrying` (`DevDryer.cpp`) exactly —
  every field zeroed/defaulted, only `mode: 0` (`Off`) is meaningful.

- <span id="superprinterclient-file-tunnel"></span>`async fn file_tunnel(&mut self) -> Result<FileTunnel<'_, <CameraTls as >::Stream, Timer>, Error>` — [`FileTunnel`](../file_tunnel/client/index.md#filetunnel), [`TlsConnector`](../io/index.md#tlsconnector), [`Error`](../error/index.md#error)

  Returns the port-6000 file tunnel, connecting first if needed.

  Requires [`.with_file_tunnel()`](#printerclient). Refuses with
  [`Error::ModelMismatch`](../error/index.md#error) without dialing when the printer doesn't serve the tunnel (see
  [`Capabilities::file_tunnel_support`](capabilities/index.md#capabilities)): every
  chamber-image model, and any printer that reported `fun` bit 31 clear. A printer assumed to
  serve it that fails the handshake returns that error, which is the signal to use FTPS.
  A session poisoned by a failure or a dropped operation is disconnected and redialed
  here rather than handed back (see [`FileTunnelClient`](../file_tunnel/client/index.md#filetunnelclient)).

  The returned handle borrows this client and bounds every call with its timer; chain
  [`.with_timer()`](#printerclient), or a printer that ignores the login is only detected
  when it closes the connection after 60 s. The session stays open after the call; close it
  with [`disconnect_file_tunnel()`](#printerclient) when done, since each live
  TLS session costs memory on embedded targets.

  The handle borrows the whole client, so nothing else on it runs meanwhile. To use the
  tunnel beside MQTT, for example to read the storage list while the MQTT session connects,
  use the views from [`channels()`](#printerclient).

- <span id="superprinterclient-connect-file-tunnel"></span>`async fn connect_file_tunnel(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Eagerly establishes the file tunnel session.

  Idempotent: returns `Ok(())` if already connected. Not part of
  [`connect_all()`](#printerclient), which already opens three TLS sessions.

- <span id="superprinterclient-is-file-tunnel-connected"></span>`fn is_file_tunnel_connected(&self) -> bool`

  Returns whether a usable file tunnel session is open (a poisoned one is not).

- <span id="superprinterclient-disconnect-file-tunnel"></span>`async fn disconnect_file_tunnel(&mut self)`

  Closes and drops the file tunnel session, if one is open.

  Sends `close_notify` through the configured connector, then drops the stream, which is what
  frees its memory (`.claude/rules/tls-session-teardown.md`); a poisoned session is dropped
  without the close. Idempotent, and the next file tunnel call redials.

- <span id="superprinterclient-with-printer-clock-probe"></span>`fn with_printer_clock_probe(self, enabled: bool) -> Self`

  Has [`list_folder`](#printerclient) and [`list_folder_each`](#printerclient) read the printer's clock before an FTPS listing, so rebuilt years are the printer's.

  An FTPS listing leaves the year out for recent files, and the year can only be rebuilt
  against the printer's clock, which in LAN mode runs months behind and restarts on every
  boot. By default a listing uses the host's clock and flags each rebuilt year
  ([`FileTime::Calendar`](files/index.md#filetime)'s `year_inferred`), or reports [`FileTime::NoYear`](files/index.md#filetime) without one.

  When on, the first listing of each FTPS session uploads a throwaway file
  (`/bambino_clock_probe.txt`), reads its mtime with `MDTM`, and deletes it. The reading is
  kept for that session, advanced by the time since, and dropped when the session ends,
  since a reboot both ends the session and resets the clock. If the probe fails (no `MDTM`,
  a full or read-only card, any error), that session uses the default and the failure is
  logged; the listing itself goes ahead.

  Off by default because it writes to the card as a side effect of a listing: the file is
  briefly visible on the printer's screen, and every new FTPS session probes again, including
  the one after a stopped download ends a session, as does the first listing after
  [`with_timer`](#printerclient) on an open one. It runs only inside those two listings,
  on the session the listing uses. To probe once and keep the reading
  across sessions, take it with [`printer_clock_reading`](#printerclient) and
  supply it with [`set_printer_clock_reading`](#printerclient), which takes
  precedence over this setting.

  A listing over the file tunnel needs no reference clock (its times are Unix seconds), so
  it never probes, and a supplied reading goes unused by it and stays set for the next FTPS
  listing. A folder listing still reads the clock for the entries the tunnel doesn't time
  (see [`list_folder`](#printerclient)).

- <span id="superprinterclient-with-tunnel-reads-of-card-files"></span>`fn with_tunnel_reads_of_card_files(self, enabled: bool) -> Self`

  Has reads of an FTPS-listed card file try the file tunnel first, which is hidden routing and off by default.

  Covers [`read_project`](#printerclient) and what wraps it
  ([`read_print_dialog`](#printerclient), [`read_slice_info`](#printerclient),
  [`read_gcode_plates`](#printerclient), [`read_plate_images`](#printerclient)),
  and [`read_thumbnail`](#printerclient). **Not
  [`download_file`](#printerclient):** a fallback after bytes reached the caller's sink
  would repeat them, and a download needs no member read.

  It applies to a [`PrinterFile`](#printerfile) addressed over FTPS when this is on, the model has a card
  mount ([`ModelQuirks::card_mount_path`](../quirks/index.md#modelquirks)) and
  the file tunnel is usable. The tunnel path is the mount followed by
  the FTPS path (`/media/usb0` + `/cache/x.3mf`). That rule was measured on an H2D by
  bambuddy (`services/print_storage.py`, `_LOCAL_FILE_SCHEME`) and on an H2C, where the same
  file was listed over both services (ha-bambulab PR 2152). It is unverified elsewhere; no
  tunnel printer is on the project (#637).

  **A wrong path can't give a wrong answer.** The tunnel answers `14` for a missing file and a
  missing member alike. So a project read first probes the built path with a `SUB_FILE` read
  of `[Content_Types].xml`, which every 3MF package holds, and reads through the tunnel only
  when that member comes back. A `14`, a refusal or any other error of the probe falls back
  to the FTPS read, which is right in every case. Once the probe has confirmed the file, an
  error of the tunnel read is returned, not retried over FTPS. A thumbnail read tries
  `#thumbnail` of the built path and falls back to the FTPS cover on `None` or any error, so
  a wrong path costs one request.

  The route taken is logged at `debug`.

  It helps because a `SUB_FILE` member read skips the whole-download cost of reaching
  `slice_info.config` over FTPS (#629, `reference/02_ftps.md`).

- <span id="superprinterclient-list-folder"></span>`async fn list_folder(&mut self, path: &str) -> Result<FolderListing, Error>` — [`FolderListing`](#folderlisting), [`Error`](../error/index.md#error)

  Lists one directory of the card as FTPS serves it, folders included, with no kind on its entries.

  One FTPS `LIST` of exactly `path`: never recursive, never merged with another directory,
  the entries always from FTPS (the file tunnel only supplies times, below), and nothing is
  filtered by extension. A folder is a
  [`FolderEntry::Folder`](files/index.md#folderentry) with its card path; a file is a [`File`](https://docs.rs/aws_lc_rs/latest/aws_lc_rs/test/struct.File.html) holding a
  [`PrinterFile`](#printerfile) on [`StorageKind::External`](files/index.md#storagekind), addressed over FTPS. Pass a folder's
  [`path`](files/index.md#ftpsfolder) back to list inside it. This is the card as the printer's FTPS
  server shows it, not what the printer's screen shows: the screen opens `cache` as a folder
  and merges every other folder's files into its root list (`reference/02_ftps.md`
  [REF-FTPS-OPS]).

  Works on every model, over port 990, for external storage only; internal storage isn't
  served over FTPS. `path` is validated by [`Ftps`](../ftps/client/index.md#ftps).

  **Which clock rebuilds a missing year.** A listing leaves the year out for recent files.
  By default it is rebuilt against the host's clock (with `std`) and flagged
  ([`FileTime::Calendar`](files/index.md#filetime)'s `year_inferred`); without `std`, or with a host clock that was
  never set (before 2000), it isn't rebuilt ([`FileTime::NoYear`](files/index.md#filetime)). The printer's clock is
  the right reference: read it with
  [`with_printer_clock_probe`](#printerclient), or supply a kept reading with
  [`set_printer_clock_reading`](#printerclient).

  **Times from the file tunnel.** On a tunnel printer with a known card mount, a file the
  tunnel also lists gets its Unix-second time ([`FileTime::Unix`](files/index.md#filetime)), which supplies the year
  and seconds FTPS leaves out. Both are the printer's clock when the file was written, so
  this **can't correct a clock that was wrong then**. The tunnel lists only some folders (an
  X2D's `type:model` listing returned only `/media/usb0/cache/...`, open-bamboo-networking
  `research/09.06-commands.md` §9.6.1), so other files, and every folder, keep their FTPS
  time. Any tunnel failure falls back silently to FTPS times. The cost is up to two
  `LIST_INFO` requests before the `LIST`, and memory for up to [`FTP_MAX_LISTING_ENTRIES`](../ftps/parser/index.md#ftp-max-listing-entries)
  `(path, time)` pairs held during the listing, which is the one thing
  [`list_folder_each`](#printerclient) otherwise avoids.

  Returns at most [`FTP_MAX_LISTING_ENTRIES`](../ftps/parser/index.md#ftp-max-listing-entries) entries. To place a listing's memory yourself,
  use [`list_folder_each`](#printerclient).

  # Errors

  [`Error::NotConfigured`](../error/index.md#error) without FTPS, otherwise whatever [`Ftps::list_directory`](../ftps/client/index.md#ftps)
  returns, including [`Error::FtpReply`](../error/index.md#error) with code `550` for a folder that isn't there.

- <span id="superprinterclient-list-folder-each"></span>`async fn list_folder_each(&mut self, path: &str, on_entry: impl FnMut(FolderEntry)) -> Result<(), Error>` — [`FolderEntry`](#folderentry), [`Error`](../error/index.md#error)

  Lists one directory like [`list_folder`](#printerclient), handing each entry to `on_entry` as it is listed.

  Nothing is collected, so the caller decides where entries live, and can keep only the ones
  it needs. Route, clock reference and filters (none) are `list_folder`'s. No entry cap
  applies; every listed entry is delivered.

  # Errors

  As for `list_folder`. **Entries delivered before an error are not a complete listing;
  discard them.**

- <span id="superprinterclient-tunnel-list-files"></span>`async fn tunnel_list_files(&mut self, kind: FileKind, storage: StorageKind) -> Result<Vec<PrinterFile>, Error>` — [`FileKind`](../file_tunnel/index.md#filekind), [`StorageKind`](#storagekind), [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Lists one storage's files of one kind through the file tunnel, as the flat list the printer sent.

  One `LIST_INFO` for `storage`, with the storage label Studio sends for it (none for
  external storage, `emmc` for internal models, `internal` for internal timelapses and
  videos). `LIST_INFO` takes no path and returns a flat list per storage and type
  (BambuStudio `PrinterFileSystem::ListAllFiles`, ha-bambulab `Tcp6000MediaSource.list_files`,
  open-bamboo-networking `run_list_info`), so the listing is flat: bambino passes it on as
  the printer sent it and never builds folders from the entries' [`path`](files/index.md#printerfile)s.
  Internal storage (H2 series, P2S, X2D) is reachable only this way: FTPS "serves external
  storage only" (bambuddy `services/print_storage.py` module doc). Each file carries
  [`FileTime::Unix`](files/index.md#filetime), or [`FileTime::Unknown`](files/index.md#filetime) when the printer gave 0.

  This never falls back to FTPS, and it ignores the memory of an earlier failed tunnel
  connect: the call is explicit, so it dials. The session is left open; see the module doc.

  **A storage the printer answers `17` for isn't empty, it isn't there**, and is returned as
  [`Error::TunnelReply`](../error/index.md#error) with `result` [`TUNNEL_STORAGE_UNAVAILABLE`](#tunnel-storage-unavailable) (17), never as an
  empty list. An H2C with no USB stick answers `17` for every label. Match on that error to
  tell a missing storage from an empty one; the session stays usable.

  Unverified on hardware: no tunnel printer is available to the project (#637).

  Returns at most [`FTP_MAX_LISTING_ENTRIES`](../ftps/parser/index.md#ftp-max-listing-entries) files. To place a listing's memory yourself,
  use [`tunnel_list_files_each`](#printerclient).

  # Errors

  - [`Error::ModelMismatch`](../error/index.md#error), without dialing, on a printer that doesn't serve the tunnel
    (see [`Capabilities::file_tunnel_support`](capabilities/index.md#capabilities)).
  - [`Error::NotConfigured`](../error/index.md#error) without [`.with_file_tunnel()`](#printerclient), or on a
    client with no ip or access code.
  - The connect error, such as [`Error::Network`](../error/index.md#error) or a handshake failure, when the tunnel
    can't be opened.
  - [`Error::TunnelReply`](../error/index.md#error) with `result` 17 for a missing storage, or with another `result`
    for a refusal. Neither closes the session.
  - A transport failure or a malformed reply, which closes the session; the next tunnel call
    redials.

- <span id="superprinterclient-tunnel-list-files-each"></span>`async fn tunnel_list_files_each(&mut self, kind: FileKind, storage: StorageKind, on_file: impl FnMut(PrinterFile)) -> Result<(), Error>` — [`FileKind`](../file_tunnel/index.md#filekind), [`StorageKind`](#storagekind), [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Lists one storage through the file tunnel like [`tunnel_list_files`](#printerclient), handing each file to `on_file` as it is listed.

  Nothing is collected, so the caller decides where files live, and can keep only the ones
  it needs. The request, the flat list, the `17` error and the never-FTPS rule are
  `tunnel_list_files`'. No entry cap applies; every listed file is delivered.

  # Errors

  As for `tunnel_list_files`. **Nothing is delivered before an error from the reply**, as
  the printer's whole listing arrives in one reply.

- <span id="superprinterclient-download-file"></span>`async fn download_file(&mut self, file: &PrinterFile, sink: impl FnMut(&[u8]) -> Result<(), Error>) -> Result<u64, Error>` — [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Downloads a listed file, passing each read to `sink` in order, and returns its size.

  Over FTPS it is checked against the printer's `SIZE` once the transfer ends. Over the file
  tunnel it is checked against the reply's `total` and the final frame's MD5. Either way,
  treat what `sink` received as provisional until this returns `Ok`. **An error from `sink`
  ends the FTPS session** (see [`Ftps::download_file_each`](../ftps/client/index.md#ftps)); the next FTPS call
  reconnects. Over the tunnel the transfer is cancelled with `TASK_CANCEL`, which keeps the
  session; it is closed only if the cancel can't be sent.

  **The MQTT session stays alive during the transfer.** Between reads this sends the MQTT
  keep-alive when one is due and reads the frames already waiting into the buffer
  [`poll_telemetry`](#printerclient) drains, so telemetry that arrives meanwhile is
  delivered by later `poll_telemetry()` calls, in order. It needs a real clock
  ([`.with_timer()`](#printerclient)) and an MQTT session that is already connected (it
  never dials one). A failure of that servicing is logged and does not fail the transfer; a
  session it broke is redialed by the next command. Verified over FTPS from an ESP32-C6
  against a P1S (#716): a 100 s download kept its session at the control's throughput. The
  tunnel route is unverified (#637).

- <span id="superprinterclient-delete-file"></span>`async fn delete_file(&mut self, file: &PrinterFile) -> Result<(), Error>` — [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Deletes a listed file. Deleting one that is already gone succeeds.

  Over the file tunnel the printer's `FILE_NO_EXIST` (`10`) counts as gone.

- <span id="superprinterclient-upload-storages"></span>`async fn upload_storages(&mut self) -> Result<UploadStorages, Error>` — [`UploadStorages`](#uploadstorages), [`Error`](../error/index.md#error)

  Reports which storages the printer has, for offering only those as [`upload_file`](#printerclient) targets.

  Internal storage is read from the file tunnel's storage list (`REQUEST_MEDIA_ABILITY`),
  the list BambuStudio's send dialog builds its targets from, and is present when the list
  holds `emmc`. On a printer that doesn't serve the tunnel nothing is dialed and it is
  `false`. Otherwise the tunnel is connected, and the session is left open; see the module
  doc. External storage is the cached `sdcard_status`; nothing is
  asked for it.

  **Nothing is cached here**: each call asks the printer for the storage list again. A
  caller that keeps the answer chooses how often to ask. BambuStudio's send dialog asks
  each time it opens or changes printer, and ha-bambulab keeps the answer for 300 s and
  asks again at the first media operation after that; neither asks on a timer
  (`reference/08_file_service.md`, `REQUEST_MEDIA_ABILITY`). The external half needs no
  request: it follows the reports [`poll_telemetry()`](#printerclient) reads.

  A brief visit that connects and wants both halves can overlap the two handshakes: with
  the views from [`channels()`](#printerclient), read the storage list
  ([`FileTunnelView::file_tunnel`](file_tunnel/index.md#filetunnelview), then
  [`media_ability`](../file_tunnel/index.md)) while the MQTT
  view waits for the first report. Once the views are dropped, combine the list with
  `sdcard_status()` through [`UploadStorages::from_storage_list`](files/index.md#uploadstorages)
  rather than calling this, which would ask the printer for the list again.

  # Errors

  On a printer that serves the file tunnel: [`Error::NotConfigured`](../error/index.md#error) without
  [`.with_file_tunnel()`](#printerclient), the tunnel's connect error, and the
  storage list's error. There is no FTPS fallback, since FTPS can't see internal storage.

- <span id="superprinterclient-upload-file"></span>`async fn upload_file(&mut self, storage: StorageKind, name: &str, source: impl UploadSource, model_check: ModelCheck) -> Result<PrinterFile, Error>` — [`StorageKind`](#storagekind), [`UploadSource`](../upload/index.md#uploadsource), [`ModelCheck`](#modelcheck), [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Uploads a `.3mf` to the printer's storage and returns the file, ready for [`start_print`](#printerclient).

  `source` is read a chunk at a time, so a file larger than RAM can be sent from a card or
  disk: pass a slice, or a file of your own as `&mut file` (see [`UploadSource`](../upload/index.md#uploadsource)).
  [`StorageKind::External`](files/index.md#storagekind) sends it over FTPS to the card's root as `/<name>`, where Bambu
  Studio's LAN send puts it (`reference/02_ftps.md`), on every model.
  [`Internal`](https://docs.rs/core/latest/core/error/private/struct.Internal.html) sends it over the file tunnel (`FILE_UPLOAD`, storage label
  `emmc`), because FTPS can't reach internal storage; it needs
  [`.with_file_tunnel()`](#printerclient) and a printer that serves the tunnel
  (see [`Capabilities::file_tunnel_support`](capabilities/index.md#capabilities)).
  A printer that doesn't, or a client without the tunnel configured, gets
  [`Error::NotConfigured`](../error/index.md#error) with nothing dialed. A tunnel that fails to connect is returned
  as the error: there is no FTPS fallback for internal storage. The tunnel session is left
  open; see the module doc.

  **Internal storage keeps few files.** On an H2C and H2D the printer files an `emmc` upload
  in an 8-entry `history/` ring that silently evicts the oldest file when a ninth arrives,
  and cuts every path to its basename (`reference/08_file_service.md` §8.4, `FILE_UPLOAD`,
  single source). A printer with `fun2` bit 17 clear (an H2C) also can't read the file back
  (`FILE_DOWNLOAD` of it answers `2`), so a later
  [`read_plate_images`](#printerclient) or [`start_print`](#printerclient)'s
  model lookup of it fails there; an X2D reads it back. Print it with
  [`PrintJobConfig::from_internal_storage`](../mqtt/index.md).

  The returned internal file is found by listing the `emmc` models after the upload and
  matching `name`; with exactly one match it is that listing's entry (its `path`, Unix
  time and size). When the listing fails or doesn't name the file once, a warning is logged
  and the file is returned addressed by name alone, as Studio does without a path: its
  `size` is the source's length, its `modified` is [`FileTime::Unknown`](files/index.md#filetime), and
  [`read_plate_images`](#printerclient) of it fails (`SUB_FILE` needs a path).

  The FTPS route (external storage) has run against a P1S (#716); the tunnel route (internal
  storage) has not (#637).

  **The MQTT session stays alive during the transfer.** Between chunks this sends the MQTT
  keep-alive when one is due and reads the frames already waiting into the buffer
  [`poll_telemetry`](#printerclient) drains, so telemetry that arrives meanwhile is
  delivered by later `poll_telemetry()` calls, in order. It needs a real clock
  ([`.with_timer()`](#printerclient)) and an MQTT session that is already connected (it
  never dials one). A failure of that servicing is logged and does not fail the transfer; a
  session it broke is redialed by the next command. The printer's wait for the final reply
  after the last chunk is not serviced, and neither is the transfer's own setup; on a P1S
  that wait took under 2 s. It may last up to 300 s on either route, so a link that died
  silently is reported only then, and past about 45 s the broker may end the MQTT session,
  which the next command redials. Dropping this future during the wait is safe: the next
  call on that service reconnects, but whether the file was stored is unknown. Verified over FTPS from an ESP32-C6 (#716): a 100 s upload kept
  its session at the control's throughput. The tunnel route is unverified (#637).

  `name` must be non-empty, hold no `/`, and end in `.3mf`, ignoring case. Only `.3mf`,
  because the returned file is a [`FileKind::Model`](../file_tunnel/index.md#filekind), which is what
  [`tunnel_list_files`](#printerclient)`(FileKind::Model, ..)` lists. A name that fails is
  [`Error::InvalidArgument`](../error/index.md#error), with nothing sent. The file is overwritten if it exists.

  **Nothing is ever deleted after a failure**, on either storage, as no upstream client
  does outside its own cancel (`reference/02_ftps.md` [REF-FTPS-PARTIAL-UPLOAD], #766). A
  failure after the printer accepted the upload is [`Error::UploadIncomplete`]: a file may
  remain under `name` (partial, or even complete when the final reply was lost), and
  `may_have_replaced` says whether an earlier file of that name may be gone. A cancel, by
  returning an error from [`UploadSource::read_at`](../upload/index.md#uploadsource), is one of these. To remove what is
  left, list the storage and call [`delete_file`](#printerclient). A failure before
  the printer accepted the upload is returned unwrapped, and its storage is unchanged.

  To print it, build a
  [`PrintJobConfig`](../mqtt/index.md) whose `job_filename` is `file.name`
  (`PrintJobConfig::new`'s first argument; a card-root file is its bare name) and call
  [`start_print`](#printerclient).

  The upload is checked against the printer's `SIZE` once it ends
  ([`Ftps::upload_from`](../ftps/client/index.md#ftps)). The returned `modified` is the printer's `MDTM` reading, to
  the second, or [`FileTime::Unknown`](files/index.md#filetime) when the firmware has no `MDTM` or the query fails
  after the file was stored.

  **A source error ends the FTPS session**: the transfer is left half written, so the
  session is dropped, and the next FTPS call reconnects. A source that returns no bytes
  before its length is [`Error::InvalidArgument`](../error/index.md#error), with the same effect.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) for a bad `name`, or for an external upload whose source is over
  [`MAX_TRANSFER_BYTES`](../ftps/index.md#max-transfer-bytes), [`Error::NotConfigured`](../error/index.md#error) for
  external storage without FTPS and for internal storage without a file tunnel to use
  (above), and whatever [`Ftps::upload_from`](../ftps/client/index.md#ftps) (external) or
  [`FileTunnelClient::upload`](../file_tunnel/index.md) (internal)
  returns (wrapped in [`Error::UploadIncomplete`](../error/index.md#error) once the printer accepted the upload;
  [`Error::upload_cause`](../error/index.md#error) unwraps it), and the tunnel's connect error.

  [`Error::ModelMismatch`](../error/index.md#error) under [`ModelCheck::Enforce`](files/index.md#modelcheck) when the file's `printer_model_id`
  isn't one this printer accepts
  ([`ModelQuirks::accepts_sliced_for`](../quirks/index.md#modelquirks)), or
  it records none. Nothing is sent. An A1 file started on a P1S drove the carriage into the
  frame (#657). [`Error::NotSliced`](../error/index.md#error) under [`ModelCheck::Enforce`](files/index.md#modelcheck) for an unsliced project,
  with nothing sent. Other errors from reading the file's `slice_info.config`
  ([`read_project`](../ftps/project/index.md)) also refuse the upload: a file that can't be read can't be checked.
  [`Skip`](https://docs.rs/core/latest/core/iter/adapters/skip/struct.Skip.html) sends the file anyway.

  The file's id comes back as [`PrinterFile::sliced_for`](files/index.md#printerfile); pass it to
  [`PrintJobConfig::sliced_for`](../mqtt/index.md).

- <span id="superprinterclient-read-thumbnail"></span>`async fn read_thumbnail(&mut self, file: &PrinterFile, sink: impl FnMut(&[u8]) -> Result<(), Error>) -> Result<Option<u64>, Error>` — [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Reads a listed file's cover image, passing each read to `sink`, and returns its size, or `None` when it has none.

  Over FTPS the cover is `thumbnail/<video name without extension>.jpg` beside the video,
  as ha-bambulab's `_download_timelapse_thumbnail` reads it (P1S: one `.jpg` per `.avi`).
  Over the file tunnel it is the video's `#thumbnail` member, one `SUB_FILE` request as
  BambuStudio's `UpdateFocusThumbnail2` reads it, so it needs the `path` the listing gave;
  any file but a `.3mf` can have one. A file is tried by its name alone, so a file with no
  cover is a request that answers `None`. A `.3mf` returns `None` without a request: a
  print file's images are inside it.

  The FTPS rule is a naming convention, not a link the printer records: for any file that
  isn't a `.3mf`, a `thumbnail/<same stem>.jpg` beside it is returned as its cover, even if
  something else put that image there. Only a timelapse's cover is known to follow it.

  Over FTPS, a cover the printer refuses with `550` before sending anything is `None`; FTPS
  can't tell a missing file from an unreadable one. A `550` after bytes reached `sink`
  (from the closing `SIZE` check) is an error, not `None`. The read and its `sink` behave as
  [`download_file`](#printerclient)'s. Over the tunnel the member is read whole (the
  printer answers no raw reply over 262 144 bytes) and handed to `sink` in one piece; a
  missing member is `None`, and an error from `sink` is returned with the session left
  working.

- <span id="superprinterclient-read-project"></span>`async fn read_project<'b>(&mut self, file: &PrinterFile, options: &ProjectReadOptions, buf: &'b mut [u8]) -> Result<ProjectRead<'b>, Error>` — [`PrinterFile`](#printerfile), [`ProjectReadOptions`](../ftps/project/index.md#projectreadoptions), [`ProjectRead`](../ftps/project/index.md#projectread), [`Error`](../error/index.md#error)

  Reads a print file's `.3mf` once and returns the parts `options` asks for, keeping them in `buf`.

  One call replaces the separate reads a print dialog would make: the plates that hold
  G-code, each plate's filaments and the model the file was sliced for
  ([`ProjectRead::plate_filaments`](../ftps/project/read/index.md#projectread), [`ProjectRead::sliced_for`](../ftps/project/read/index.md#projectread)), each plate's bed type
  ([`ProjectRead::bed_type`](../ftps/project/read/index.md#projectread)) and plate images ([`ProjectRead::image`](../ftps/project/read/index.md#projectread)). See
  [`ProjectReadOptions`](../ftps/project/index.md#projectreadoptions) and [`read_print_dialog`](#printerclient). Only a
  `.3mf` file (by name) has them; any other file is [`Error::InvalidArgument`](../error/index.md#error), and
  options that ask for nothing return an empty result without a request.

  **`buf` is the caller's memory for everything this keeps.** Each kept member
  (`slice_info.config`, `model_settings.config` for the bed types, every image) is written
  into it one after another, each contiguous, and the returned [`ProjectRead`](../ftps/project/index.md#projectread) borrows
  them; the small G-code plate list is the only part held on the heap. Size it from what
  the members measured (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]):

  - **Bed types** cost `model_settings.config` (about 16 KB, kept) and a transient 32 KiB.
    `project_settings.config` (about 64 KB inflated) is not kept: its `curr_bed_type` is
    scanned out as it inflates, in a 32 KiB window borrowed from the end of `buf` and
    released when the member ends, so the members after it reuse the space. `buf` must be
    able to hold that window beside what is kept so far, or the read is
    [`Error::InvalidArgument`](../error/index.md#error) naming `Metadata/project_settings.config`.
  - **`slice_info.config`** a few KB per plate.
  - **Images**, per kind and plate: `plate_<N>.png` (512×512) about 15 KB,
    `plate_<N>_small.png` (128×128) about 3 KB, from the measured offsets (`plate_1.png` at
    286, `plate_1_small.png` at 14924, `plate_no_light_1.png` at 17986). All of a plate's
    front images come to 35 to 40 KB.

  A member that doesn't fit what is left of `buf` is [`Error::InvalidArgument`](../error/index.md#error) naming it,
  whether it is stored or inflated, its size when known, and the room left out of the
  whole buffer. Each member also has its own cap: 2 MiB for `slice_info.config`, 1 MiB for
  each of the others (256 KiB for an image over the file tunnel); a member over it is
  [`Error::InvalidProjectFile`](../error/index.md#error), on every route. [`ProjectRead::into_owned`](../ftps/project/read/index.md#projectread) copies the result out of `buf` for a
  caller that keeps it.

  **Over FTPS the file is read once, from the front, and the transfer stops as soon as the
  last wanted part is settled** (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]). A read of
  plates and images alone stops in the file's front section, about 50 KB. Images are
  settled at the first entry that isn't in the front section, so a project with no G-code
  stops before its meshes; **the G-code list is settled only at the first plate G-code, or
  at the first member the slicers write after the G-code step** (`model_settings.config`),
  so a file that holds none is read past its meshes, which come first: about the whole
  file (#775). A file another tool rewrote is read to its end for the list (#776). The
  sliced-for model, and for a file with one
  plate of G-code its filaments and bed type, are answered by members before the G-code
  ([`ProjectReadOptions::sliced_for`](../ftps/project/read/index.md#projectreadoptions), [`ProjectReadOptions::plate_filaments`](../ftps/project/read/index.md#projectreadoptions),
  [`ProjectReadOptions::bed_types`](../ftps/project/read/index.md#projectreadoptions)), so such a read also stops at the first G-code. Anything
  the front can't answer, and `slice_info.config` itself, costs about a whole download of a
  file that is mostly G-code, because the slicers write those members after it and FTPS has
  no `REST`. On a printer with more than one nozzle the plate filaments always come from
  `slice_info.config`, which alone records their nozzle assignment. The bytes are parsed as they arrive
  and only the wanted members are kept. The MQTT session stays alive meanwhile, as in
  [`download_file`](#printerclient) (`.claude/rules/transfer-keepalive.md`). **Once the
  last wanted part is in, the transfer is stopped, which ends the FTPS session** (see
  [`Ftps::download_file_each`](../ftps/client/index.md#ftps)); the next FTPS call reconnects. A read that runs to
  the end of the file keeps the session.

  **Over the file tunnel** each named member is read alone with `SUB_FILE`, one request per
  member (a failing entry ends a multi-entry request), so it is quick. The list of plates
  with G-code, and images of every plate, have no `SUB_FILE` source: the file is
  downloaded from the start into the same parser an FTPS read uses, and the rest is
  cancelled (`TASK_CANCEL`, which leaves the session working) once they are settled, on
  the rules above. The MQTT session is serviced between fragments. The file must carry the
  `path` its listing gave. An error leaves the session open unless it poisoned it, as for
  other tunnel calls; the next tunnel call redials a poisoned one. **The tunnel
  routes are unverified on hardware (#637).**

  # Errors

  - [`Error::InvalidArgument`](../error/index.md#error) for a file that isn't a [`FileKind::Model`](../file_tunnel/index.md#filekind), or a member
    that doesn't fit what is left of `buf` (the message names it and its size when the
    header gives one).
  - [`Error::NotSliced`](../error/index.md#error) for an archive with no `slice_info.config` when it was asked for.
  - [`Error::InvalidProjectFile`](../error/index.md#error) for bytes that aren't a `.3mf` this reader follows, a
    member over its own cap or that fails its size or CRC-32, or a `slice_info.config`
    that isn't UTF-8.
  - Whatever connecting FTPS returns, and the transfer's own errors.

- <span id="superprinterclient-read-project-with-progress"></span>`async fn read_project_with_progress<'b>(&mut self, file: &PrinterFile, options: &ProjectReadOptions, buf: &'b mut [u8], progress: impl FnMut(u64) -> ControlFlow<()>) -> Result<ProjectRead<'b>, Error>` — [`PrinterFile`](#printerfile), [`ProjectReadOptions`](../ftps/project/index.md#projectreadoptions), [`ProjectRead`](../ftps/project/index.md#projectread), [`Error`](../error/index.md#error)

  [`read_project`](#printerclient) that reports how far the read has got, and that its caller can stop.

  `progress` is called with the bytes of the file read so far after each chunk of the
  transfer: each read over FTPS, each fragment of the file tunnel's front download. It runs
  on the reading task between chunks, so it is also where a caller on that task updates an
  elapsed time or a progress bar, or checks a Cancel flag another task sets. Return
  `ControlFlow::Break` to stop. Over the file tunnel the members read alone with
  `SUB_FILE` are quick and are not reported. A read that needs no transfer never calls it.

  **A stopped read returns [`Error::Cancelled`](../error/index.md#error), and the client stays usable.** Over FTPS
  the transfer is stopped with an RST, as when the read settles early, which ends the FTPS
  session: the next FTPS call reconnects (`src/ftps/CLAUDE.md`). Over the file tunnel the
  rest of the download is cancelled with `TASK_CANCEL`, which leaves the session working.
  Nothing is kept.

  **Prefer stopping a read this way to dropping its future.** A future dropped mid-transfer
  ends the session on either service, and the next call on it reconnects; stopping here
  keeps the file tunnel's session.

  # Errors

  As [`read_project`](#printerclient), and [`Error::Cancelled`](../error/index.md#error) when `progress` stopped it.

- <span id="superprinterclient-read-print-dialog"></span>`async fn read_print_dialog<'b>(&mut self, file: &PrinterFile, buf: &'b mut [u8]) -> Result<ProjectRead<'b>, Error>` — [`PrinterFile`](#printerfile), [`ProjectRead`](../ftps/project/index.md#projectread), [`Error`](../error/index.md#error)

  Reads what a print dialog needs from a print file's `.3mf` in one pass: [`read_project`](#printerclient) with [`ProjectReadOptions::print_dialog`](../ftps/project/read/index.md#projectreadoptions).

  The plates with G-code, the model the file was sliced for, per-plate filaments, each
  plate's bed type, and every plate's `plate_<N>_small.png`, kept in `buf`. Over FTPS a file
  with one plate of G-code, sliced for a model a supported row names, is read only up to its
  first G-code, a few hundred KB however long the file; a file with several plates costs
  about a whole download, for `slice_info.config` (#770, `reference/02_ftps.md`, "What else
  the front holds").

  **Sizing `buf`:** the scanned members cost a transient 32 KiB (the window
  `project_settings.config` and `plate_<N>.json` are inflated through; neither is kept);
  a multi-plate file adds `model_settings.config` (about 16 KB) and `slice_info.config` (a
  few KB per plate); the images about 3 KB per plate for the default
  `plate_<N>_small.png` (128×128), against about 15 KB for `plate_<N>.png` (512×512)
  (offsets in `reference/02_ftps.md` [REF-FTPS-3MF-FRONT]). The small kind is the default
  because a C6 with MQTT and FTPS open had about 85 KB to spare in the measured run, which
  the larger images of a 3-plate file don't fit. For other kinds, chain
  [`ProjectReadOptions::images`](../ftps/project/read/index.md#projectreadoptions) onto [`ProjectReadOptions::print_dialog`](../ftps/project/read/index.md#projectreadoptions) (it replaces the
  default) and pass the result to [`read_project`](#printerclient);
  `ImageKinds::NONE` asks for no images.

  # Errors

  As [`read_project`](#printerclient).

- <span id="superprinterclient-read-gcode-plates"></span>`async fn read_gcode_plates(&mut self, file: &PrinterFile) -> Result<Vec<u32>, Error>` — [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Lists the plates a print file's `.3mf` holds G-code for.

  [`read_project`](#printerclient) of the G-code plates alone, which keeps nothing in a
  buffer: the plates are in archive order, an empty list means the file holds no G-code, and
  a file that isn't a `.3mf` returns an empty list without a request. To get a plate's
  images from the same read, call [`read_plate_images`](#printerclient) with
  `None` instead: it carries this list.

  One FTPS read, which stops in the file's front section (about 50 KB) and so ends the
  session; a file with no G-code is read past its meshes to `model_settings.config`, the
  first member written after the G-code step, which is about the whole file. See
  [`read_project`](#printerclient).

  # Errors

  As [`read_project`](#printerclient).

- <span id="superprinterclient-read-slice-info"></span>`async fn read_slice_info<'b>(&mut self, file: &PrinterFile, buf: &'b mut [u8]) -> Result<&'b str, Error>` — [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Reads a print file's `Metadata/slice_info.config`, inflated, into `buf` and returns it as text.

  [`read_project`](#printerclient) of `slice_info.config` alone; see it for the cost
  over FTPS (about a whole download) and the file tunnel. A few KB per plate. The text is
  what [`parse_sliced_for`](../ftps/project/index.md) and
  [`parse_slice_info`](../ftps/project/index.md) take, or ask the
  [`ProjectRead`](../ftps/project/index.md#projectread) of a read that wants more than this.

  # Errors

  As [`read_project`](#printerclient): a file that isn't a `.3mf`, or a
  `slice_info.config` that doesn't fit `buf`, is [`Error::InvalidArgument`](../error/index.md#error); one over its
  2 MiB cap is [`Error::InvalidProjectFile`](../error/index.md#error); a file with no `slice_info.config` is
  [`Error::NotSliced`](../error/index.md#error).

- <span id="superprinterclient-read-plate-images"></span>`async fn read_plate_images<'b>(&mut self, file: &PrinterFile, plate: Option<u32>, buf: &'b mut [u8]) -> Result<PlateImages<'b>, Error>` — [`PrinterFile`](#printerfile), [`PlateImages`](#plateimages), [`Error`](../error/index.md#error)

  Reads one plate's image, thumbnail and pick image from the front of a print file's `.3mf` into `buf`.

  `Some(n)` reads plate `n`'s images. `None` takes the plate from the file's own list of
  plate G-code when it holds G-code for exactly one plate, and otherwise returns no plate
  and no images: the images of a guessed plate would look right and be wrong. With `None`
  the result also carries that list ([`gcode_plates`](../ftps/project/index.md#gcode-plates)). Either way the
  plate is never taken from the running job: for its images, use
  [`read_running_job_images`](#printerclient).

  Only a `.3mf` file (by name) has plate images; any other file returns none without a
  request.

  A thin wrapper over [`read_project`](#printerclient): `Some(n)` asks for plate `n`'s
  three images, `None` for the G-code plates and the three images of **every** plate, and
  returns the one plate's. **`buf` holds what the read kept: about 15 KB per image, so
  `Some(n)` needs about 50 KB, and `None` needs the whole front's images, 35 to 40 KB per
  plate of the file.** One FTPS read, which stops in the file's front section (about
  50 KB) and so ends the session. Over the file tunnel `Some(n)` makes three `SUB_FILE`
  requests (one per image, the path being `<file path>#Metadata/plate_<N>.png` and so
  on), and a file with no listed `path` (one [`upload_file`](#printerclient) returned
  addressed by name) can't be read this way. `None` has no `SUB_FILE` source for the
  G-code plate list, so the file's front is downloaded and the rest cancelled
  (`TASK_CANCEL`, which leaves the session working).

  # Errors

  As [`read_project`](#printerclient); a plate's images that don't fit `buf` are
  [`Error::InvalidArgument`](../error/index.md#error).

- <span id="superprinterclient-printer-clock-reading"></span>`fn printer_clock_reading(&self) -> Option<PrinterClockReading>` — [`PrinterClockReading`](#printerclockreading)

  The printer's clock as this FTPS session's probe read it, or `None` when it hasn't.

  Call it after a [`list_folder`](#printerclient) or
  [`list_folder_each`](#printerclient) with
  [`with_printer_clock_probe`](#printerclient) on, and keep the result to
  hand back with [`set_printer_clock_reading`](#printerclient): the
  reading here ends with the session, and a stopped read ends one. `None` without an FTPS
  session, on one that has ended, before the probe ran, when it failed, after
  [`with_timer`](#printerclient) until the session probes again, and when a supplied
  reading made it unnecessary. See [`PrinterClockReading`](#printerclockreading) for when a kept one is valid.

- <span id="superprinterclient-set-printer-clock-reading"></span>`fn set_printer_clock_reading(&mut self, reading: Option<PrinterClockReading>)` — [`PrinterClockReading`](#printerclockreading)

  Has FTPS listings rebuild missing years against `reading`, advanced to now, instead of probing or using the host's clock; `None` clears it.

  Takes precedence over [`with_printer_clock_probe`](#printerclient): with a
  reading set, no listing probes, so nothing is written to the card. Kept across FTPS
  sessions until replaced, cleared, or the client is given a new timer
  ([`with_timer()`](#printerclient)).

  **You own the reboot rule.** The printer's clock restarts on every boot, so clear the
  reading when the printer may have rebooted, or listings rebuild years against a stale
  clock with no sign of it. See [`PrinterClockReading`](#printerclockreading), which also says which client a
  reading is valid on. A reading that is later than this client's timer, so taken on
  another timer, is logged, cleared and not used.

- <span id="superprinterclient-set-fan-speed"></span>`async fn set_fan_speed(&mut self, fan: FanTarget, speed_percent: u8) -> Result<CommandHandle, Error>` — [`FanTarget`](../types/control/index.md#fantarget), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the speed of a targeted onboard fan as a percentage (0 to 100) [REF-CLIM-FANS].

  Translates the percentage to the 0-255 PWM range of `M106`, on the fan's own port
  ([`FanTarget::write_port`](../types/control/index.md#fantarget)).

  On a model with airduct modes, the current mode can hold a fan off or under firmware
  control, and the firmware then ignores the `M106`. This method does not check that;
  `AirductCollection::fan_control` answers it.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when this model doesn't have the fan.

- <span id="superprinterclient-set-led"></span>`async fn set_led(&mut self, node: LedNode, turn_on: bool) -> Result<CommandHandle, Error>` — [`LedNode`](../types/control/index.md#lednode), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns an LED fixture on or off [REF-MQTT-LIFECYCLE].

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when the printer's own `lights_report` shows it lacks `node`
  (see `Capabilities::light_support`).
  Before a full status report has listed the printer's lights, every node is allowed.

- <span id="superprinterclient-set-airduct-mode"></span>`async fn set_airduct_mode(&mut self, mode: AirductMode) -> Result<CommandHandle, Error>` — [`AirductMode`](../mqtt/commands/hardware/index.md#airductmode), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Configures the active climate airduct damper mode [REF-MQTT-LIFECYCLE].

  Supported on models with controllable airduct dampers (H2 series, P2S, X2D).

- <span id="superprinterclient-set-air-purifier-gear"></span>`async fn set_air_purifier_gear(&mut self, gear: PurifierGear) -> Result<CommandHandle, Error>` — [`PurifierGear`](../mqtt/commands/hardware/index.md#purifiergear), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the air purifier (APS) gear.

  Refused unless the printer has reported the accessory fitted (`print.aux` bit 37, see
  `air_purifier_present()`), so poll telemetry after
  connecting first.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when `aux` bit 37 is clear, or when no `aux` has been reported.

- <span id="superprinterclient-set-clock"></span>`async fn set_clock(&mut self, unix_seconds: u64, micros: u32, utc_offset_minutes: i32) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the printer's clock, as BambuStudio does on every connection.

  The caller supplies the time, since `no_std` targets have no wall clock; `micros` is the
  part past `unix_seconds` and `utc_offset_minutes` the offset in effect at that time,
  daylight saving included. Not sent automatically on connect. Sends BambuStudio's `src`
  (`1`, the only documented value) and `path` `2` (LAN only).

  A LAN-only printer with no route to an NTP server otherwise keeps whatever clock it has,
  and that clock stamps `hms[].ts_unix`, which `reference/07_diagnostics_hms.md` §7.1 says
  is not guaranteed UTC.

  The command isn't ack-correlated: BambuStudio ignores an `err_code` in the reply
  (`MachineObject::parse_json`), so a printer that doesn't support it may answer with an
  error. Which firmware honours it is unrecorded.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when `micros` is 1,000,000 or more, or `utc_offset_minutes` is
  outside -12:00 to +14:00.

- <span id="superprinterclient-set-buzzer-mode"></span>`async fn set_buzzer_mode(&mut self, mode: BuzzerMode) -> Result<CommandHandle, Error>` — [`BuzzerMode`](../types/control/index.md#buzzermode), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Modifies active alarm or attention chime parameters on the physical buzzer module [REF-MQTT-LIFECYCLE].

  Supported on models with a physical fire alarm buzzer (H2 series).

- <span id="superprinterclient-job-file"></span>`async fn job_file(&mut self) -> Result<Option<PrinterFile>, Error>` — [`PrinterFile`](#printerfile), [`Error`](../error/index.md#error)

  Returns the running job's `.3mf` on the printer's storage, or `None` when it can't be found exactly.

  **The `url` of the start command the printer echoed for this job decides the route**, when
  this client saw one:

  - **On the card** (`ftp://<path>`, or `file://<card mount>/<path>`, the mount being the
    model's own, `/sdcard` or `/media/usb0`): the file is at `/<path>` and FTPS confirms it, on
    every model. A `SIZE` request gives its size; a file that isn't there is `None`, not an
    error. **No tunnel request is made**, even on a printer that serves the tunnel.
  - **On internal storage** (`brtc://emmc/<name>`, or `file:///userdata/...`): FTPS can't
    reach it. On a printer that serves the file tunnel (with
    [`.with_file_tunnel()`](#printerclient) configured, and no failed connect since
    the last MQTT connection), one `LIST_INFO` lists the internal models only, and the file
    whose name matches is the job's: exactly one match is returned, none or several is `None`
    (the name alone can't pick between two). A storage answering `17` is `None`. Without the
    tunnel the result is `None`; FTPS is never tried. The session is left open (close it with
    [`disconnect_file_tunnel()`](#printerclient)). Not yet run against a printer.
  - **Any other `url`, or no start command seen**: the job's name is the start command's
    `file`, or a bare `.3mf` `gcode_file`. On a tunnel printer one `LIST_INFO` per storage
    lists the models, external then internal (a storage answering `17` is skipped), and the
    name decides as above. That finds a file in a folder of your own, which FTPS can't. On any
    other printer, and when the tunnel fails to connect, the path is `/` followed by a bare
    `.3mf` `gcode_file` and `SIZE` confirms it. An unrecognised `url` names no path, so it
    gives `None` over FTPS.

  The FTPS rule covers every file Bambu Studio and OrcaSlicer send, which go to the card
  root (`url: "ftp://<name>"`), and a print started from the printer's screen of a file at
  the root. **A file placed in a folder by hand** and printed from the screen reports only
  its bare name (the P1S screen lists every folder but `cache` flattened into one list), so
  it gives `None`, unless a *different* file of the same name sits at the root: that one is
  returned, and its images are not the job's. `reference/02_ftps.md` [REF-FTPS-OPS] has the
  capture. The no-start fallback runs only when `gcode_file` is a bare `.3mf` name: a path
  such as X1 firmware's `/data/Metadata/plate_1.gcode`, or the H2C's
  `/data/Metadata/plate_<N>.gcode`, is `None`.

  After `SIZE`, an `MDTM` request gives the file's modification time with an explicit year
  ([`FileTime::Calendar`](files/index.md#filetime) with `year_inferred: false`), or [`FileTime::Unknown`](files/index.md#filetime) on firmware
  without `MDTM`. No directory is listed. Pass the result to
  [`read_plate_images`](#printerclient) or any other call taking a [`PrinterFile`](#printerfile).

  A card `url` on a client with no FTPS configured (only `.with_file_tunnel()`) takes the
  name lookup of the last case instead, so such a client still finds a card job through the
  tunnel.

  # Errors

  Whatever connecting FTPS or the `SIZE` and `MDTM` requests return, except the `550` of a
  missing file from `SIZE`. On the tunnel routes, a tunnel listing's error other than `17`
  (a refusal, or a transport failure, which closes the session).

- <span id="superprinterclient-read-running-job-images"></span>`async fn read_running_job_images<'b>(&mut self, buf: &'b mut [u8]) -> Result<JobImages<'b>, Error>` — [`JobImages`](#jobimages), [`Error`](../error/index.md#error)

  Reads the running job's plate images into `buf`, through the file tunnel where the printer serves it and over FTPS otherwise.

  The tunnel route asks the printer for `Metadata/plate_<N>.png`,
  `Metadata/plate_<N>_small.png` and `Metadata/pick_<N>.png` of the running job by name
  (`mem:/16`, the read Bambu Studio's skip-objects dialog makes), so it needs no file path
  and reaches internal storage. It is taken when
  [`Capabilities::file_tunnel_support`](capabilities/index.md#capabilities) allows,
  `.with_file_tunnel()` is configured, and [`job_plate`](telemetry/index.md#telemetry) knows the plate.
  The session is disconnected afterwards, so no TLS session lingers; that includes a session
  the caller had opened with [`file_tunnel()`](#printerclient). This route never learns
  the job's file, so [`JobImages::file`](job/index.md#jobimages) is `None`.

  The file route ([`job_file`](#printerclient), then
  [`read_plate_images`](#printerclient) with [`job_plate`](telemetry/index.md#telemetry)'s
  plate; `job_file` routes by the start command's `url`, and `read_plate_images` follows the
  file it returns) is used otherwise, and also when the tunnel fails to connect, fails mid-read, or has
  none of the images. A failed connect is remembered until the next MQTT connection, so a
  printer that ignores the tunnel costs its 8 s handshake timeout once rather than on every
  call. Without a plate from `job_plate`, the plate comes from the file when it holds G-code
  for exactly one plate ([`PlateSource::ProjectFile`](job/index.md#platesource)), and otherwise every image is `None`.
  With no job file on the card either, every image is `None`.

  The tunnel route has not been run against a printer that serves the tunnel; see
  `reference/08_file_service.md`.

  # Errors

  Those of the file route, when it runs: [`job_file`](#printerclient)'s and
  [`read_plate_images`](#printerclient)'.

- <span id="superprinterclient-send-gcode"></span>`async fn send_gcode(&mut self, gcode_line: &str) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends a G-code command with model-aware safety validation.

  Rejects, without sending anything, G-code that is unsafe on the active model: partial-axis
  homing on bed-on-Z platforms, heater targets above the model's nozzle/bed/chamber ceilings,
  and any chamber-heater command on a model without one — see
  [`ModelQuirks::validate_gcode`](../quirks/index.md#modelquirks) for the exact
  rules. Nothing is clamped, and relative moves are not bounded. The bed ceiling uses the
  same mains region as [`set_bed_temperature()`](#printerclient). Use
  [`send_gcode_raw()`](#printerclient) to bypass validation when you need unchecked
  access.

  # Example

  ```rust,ignore
  // Turn on the part cooling fan at 100%
  printer.send_gcode("M106 P1 S255").await?;

  // This will be rejected on CoreXY printers (unsafe partial homing):
  // printer.send_gcode("G28 Z").await?;  // -> Err(ModelMismatch)
  // And on an A1 Mini (80°C bed ceiling):
  // printer.send_gcode("M140 S100").await?;  // -> Err(ModelMismatch)
  ```

- <span id="superprinterclient-send-gcode-raw"></span>`async fn send_gcode_raw(&mut self, gcode_line: &str) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Dispatches a raw G-code string without model safety checks [REF-MOTO-GCODE].

  Returns the [`CommandHandle`](command/index.md#commandhandle) of the published `gcode_line` command.

- <span id="superprinterclient-home-all"></span>`async fn home_all(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Homes every axis with a bare `G28`, the firmware's own safe parking sequence [REF-MOTO-GCODE].

  The right call on every model. On bed-slingers (A1, A1 Mini, A2L) a targeted
  [`home_z_only()`](#printerclient) is also available.

- <span id="superprinterclient-home-z-only"></span>`async fn home_z_only(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Homes only Z (`G28 Z`) — refused on bed-on-Z models [REF-MOTO-GCODE].

  **Bed-on-Z models** (X1, X2D, P1, H2, P2S series) must be homed with a bare `G28`
  ([`home_all()`](#printerclient)), which runs the firmware's toolhead parking sequence.
  `G28 Z` skips it and risks driving the bed into a misplaced toolhead, so those models get
  [`Error::ModelMismatch`](../error/index.md#error) and nothing is sent. Bed-slingers (A1, A1 Mini, A2L) accept it.

- <span id="superprinterclient-move-relative"></span>`async fn move_relative(&mut self, axis: Axis, distance: f32, feedrate: Option<u32>) -> Result<Option<CommandHandle>, Error>` — [`Axis`](../quirks/index.md#axis), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Dispatches a manual relative axis movement block.

  **Relative Axis Movement Safety [REF-MOTO-GCODE]:**
  Each move is capped client-side at the axis's travel in the model's
  [`build_volume()`](../quirks/index.md#modelquirks) — a bound on one command's
  distance, not position-aware crash prevention, since the printer reports no absolute axis
  position over MQTT. A Z move is additionally wrapped in reference-mode push/pop
  (`M1002 push_ref_mode` / `M1002 pop_ref_mode`) to prevent frame shifting, inside
  BambuStudio's `M211 S` / `M211 X1 Y1 Z1` … `M211 R` save-enable-restore of the
  soft-endstop state. Per real H2D hardware testing (bambuddy #2579, confirmed 2026-07-16)
  firmware does not enforce software travel limits on G-code received over MQTT regardless
  of `M211` state — it is not a source of crash protection here.

  A `distance` of exactly `0.0` is a no-op: no G-code is sent to the printer, and this
  returns `Ok(None)`.

  `feedrate` is in mm/min. `None` sends the model's

  device-panel jog speed, 3000 for X and Y and 900 for Z. `Some(f)` is sent as given, bounded
  by [`max_feedrate(axis)`](../quirks/index.md#modelquirks), the first (normal-mode)
  `machine_max_speed_x`/`_y`/`_z` of the model's BambuStudio machine profile times 60.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when `distance` is non-finite or exceeds the axis's travel, or
  when an explicit `feedrate` exceeds
  [`max_feedrate(axis)`](../quirks/index.md#modelquirks). Nothing is sent.

  [`Error::InvalidArgument`](../error/index.md#error) when `feedrate` is `Some(0)`.

- <span id="superprinterclient-extrude"></span>`async fn extrude(&mut self, length: Option<f32>, feedrate: Option<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Dispatches a manual relative extrusion command sequence [REF-GCODE-EXTRUDE].

  Configures the active extruder drive gear to relative mode (`M83`) and feeds `length` mm
  of filament at `feedrate` mm/min (`M83\nG0 E<length> F<feedrate>`). A negative `length`
  retracts.

  **Two commands, chosen by firmware payload format**, as BambuStudio does
  (`StatusPanel::on_axis_ctrl_e_down_10`, `run_extrude`): a printer whose telemetry shows
  `is_enable_np` (`PrinterTelemetry::reports_np_payload`:
  `cfg`, `fun`, `aux` and `stat` all present) gets the MQTT `set_extrusion_length`
  (`MachineObject::command_extruder_control`, `DeviceManager.cpp`), anything else the
  G-code above. bambuddy sends the G-code to every model; where the two disagree
  BambuStudio is the authority. The np path is unverified on hardware.

  The selector is `is_enable_np` alone, not
  `reports_np_format` as for
  [`scan_rfid`](#printerclient), because Studio's extrude branch does not read
  `is_enable_ams_np`. It also defaults the other way while unknown: Studio's `is_enable_np`
  is false until a report sets it, so before any `push_status` has been seen (or when one
  lacked the probe) this sends G-code, where `scan_rfid` sends `ams_get_rfid`. Call
  [`poll_telemetry()`](#printerclient) first on np firmware.

  On the np path `set_extrusion_length` carries whole millimetres (`(int)val` in Studio),
  so a fractional `length` is truncated toward zero, and a `length` under 1 mm in magnitude
  is refused. It carries no feedrate: an explicit `feedrate` is still validated but not
  sent, and the firmware picks the speed. `extruder_index` is the active extruder, or 0
  when no extruder state is cached.

  `None` takes BambuStudio's extrude button values: 10 mm at 900 mm/min. Studio's "down"
  button sends `Ctrl_Axis("E", 1.0, 10.0, 900)` and its "up" button -10
  (`StatusPanel::on_axis_ctrl_e_down_10` / `on_axis_ctrl_e_up_10`, and `run_extrude` in
  `DeviceWeb/ViewModels/DevicePage/ControlPanel/ViewModelActions.cpp`), which
  `DevAxis::Ctrl_Axis` (`DeviceCore/DevAxisCtrl.cpp`) formats as `M83 \nG0 E%0.1f F%d\n`.
  There is no cap on the length's magnitude, as upstream has none. An explicit `feedrate` is
  bounded by
  [`max_extrude_feedrate()`](../quirks/index.md#modelquirks), the model's
  `machine_max_speed_e` times 60.

  Like BambuStudio, this refuses a nozzle below 170 °C (`TEMP_THRESHOLD_ALLOW_E_CTRL` in
  `StatusPanel.cpp`), judged on the last-known temperature of the active extruder. With no
  temperature seen yet it logs a warning and proceeds, as it does for unhomed axes; once
  extruder entries are reported, an active extruder with no readable temperature is refused
  instead. Wait for
  `has_full_report()` first so that every check
  here has something to read.

  On a P3C or H3C a hotend swap can leave that temperature at the parked hotend's for a
  while, so there this also refuses while the mounted hotend's own `device.nozzle.info`
  entry (`id` 0) reports less than 170 °C, whatever the extruder's says. An entry that is
  missing or has no temperature changes nothing. Poll after a swap: until a report describes
  the new hotend, both readings can be the old one's.

  `run_extrude` additionally lets a Bowden extruder with no filament loaded through; this
  does not.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when `length` is non-finite or exactly `0.0`, or when
  `feedrate` is `Some(0)`, or, on the np path, when `length` truncates to 0 mm.

  [`Error::ModelMismatch`](../error/index.md#error) when an explicit `feedrate` exceeds the model's maximum, or when
  the nozzle is below 170 °C. The message says which reading was too low. Both are the last
  reported, so once the nozzle is hot, poll until a newer report has arrived, with
  [`request_pushall()`](#printerclient) if none comes by itself.

  [`Error::InvalidState`](../error/index.md#error) while the last-known telemetry shows the printer switching
  extruders, on either path: no extruder is active then, and BambuStudio's buttons refuse
  too. Also while `device.extruder.state` is unreadable, the reported extruder entries give
  no temperature for the active one, or the flat `nozzle_temper` that would be judged was
  sent unreadable. On a rack printer, also while the flat `nozzle_temper` is all that was
  reported: it can be a parked hotend's. Poll and retry.

  Nothing is published on any error.

- <span id="superprinterclient-retract"></span>`async fn retract(&mut self, length: Option<f32>, feedrate: Option<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Retracts `length` mm of filament: [`extrude()`](#printerclient) with a negative length.

  The sign of `length` is ignored: `Some(10.0)` and `Some(-10.0)` both send -10, so this
  never extrudes. `None` takes BambuStudio's retract button values: 10 mm at 900 mm/min,
  the "up" button's `Ctrl_Axis("E", 1.0, -10.0, 900)` (`StatusPanel::on_axis_ctrl_e_up_10`).
  Everything else is `extrude`'s: the length and feedrate checks, the feedrate default and
  bound, the cold-nozzle refusal, and `set_extrusion_length` on np firmware.

  # Errors

  Every error [`extrude()`](#printerclient) returns. Nothing is published on any error.

- <span id="superprinterclient-wait-for-homing"></span>`async fn wait_for_homing(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Blocks until a `G28` homing cycle observed via telemetry has completed.

  Standalone — does not require this client to have issued [`home_all()`](#printerclient).
  Resolves correctly whether homing was triggered by this client, the touchscreen, slicer
  software, or another `PrinterClient` instance, since it only relies on `home_flag`
  telemetry observed via [`poll_telemetry()`](#printerclient).

  Only resolves successfully after observing a not-all-homed `home_flag` reading
  followed by an all-homed reading: an already-homed printer at call time does not
  resolve instantly, and a call where nothing ever homes times out rather than
  returning early. A not-all-homed reading already cached from this connection counts.

  Returns [`Timeout`](https://docs.rs/tokio/latest/tokio/time/timeout/struct.Timeout.html) after [`HOMING_WAIT_TIMEOUT`](#homing-wait-timeout), independent of the command
  timeout. It waits through [`poll_telemetry_until()`](#printerclient), so that
  holds on a link that answers pings and publishes nothing. A link that delivers nothing at
  all fails earlier, with [`Error::Network`](../error/index.md#error) (`TimedOut`) after about 30 s. Without a real
  clock the wait ends after 200 messages instead of after a time.

- <span id="superprinterclient-pause-print"></span>`async fn pause_print(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Pauses the currently active print job [REF-MQTT-LIFECYCLE].

  Deliberately **not** state-gated, unlike [`skip_objects`](#printerclient). Pausing an
  idle printer is a firmware no-op rather than a misdirected command, neither BambuStudio
  nor bambuddy gates this on `gcode_state`, and the CLI's `probe` sends it while idle on
  purpose to document what the firmware does. See `stop_print` for the staleness argument
  that applies to any cache-backed gate on this path.

- <span id="superprinterclient-resume-print"></span>`async fn resume_print(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Resumes a paused print job [REF-MQTT-LIFECYCLE].

  Not gated on `gcode_state`, on the same terms as [`pause_print`](#printerclient), but a
  job that may only be resumed at the printer, such as a laser job, is refused, as
  BambuStudio does (`MachineObject::check_resume_condition`). The printer says so in
  `print.job_attr` (`PrinterTelemetry::job_attr`),
  read from the telemetry cache. **Poll telemetry first**, until
  `has_full_report()`: before a report carries
  `job_attr` the resume is sent, and whether the firmware refuses it itself is unrecorded.

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when the job may only be resumed at the printer. Nothing is
  published.

- <span id="superprinterclient-stop-print"></span>`async fn stop_print(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Aborts/cancels the currently running print job queue [REF-MQTT-LIFECYCLE].

  Deliberately **ungated**, unlike [`skip_objects`](#printerclient). A state gate reads
  the *cached* `gcode_state`, which is only as fresh as the last
  [`poll_telemetry()`](#printerclient); a caller that has not polled since before the
  job started holds a stale `IDLE`. Refusing an abort on a stale reading would leave the
  printer running while reporting the stop as rejected — the wrong direction to fail for
  the abort path. Stop is idempotent, so a no-op stop costs nothing on the other side.

  To stop while another channel is busy, such as during a file download, use the MQTT view
  from [`channels()`](#printerclient) and send the stop through the view you read
  telemetry from. Await the send in full: a publish cancelled part-way may not go out, so
  put any timeout on [`await_ack()`](#printerclient) instead.

  It stops whatever is running. To stop a calibration and nothing else, use
  [`cancel_calibration`](#printerclient).

- <span id="superprinterclient-cancel-calibration"></span>`async fn cancel_calibration(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Stops a calibration run, refusing when the printer reports that a print is running instead.

  Publishes the same `stop` as [`stop_print`](#printerclient), since the printer has no
  separate command. The difference is the refusal: a calibration can finish, and a print can
  start from elsewhere, while a "Cancel calibration" prompt is up. A calibration reports
  `print_type` `"system"`; a print reports `"local"` or `"cloud"`. [REF-MQTT-LIFECYCLE]

  Anything unknown still sends the stop, so a running calibration is not left going on
  missing telemetry. That covers a print state or `print_type` not reported on the current
  connection, and a `print_type` of `"idle"` with a busy print state: the printer goes back
  to `"idle"` between jobs, so it says nothing about the new one. **So this can't protect
  every print:** poll telemetry first, until
  `has_full_report()`.

  A calibration would be refused by mistake if its busy print state arrived before its
  `print_type` while the cache still held `"local"` or `"cloud"` from the previous job. No
  P1S capture shows that: `print_type` arrived with the busy state or before it, and went
  back to `"idle"` in the report that ended the job. Other models are unchecked. If it
  happens, the next report carrying `print_type` clears it, and `stop_print` always sends.

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when the current connection reported both a busy print state
  (`PrintStatus::is_busy`) and the `print_type` of
  another job. Nothing is published.

- <span id="superprinterclient-clear-print-error"></span>`async fn clear_print_error(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Clears active error codes from the printer's diagnostic fault register [REF-MQTT-LIFECYCLE].

- <span id="superprinterclient-ignore-error-and-resume"></span>`async fn ignore_error_and_resume(&mut self, error_code: impl Into<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Ignores `error_code` and resumes the paused print (the error dialog's "Ignore and resume").

  Sends `ignore`, which skips the firmware's next re-check of that one fault. A plain
  [`resume_print`](#printerclient) means "fixed it, re-check", so a fault such as a wrong
  build plate is re-detected and pauses the print again a second later (bambuddy #1869).
  `error_code` is the `print_error` register value: pass the
  `DecodedPrintError` from
  `active_fault()`, or its raw `code`. The cached `job_id` is echoed
  back, or an empty string before any telemetry carried one. [REF-MQTT-LIFECYCLE]

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when the job may only be resumed at the printer, as for
  [`resume_print`](#printerclient). Nothing is published.

- <span id="superprinterclient-resume-print-after-error"></span>`async fn resume_print_after_error(&mut self, error_code: impl Into<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Resumes naming the fault being answered — BambuStudio's error-dialog form of `resume`.

  An opt-in alternative to [`resume_print`](#printerclient), which stays the default:
  bambuddy sends the plain shape from its own error dialog and has it confirmed on H2D/H2S.
  Takes the same `error_code` and cached `job_id` as
  [`ignore_error_and_resume`](#printerclient). [REF-MQTT-LIFECYCLE]

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when the job may only be resumed at the printer, as for
  [`resume_print`](#printerclient). Nothing is published.

- <span id="superprinterclient-stop-print-after-error"></span>`async fn stop_print_after_error(&mut self, error_code: impl Into<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Stops naming the fault being answered — BambuStudio's error-dialog form of `stop`.

  An opt-in alternative to [`stop_print`](#printerclient), on the same terms as
  [`resume_print_after_error`](#printerclient). [REF-MQTT-LIFECYCLE]

- <span id="superprinterclient-dismiss-error"></span>`async fn dismiss_error(&mut self, error_code: impl Into<u32>, scope: IdleIgnoreScope) -> Result<CommandHandle, Error>` — [`IdleIgnoreScope`](../mqtt/commands/control/index.md#idleignorescope), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Dismisses a non-pausing warning without resuming anything (`idle_ignore`).

  `scope` dismisses this occurrence or suppresses the warning permanently.
  [REF-MQTT-LIFECYCLE]

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when the job may only be resumed at the printer, as for
  [`resume_print`](#printerclient): BambuStudio applies the same check to this command.
  Nothing is published.

- <span id="superprinterclient-close-error-dialog"></span>`async fn close_error_dialog(&mut self, error_code: impl Into<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Closes the `print_error` dialog on the printer's own screen (`system.uiop`).

  Separate from [`clear_print_error`](#printerclient), which clears the error
  latch but leaves the on-screen dialog; BambuStudio sends this once whenever its own copy
  of the dialog closes. [REF-MQTT-LIFECYCLE]

- <span id="superprinterclient-refresh-nozzle"></span>`async fn refresh_nozzle(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Asks the printer to re-read its nozzle information (`refresh_nozzle`) [REF-MQTT-LIFECYCLE].

- <span id="superprinterclient-disable-air-purification"></span>`async fn disable_air_purification(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns off air purification (`close_air_filt`), the error dialog's "disable purification" [REF-MQTT-LIFECYCLE].

- <span id="superprinterclient-auto-stop-ams-drying"></span>`async fn auto_stop_ams_drying(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends `auto_stop_ams_dry`, the error dialog's "stop drying" [REF-MQTT-LIFECYCLE].

  A different command from [`stop_drying`](#printerclient), which sends
  `ams_filament_drying` for one unit. Whether the two are equivalent is not known, so this
  is offered alongside it rather than in place of it.

- <span id="superprinterclient-set-print-speed"></span>`async fn set_print_speed(&mut self, level: PrintSpeed) -> Result<CommandHandle, Error>` — [`PrintSpeed`](../types/control/index.md#printspeed), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Dynamically scales maximum velocity and acceleration limits during an active print [REF-MQTT-LIFECYCLE].

- <span id="superprinterclient-skip-objects"></span>`async fn skip_objects(&mut self, object_ids: Vec<u32>) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Bypasses rendering of specific objects within an active multi-model print job [REF-MQTT-LIFECYCLE].

  `object_ids` are `identify_id` values from the `slice_info.config` inside the **currently
  loaded** job's 3MF. They reference nothing when no job is loaded, which is why this is
  gated more tightly than [`pause_print`](#printerclient).

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when `object_ids` is empty — that would publish an empty
  `obj_list`, a command that cannot skip anything.

  [`Error::InvalidState`](../error/index.md#error) unless the cached print state is `Running` or `Paused` (or not yet
  observed). This follows bambuddy, which gates on exactly those two
  (`bambu_mqtt.py`). Pausing to inspect a failed part, skipping it, then resuming is a
  legitimate workflow, so `Paused` belongs alongside `Running`.

  Deliberately **not** gated on `xcam.allow_skip_parts`: that field reads `false` in every
  capture, including hardware the vendor documents as supporting the feature, so gating on
  it would break skip-objects outright. bambuddy parses it and likewise does not gate on it.

- <span id="superprinterclient-start-calibration"></span>`async fn start_calibration(&mut self, options: CalibrationOption) -> Result<CommandHandle, Error>` — [`CalibrationOption`](../types/control/index.md#calibrationoption), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Triggers automated physical calibration routines on the printer chassis [REF-MQTT-LIFECYCLE].

  Use `CalibrationOption` flags combined with `|` to select routines:
  ```rust,ignore
  client.start_calibration(
      CalibrationOption::BED_LEVELING | CalibrationOption::VIBRATION_COMPENSATION
  ).await?;
  ```

  The returned [`CommandHandle`](command/index.md#commandhandle) tracks the published command, not a completion signal, but
  the run is observable while it happens (verified on a P1S, firmware `01.10.00.00`):

  - `print_progress()` tracks it.
    `percent` ramps 0 to 100 and `remaining_secs` counts down. This is one aggregate bar
    across the whole sweep — a single-routine run spans the same full range as a
    multi-routine one, so per-routine progress cannot be derived from it.
  - Per-routine boundaries come from
    [`current_stage()`](../types/telemetry/index.md) and
    [`stage_queue()`](../types/telemetry/index.md), which decode
    `stg_cur`/`stg` into [`PrintStage`](../types/telemetry/index.md). Both wire
    fields arrive in incremental pushes, so this tracks in real time.
  - A [`PrintStage::Idle`](../types/telemetry/index.md) mid-run is normal:
    after the last queued stage finishes it reads idle for the rest of the run while
    `percent` keeps climbing. Completion is `gcode_state`/`percent`, never the stage.
  - A calibration run is distinguishable from a user print by `print_type == "system"`
    with `subtask_name == "auto_cali_for_user_param.gcode"`; `layer_num`/`total_layer_num`
    stay 0 and are meaningless here.

  # Unsupported routines

  The firmware accepts every option bit, acknowledges the command `"result": "success"`,
  and silently queues nothing for a routine the hardware doesn't run — so the wire never
  reports the skip. This method masks the request against
  [`supported_calibration()`](../quirks/index.md#modelquirks)
  instead of trusting that ack: unsupported routines are dropped with a `log::warn!` and the
  remaining routines still run.

  **Vibration compensation (bit 2) is kept on every model.** Both upstreams send the bit
  for any model: BambuStudio's calibration dialog offers Vibration Compensation with no
  model gate (`Calibration.cpp`, gates at `:225-260`), and bambuddy's
  `start_calibration` (`bambu_mqtt.py`) sets it unconditionally (#358). This is
  separate from the print job's `vibration_cali` field, which
  [`start_print`](#printerclient) sends as `false` by default on every model (#375).

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when *none* of the requested routines are supported on this
  model, since that request would otherwise be a silent no-op reported as success. A
  partially-supported request is not an error — it proceeds with whatever the model runs.

  [`Error::InvalidState`](../error/index.md#error) while the printer is busy. Nothing is published:

  - A job is preparing, slicing, running or paused
    (`PrintStatus::is_busy`), another calibration
    included. BambuStudio disables its Calibration button then (`StatusPanel::update_cali`);
    what the firmware does with a calibration sent during a print is not known.
  - Filament is loading or unloading, or a cold pull is running, as for
    [`start_print`](#printerclient). BambuStudio doesn't check this one: bambino refuses
    because a calibration moves the toolhead.

  A state that hasn't been reported on the current connection doesn't refuse the run, so
  poll telemetry after connecting. To stop a run, use
  [`cancel_calibration`](#printerclient).

  Wire observations are P1S firmware `01.10.00.00`. See `reference/03_mqtt_telemetry.md`
  for the wire detail and stage-ID mapping.

- <span id="superprinterclient-start-print"></span>`async fn start_print(&mut self, config: &PrintJobConfig) -> Result<PrintStarted, Error>` — [`PrintJobConfig`](../mqtt/commands/print_job/index.md#printjobconfig), [`PrintStarted`](#printstarted), [`Error`](../error/index.md#error)

  Submits a `.3mf` print job from MicroSD storage for execution [REF-MQTT-LIFECYCLE].

  The model's quirks engine gates `nozzle_offset_cali`: it resolves the default when the
  config left it `None`, and forces it off on a single-nozzle model even if the caller set
  it explicitly.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when the config sets
  [`pa_profile_shared_by_type`](../mqtt/commands/print_job/index.md#printjobconfig) and
  `Capabilities::pa_mode_support` does not
  allow it. BambuStudio offers the switch only on a printer reporting that support.

  [`Error::ModelMismatch`](../error/index.md#error) when flow calibration is `CalibrationMode::Auto` and
  `Capabilities::pa_calibration_auto_support`
  does not allow it. BambuStudio offers Auto only where it does.

  [`Error::ModelMismatch`](../error/index.md#error) when the config's [`sliced_for`](../mqtt/commands/print_job/index.md#printjobconfig) names
  a printer model this printer doesn't accept
  ([`ModelQuirks::accepts_sliced_for`](../quirks/index.md#modelquirks)), or
  says the file records none. Nothing is published. An A1 file started on a P1S commanded X
  -48.2 with the soft endstops off, and the printer made loud grinding noises (#657).
  [`PrintJobConfig::model_unchecked`](../mqtt/commands/print_job/index.md#printjobconfig) overrides it, with a `log::warn!`.

  **Supply the id when you have it**: take it from
  `PrinterFile::sliced_for` after
  [`upload_file`](#printerclient), or from
  [`ProjectRead::sliced_for`](../ftps/project/index.md) from
  [`read_project`](../ftps/project/index.md) on a local copy, and pass it to
  [`PrintJobConfig::sliced_for`](../mqtt/commands/print_job/index.md#printjobconfig).

  Without one, `start_print` looks it up on the printer. On a printer that serves the
  port-6000 file tunnel
  (`Capabilities::file_tunnel_support`;
  needs [`.with_file_tunnel()`](#printerclient)) it does what BambuStudio does: it
  lists the models on the file's storage (the card, or `emmc` for
  [`from_internal_storage`](../mqtt/commands/print_job/index.md#printjobconfig)), finds `job_filename`,
  and reads its `Metadata/slice_info.config` with `SUB_FILE`. The tunnel session is
  disconnected afterwards, including one the caller had opened with
  [`file_tunnel()`](#printerclient), as
  [`read_running_job_images`](#printerclient) does. **This tunnel read is not
  verified on hardware (#637).**

  **A printer without the tunnel (P1 and A1 series) reads the card file over FTPS**, from
  `/` + `job_filename`: the model named at the front of the file answers when a supported
  model carries that name. Otherwise, since FTPS has no `REST` and the slicers write
  `slice_info.config` after the G-code, this streams the file from the front until that
  member has passed, which takes about as long as downloading the file (nearly all of one
  that is mostly G-code) at FTPS throughput. The MQTT session is kept alive meanwhile.
  Only the wanted member is kept (see [`read_project`](#printerclient)), so it suits
  an embedded caller, and stopping the transfer ends the FTPS session; the next FTPS call
  reconnects. Internal storage isn't on FTPS, so it is refused here. **Supply
  [`sliced_for`](../mqtt/commands/print_job/index.md#printjobconfig) to skip the read.** Its timing on a printer is
  not verified (#717).

  Then it applies the same check. Any failure of the read (no tunnel connection, not
  listed or listed twice, no such member, unreadable, or the FTPS read failing) is an
  [`Error::ModelMismatch`](../error/index.md#error) naming the cause and both ways forward
  ([`sliced_for`](../mqtt/commands/print_job/index.md#printjobconfig) and
  [`model_unchecked`](../mqtt/commands/print_job/index.md#printjobconfig)), and nothing is published.

  [`Error::InvalidState`](../error/index.md#error), before anything is read, while the printer is busy. Nothing is
  published, and BambuStudio disables Send in each of these states:

  - A print is preparing, slicing, running or paused
    (`PrintStatus::is_busy`). A printer answers a second
    job with error `0500_4004`, and **an A1 Mini cancelled the running print** (bambuddy issue
    #2598).
  - Filament is loading or unloading, or a cold pull is running: main status `1` or `7` in
    bits 8-15 of `PrinterTelemetry::ams_status`.
    The print state stays idle or finished meanwhile. A P3C refused a job sent during a load.

  Poll telemetry until the state changes, then call again. A state that hasn't been reported
  doesn't refuse the job, and neither does one from before a reconnect, or held by a poisoned
  session that the send is about to redial. **So this can't catch every second job:** poll
  after connecting, and note that a printer can keep reporting `FINISH` for tens of seconds
  after it accepted a job (same issue).

  [`Error::InvalidState`](../error/index.md#error), before anything is read, on a printer with a hotend rack (H3C,
  P3C, H2C) while the last report says the rack is reading its hotends
  (`device.nozzle.state` reading count above 0) or its status (`device.holder.stat`) is
  neither idle nor unknown. Nothing is published. BambuStudio disables Send in both states
  (`SelectMachineDialog::CheckErrorRackStatus`). A rack that hasn't been reported doesn't
  refuse the job, and neither does a status or reading count from before a reconnect, or
  held by a poisoned session that the send is about to redial.

  [`Error::InvalidArgument`](../error/index.md#error), before anything is read, for a
  [`JobFileLocation::Card`](../mqtt/commands/print_job/index.md#jobfilelocation) job (what
  [`PrintJobConfig::new`](../mqtt/commands/print_job/index.md#printjobconfig) builds) whose `job_filename` is in a folder: its url would be
  `ftp://<path>`, which reaches only the card root (#765). Move the file to the root;
  [`PrintJobConfig::for_file`](../mqtt/commands/print_job/index.md#printjobconfig) also starts a folder file listed through the file tunnel,
  or over FTPS on a model whose card mount is known. Nothing is published.

  [`Error::ModelMismatch`](../error/index.md#error), before anything is read, for a
  [`for_file`](../mqtt/commands/print_job/index.md#printjobconfig) job in a card folder on a model whose
  [`card_mount_path`](../quirks/index.md#modelquirks) isn't known: its url would
  be `ftp://<path>`, which reaches only the card root (#765). Nothing is published.

  [`Error::InvalidArgument`](../error/index.md#error), before anything is read, when the job's AMS routing is
  unsafe to send. Nothing is published. BambuStudio keeps Send disabled until the mapping
  is valid (`SelectMachineDialog::update_show_status`; `DevMappingUtil::is_valid_mapping_result`,
  `DevMapping.cpp`: every filament must map to a tray the printer reports, an empty
  result is invalid, and there is no override). bambino refuses where it can tell:

  - the config has no mapping and did not choose [`external_spool`](../mqtt/commands/print_job/index.md#printjobconfig);
  - a [`with_ams_mapping_result`](../mqtt/commands/print_job/index.md#printjobconfig) mapping left a
    filament unmatched, while `config.ams` is still that mapping (no override: a mapping
    the user chose goes through [`with_ams_mapping2`](../mqtt/commands/print_job/index.md#printjobconfig));
  - a mapping, from any source, names a tray past its 32nd entry. An H3C or H2D sent more
    than 32 entries hangs at the start of the print. Unmapped entries past the 32nd are cut
    and the job is sent;
  - a mapping, from any source, maps nothing (every entry unmapped, or empty). The external
    spool is chosen with [`external_spool`](../mqtt/commands/print_job/index.md#printjobconfig).

  **A hand-picked mapping gets only the 32-entry and nothing-mapped checks and the
  slot-exists check below. One with some entries unmapped is sent:** an unmapped entry can't be told from a
  filament index the plate doesn't use, so the caller is responsible for covering every
  filament the plate uses.

  [`Error::InvalidState`](../error/index.md#error), also before anything is read, when telemetry can't confirm the
  routing. Poll telemetry (or `request_pushall`) first:

  - no AMS report has been received (a printer without an AMS still reports an empty one);
  - a mapped `ams_mapping2` entry names a unit and slot the report doesn't have, or an
    external spool the printer hasn't reported (`vt_tray` on a single-nozzle printer,
    `vir_slot` otherwise). The slot needn't hold filament, as in Studio's send;
  - [`external_spool`](../mqtt/commands/print_job/index.md#printjobconfig) was chosen and the printer reports
    no external spool.

  A flat [`with_ams`](../mqtt/commands/print_job/index.md#printjobconfig) mapping gets the first, the 32-entry and the
  "nothing mapped" checks only: a flat channel is a bare local slot with no unit, so this check can't
  match it to a reported tray.

  **Materials are checked only when the config asks.** A mapping that feeds a PETG filament
  from a tray of PLA, or from an empty tray, is otherwise sent. After the two checks above,
  a config that called
  [`require_matching_materials`](../mqtt/commands/print_job/index.md#printjobconfig) runs
  [`check_ams_mapping`](#printerclient)'s comparison, which does resolve a flat
  channel to its tray where it names one:

  - [`Error::InvalidArgument`](../error/index.md#error) when the filaments' plate isn't the plate of
    [`plate_gcode_path`](../mqtt/commands/print_job/index.md#printjobconfig), or that path isn't
    `Metadata/plate_<N>.gcode`.
  - [`Error::MappingMismatch`](../error/index.md#error) holding the blocking findings (an unmapped filament, a tray
    the printer doesn't report, an empty tray, a tray of another material). Nothing is
    published. BambuStudio's tray picker refuses these (`AmsMapingPopup::on_left_down`,
    `AmsMappingPopup.cpp`).

  The non-blocking findings (an external spool of another type, one spool shared by several
  kinds of filament, a flat channel that names no single tray) don't stop the job;
  BambuStudio asks the user to confirm the first two. They come back in
  [`PrintStarted::findings`](print/index.md#printstarted).

- <span id="superprinterclient-check-ams-mapping"></span>`fn check_ams_mapping(&self, filaments: &PlateFilaments, config: &PrintJobConfig) -> Result<Vec<MappingFinding>, Error>` — [`PlateFilaments`](../ftps/project/index.md#platefilaments), [`PrintJobConfig`](../mqtt/commands/print_job/index.md#printjobconfig), [`MappingFinding`](../ams/index.md#mappingfinding), [`Error`](../error/index.md#error)

  Compares a job's AMS mapping with the plate's filaments and the cached trays, returning every finding.

  Does what [`PrintJobConfig::require_matching_materials`](../mqtt/commands/print_job/index.md#printjobconfig) makes `start_print` do, without
  sending, and returns the warnings too. Each finding names a filament (1-based, as
  [`PlateFilament::id`](../ftps/project/index.md)) and what is wrong:
  `is_blocking` separates what BambuStudio refuses
  (an unmapped filament, a tray the printer doesn't report, an empty tray, a tray of another
  material) from what it only asks the user to confirm (an external spool of another type, one
  spool shared by several kinds of filament) or what couldn't be checked (a flat channel that
  names no single tray).

  The file's material is compared exactly with the tray's, folded as
  [`derive_ams_mapping`](#printerclient) folds it (`Sup.PLA` is `PLA-S`). A flat
  [`with_ams`](../mqtt/commands/print_job/index.md#printjobconfig) mapping is resolved to trays where its channel names
  one; `0..=3` with an AMS Lite on an A2L and a standard unit 0 both reported is ambiguous
  and reported as unresolved. Only the filaments in `filaments` are checked.

  A job that chose [`external_spool`](../mqtt/commands/print_job/index.md#printjobconfig) is every filament on
  the single-nozzle printer's external spool. **On a printer with more than one nozzle it
  returns no findings for that choice**, since no spool is named.

  # Errors

  [`Error::InvalidState`](../error/index.md#error) when no AMS report has been received. Poll telemetry (or
  `request_pushall`) first.

- <span id="superprinterclient-get-auto-nozzle-mapping"></span>`async fn get_auto_nozzle_mapping(&mut self, job: &PrintJobConfig, plate: &PlateFilaments, filament_sequence: &[u32], ams: &AmsMappingResult) -> Result<Option<Vec<i32>>, Error>` — [`PrintJobConfig`](../mqtt/commands/print_job/index.md#printjobconfig), [`PlateFilaments`](../ftps/project/index.md#platefilaments), [`AmsMappingResult`](../ams/auto_map/index.md#amsmappingresult), [`Error`](../error/index.md#error)

  Asks the printer's firmware which nozzle each filament of `plate` should use, as BambuStudio does before it sends a job to a printer with a nozzle rack.

  Returns the reply's `mapping`, one nozzle position per filament index, for
  [`PrintJobConfig::with_nozzle_mapping`](../mqtt/commands/print_job/index.md#printjobconfig). The call sequence for a rack printer:

  1. [`derive_ams_mapping`](#printerclient), for `ams`.
  2. `get_auto_nozzle_mapping`.
  3. [`PrintJobConfig::with_nozzle_mapping`](../mqtt/commands/print_job/index.md#printjobconfig) with the result.
  4. [`start_print`](#printerclient).

  **Single-source (BambuStudio's `DevNozzleMappingCtrl`) and unverified on hardware**: no
  reply was ever captured. BambuStudio keeps Send disabled until this reply comes back, and
  a `fail` reply blocks Send too. bambino doesn't enforce that: a job started without the
  mapping leaves the choice to the firmware. The cached AMS, external spool and
  `device.nozzle` telemetry are what the request reads, so poll telemetry first.

  Which request goes out follows `plate`: version 1 (the plate's nozzle groups) when
  [`dynamic_nozzle_map`](../ftps/project/slice_info/index.md#platefilaments) is set, else version 0 (the
  filament sequence, the AMS mapping and the hotends). `filament_sequence` is
  [`ProjectRead::filament_sequence`](../ftps/project/index.md)'s
  result for the plate, and only version 0 reads it. See [`AutoNozzleMappingRequest::v0`](../mqtt/commands/print_job/index.md#autonozzlemappingrequest) and
  [`AutoNozzleMappingRequest::v1`](../mqtt/commands/print_job/index.md#autonozzlemappingrequest) for what each sends.

  `Ok(None)` means the printer wasn't asked, or didn't answer with a mapping, and the job
  should go without one:

  - version 1 with no `<nozzle>` element on the plate;
  - version 0 with no nozzle on the right extruder, or an empty `ams` mapping;
  - a reply with no `mapping`, or an empty one (logged at `warn`).

  # Errors

  - [`Error::InvalidArgument`](../error/index.md#error) when this printer has no nozzle rack. Nothing is sent.
  - [`Error::ProtocolViolation`](../error/index.md#error) when the printer answers `result` `"fail"` or `"failed"`,
    carrying its `reason` and `errno`. The crate has no variant for a refused command that
    carries them, and the printer's reply is what broke the exchange.
  - [`Timeout`](https://docs.rs/tokio/latest/tokio/time/timeout/struct.Timeout.html) when no reply with this request's `sequence_id` arrives within
    [`set_command_timeout`](#printerclient).

- <span id="superprinterclient-request-auto-nozzle-mapping"></span>`async fn request_auto_nozzle_mapping(&mut self, job: &PrintJobConfig, plate: &PlateFilaments, filament_sequence: &[u32], ams: &AmsMappingResult) -> Result<Option<CommandHandle>, Error>` — [`PrintJobConfig`](../mqtt/commands/print_job/index.md#printjobconfig), [`PlateFilaments`](../ftps/project/index.md#platefilaments), [`AmsMappingResult`](../ams/auto_map/index.md#amsmappingresult), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends the `get_auto_nozzle_mapping` request without waiting, returning the handle that names it.

  Takes the same arguments as
  [`get_auto_nozzle_mapping()`](#printerclient) and builds the same request.
  `Ok(None)` when that method would send nothing.

  The reply arrives from [`poll_telemetry()`](#printerclient) as
  [`TelemetryEvent::Command`](types/index.md#telemetryevent) carrying this handle and the
  message. Decode the message with [`AutoNozzleMappingReply::from_reply`](../mqtt/commands/print_job/index.md#autonozzlemappingreply), then
  [`into_mapping()`](../mqtt/commands/print_job/index.md#autonozzlemappingreply) for the verdict. The event's
  [`CommandOutcome`](command/index.md#commandoutcome) is not that verdict.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) when this printer has no nozzle rack. Nothing is sent.

- <span id="superprinterclient-set-prompt-sound"></span>`async fn set_prompt_sound(&mut self, enable: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns prompt notification sounds on or off.

  Confirm with [`prompt_sound_enabled()`](telemetry/index.md#telemetry) after the settle
  window described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::prompt_sound_support`](capabilities/index.md#capabilities) is
  `false`.

- <span id="superprinterclient-set-auto-recovery"></span>`async fn set_auto_recovery(&mut self, enable: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns step-loss auto-recovery on or off.

  Confirm with [`auto_recovery_enabled()`](telemetry/index.md#telemetry) after the settle
  window described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::auto_recovery_support`](capabilities/index.md#capabilities) is
  `false`.

- <span id="superprinterclient-set-filament-backup"></span>`async fn set_filament_backup(&mut self, enable: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns AMS Filament Backup (auto-refill from a matching spool) on or off.

  Confirm with [`filament_backup_enabled()`](telemetry/index.md#telemetry) after the
  settle window described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::filament_backup_support`](capabilities/index.md#capabilities)
  is `false`.

- <span id="superprinterclient-set-filament-tangle-detect"></span>`async fn set_filament_tangle_detect(&mut self, enable: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns filament tangle detection on or off.

  Refused until the printer has reported support, so poll telemetry after connecting
  first. Confirm with
  [`filament_tangle_detect_enabled()`](telemetry/index.md#telemetry) after the
  settle window described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::filament_tangle_detect_support`](capabilities/index.md#capabilities)
  is `false`.

- <span id="superprinterclient-set-nozzle-blob-detect"></span>`async fn set_nozzle_blob_detect(&mut self, enable: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns nozzle blob detection (the original, on/off form) on or off.

  Refused until the printer has reported support, so poll telemetry after connecting
  first. Confirm with [`nozzle_blob_detect_enabled()`](telemetry/index.md#telemetry)
  after the settle window described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::nozzle_blob_detect_support`](capabilities/index.md#capabilities)
  is `false`.

- <span id="superprinterclient-set-smart-nozzle-blob-detect"></span>`async fn set_smart_nozzle_blob_detect(&mut self, mode: NozzleBlobDetectMode) -> Result<CommandHandle, Error>` — [`NozzleBlobDetectMode`](../types/control/index.md#nozzleblobdetectmode), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the smart nozzle blob detection mode (off, on, or auto).

  Refused until the printer has reported support, so poll telemetry after connecting
  first. Confirm with
  [`smart_nozzle_blob_detect_mode()`](telemetry/index.md#telemetry) after the
  settle window described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::smart_nozzle_blob_detect_support`](capabilities/index.md#capabilities)
  is `false`.

- <span id="superprinterclient-set-air-print-detect"></span>`async fn set_air_print_detect(&mut self, enable: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns non-visual air-printing detection on or off.

  The detector BambuStudio shows in AMS settings on A1/A1 Mini and in print options
  elsewhere; not the camera's AI air-printing detector. Refused until the printer has
  reported support, so poll telemetry after connecting first. Confirm with
  [`air_print_detect_enabled()`](telemetry/index.md#telemetry) after the settle window
  described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::air_print_detect_support`](capabilities/index.md#capabilities)
  is `false`.

- <span id="superprinterclient-set-non-visual-air-print-detect"></span>`async fn set_non_visual_air_print_detect(&mut self, enable: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns the second non-visual air-printing detection (`air_printing_detection`) on or off.

  Studio's caption: "Detects air printing caused by nozzle clogging, filament tangling, or
  filament grinding." A separate setting from
  [`set_air_print_detect()`](#printerclient). Single source (BambuStudio); no
  capture shows `fun2` bit 32 set. Refused until the printer has reported support, so poll
  telemetry after connecting first. Confirm with
  [`non_visual_air_print_detect_enabled()`](telemetry/index.md#telemetry) after
  the settle window described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::non_visual_air_print_detect_support`](capabilities/index.md#capabilities)
  is `false`.

- <span id="superprinterclient-set-air-purification"></span>`async fn set_air_purification(&mut self, mode: AirPurificationMode) -> Result<CommandHandle, Error>` — [`AirPurificationMode`](../types/control/index.md#airpurificationmode), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets where chamber air is purified at the end of every print.

  A persistent setting, unrelated to
  [`disable_air_purification()`](#printerclient), which answers an error
  dialog by stopping purification once, now. Refused until the printer has reported
  support, so poll telemetry after connecting first. Confirm with
  [`air_purification_mode()`](telemetry/index.md#telemetry) after the settle window
  described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::air_purification_support`](capabilities/index.md#capabilities)
  is `false`.

- <span id="superprinterclient-set-door-open-check"></span>`async fn set_door_open_check(&mut self, mode: DoorOpenCheck) -> Result<CommandHandle, Error>` — [`DoorOpenCheck`](../types/control/index.md#dooropencheck), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets what the printer does when its door opens mid-print.

  Confirm with [`door_open_check()`](telemetry/index.md#telemetry) after the settle window
  described in the module docs.

  [`DoorOpenCheck::SlowDown`](../types/control/index.md#dooropencheck) is stricter: BambuStudio never sends it to a firmware not
  reporting `fun2` bit 27, so it is refused unless the printer has reported that bit set,
  including when no `fun2` has arrived yet.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::door_open_check_support`](capabilities/index.md#capabilities)
  is `false`, or for `SlowDown` when
  [`Capabilities::door_open_check_slow_down_support`](capabilities/index.md#capabilities)
  is not `Reported(true)`.

- <span id="superprinterclient-set-idle-heating-protection"></span>`async fn set_idle_heating_protection(&mut self, enable: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns idle heating protection on or off.

  Probably has no effect while [`idle_heating_protection()`](telemetry/index.md#telemetry)
  reads [`IdleHeatingProtection::Unavailable`](../types/control/index.md#idleheatingprotection). Refused until the printer has reported
  support, so poll telemetry after connecting first.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`Capabilities::idle_heating_protection_support`](capabilities/index.md#capabilities)
  is `false`.

- <span id="superprinterclient-set-store-sent-files"></span>`async fn set_store_sent_files(&mut self, store: bool) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets whether files sent from Bambu Studio, Bambu Handy and MakerWorld are kept on external storage.

  Confirm with [`store_sent_files_enabled()`](telemetry/index.md#telemetry) after the
  settle window described in the module docs.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when
  [`ModelQuirks::supports_store_sent_files`](../quirks/index.md#modelquirks)
  is `false`.

- <span id="superprinterclient-set-xcam-detector"></span>`async fn set_xcam_detector(&mut self, module: XcamModule, enable: bool, sensitivity: Option<XcamHaltSensitivity>) -> Result<CommandHandle, Error>` — [`XcamModule`](../types/control/index.md#xcammodule), [`XcamHaltSensitivity`](../types/control/index.md#xcamhaltsensitivity), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Turns one camera detector on or off, optionally setting how eagerly it halts the print.

  Read the result back through [`xcam_detector_state()`](telemetry/index.md#telemetry), after
  the settle window described in the module docs. `xcam` arrives only in full status reports.
  bambuddy notes the firmware links spaghetti and pile-up sensitivity, so setting one may
  change both; that is unconfirmed.

  # Errors

  - [`Error::InvalidArgument`](../error/index.md#error) for a `sensitivity` on a module that takes none
    ([`XcamModule::takes_sensitivity`](../types/control/index.md#xcammodule)).
  - [`Error::ModelMismatch`](../error/index.md#error) when
    [`Capabilities::xcam_module_support`](capabilities/index.md#capabilities) is
    `false`.

- <span id="superprinterclient-exchange-hotend"></span>`async fn exchange_hotend(&mut self, from: RackPosition, to: RackPosition) -> Result<CommandHandle, Error>` — [`RackPosition`](../mqtt/commands/rack/index.md#rackposition), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Moves a hotend between the toolhead and a rack dock.

  Leaves the printer's own chamber-temperature check on: when the chamber is too hot to take
  a hotend that still has filament at its inlet, the printer can refuse. Use
  [`exchange_hotend_skipping_temper_check`](#printerclient) to
  skip it. BambuStudio's own check before sending (`MachineObject::check_chamber_soft_temp`
  compares the chamber with the filament's softening temperature from its slicer presets)
  is not reproduced.

  **Unverified on hardware**, and the printer's ack is unverified.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when this model has no hotend rack.

  [`Error::InvalidArgument`](../error/index.md#error) unless exactly one of `from` and `to` is
  [`RackPosition::Toolhead`](../mqtt/commands/rack/index.md#rackposition) (BambuStudio sends no other move, and what the firmware does
  with one is unknown), or when a [`RackPosition::Dock`](../mqtt/commands/rack/index.md#rackposition) is not a dock of this model's rack.

  [`Error::InvalidState`](../error/index.md#error) until a full status report has arrived on the current connection:
  values from an earlier one don't count, and this never redials. Poll until
  `has_full_report()` holds (with
  [`poll_telemetry_until()`](#printerclient), say), then call again. The poll
  redials if it has to, and a new connection asks for the report by itself.

  [`Error::InvalidState`](../error/index.md#error) also while the print state this connection reported is busy
  (preparing, slicing, running or paused) or missing, unless the rack status it reported is
  idle, or while the rack is reading hotends (`device.nozzle.state` reading count above 0; a
  missing count passes, an unreadable one doesn't). Only polling updates these. Stricter than BambuStudio, which sends
  on an unknown rack status: a rack that never reports `device.holder` can't be moved
  here. Whether the printer is upgrading is not modelled, so that guard of BambuStudio's is
  not applied.

- <span id="superprinterclient-exchange-hotend-skipping-temper-check"></span>`async fn exchange_hotend_skipping_temper_check(&mut self, from: RackPosition, to: RackPosition) -> Result<CommandHandle, Error>` — [`RackPosition`](../mqtt/commands/rack/index.md#rackposition), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Moves a hotend like [`exchange_hotend`](#printerclient) but sends `temper_check: false`.

  **This skips the printer's chamber-temperature check.** That check keeps the printer from
  taking a hotend with filament at its inlet while the chamber is hot enough to soften the
  filament. Call this only after the caller has seen the chamber temperature and accepted
  the risk; BambuStudio sends it only after the user confirms a warning. Same guards and
  errors as `exchange_hotend`.

- <span id="superprinterclient-move-direct-rack"></span>`async fn move_direct_rack(&mut self, position: DirectRackPosition) -> Result<CommandHandle, Error>` — [`DirectRackPosition`](../mqtt/commands/rack/index.md#directrackposition), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Moves a directly connected hotend rack (H3C, P3C) up, down or to the centre.

  `Centre` is this rack's home. **Unverified on hardware**, and the printer's ack is
  unverified.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when this model has no hotend rack, or the rack's reported type is
  not a directly connected one (the H2C's AB rack takes
  [`move_ab_rack`](#printerclient)).

  [`Error::InvalidState`](../error/index.md#error) until a full status report has arrived on the current connection:
  poll until `has_full_report()` holds, then
  call again, as for [`exchange_hotend`](#printerclient).

  [`Error::InvalidState`](../error/index.md#error) also while the print state this connection reported is busy or
  missing, when the rack type has not been reported (so the meaning of the move is unknown),
  unless the rack status this connection reported is idle (stricter than BambuStudio, which
  sends on unknown), or while the rack is reading hotends.

- <span id="superprinterclient-move-ab-rack"></span>`async fn move_ab_rack(&mut self, position: AbRackPosition) -> Result<CommandHandle, Error>` — [`AbRackPosition`](../mqtt/commands/rack/index.md#abrackposition), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Moves the H2C's AB hotend rack to row A or row B on top, or home.

  **Unverified on hardware**, and the printer's ack is unverified.

  # Errors

  As [`move_direct_rack`](#printerclient), but [`Error::ModelMismatch`](../error/index.md#error) when the
  reported rack is directly connected.

- <span id="superprinterclient-confirm-rack-hotend"></span>`async fn confirm_rack_hotend(&mut self, dock: u8) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Confirms the information the printer holds for the hotend in rack dock `dock` (counted from 0).

  Unlike the motion commands this is not gated on print or rack state; BambuStudio does not
  gate it. **Unverified on hardware**, and the printer's ack is unverified.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when this model has no hotend rack.

  [`Error::InvalidArgument`](../error/index.md#error) when `dock` is not a dock of this model's rack.

- <span id="superprinterclient-confirm-all-rack-hotends"></span>`async fn confirm_all_rack_hotends(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Confirms the information the printer holds for every rack hotend.

  Same errors and caveats as [`confirm_rack_hotend`](#printerclient).

- <span id="superprinterclient-refresh-rack-hotend"></span>`async fn refresh_rack_hotend(&mut self, dock: u8) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Makes the rack re-read the hotend in dock `dock` (counted from 0).

  **Unverified on hardware**, and the printer's ack is unverified.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when this model has no hotend rack.

  [`Error::InvalidArgument`](../error/index.md#error) when `dock` is not a dock of this model's rack.

  [`Error::InvalidState`](../error/index.md#error) until a full status report has arrived on the current connection:
  poll until `has_full_report()` holds, then
  call again, as for [`exchange_hotend`](#printerclient).

  [`Error::InvalidState`](../error/index.md#error) also while the print state this connection reported is busy or
  missing, unless the rack status it reported is idle (stricter than BambuStudio, which sends
  on unknown), while the rack is already reading hotends (`device.nozzle.state` reading count
  above 0; a missing count passes), or when it reported no hotend for that dock, or one that
  is absent or not a hotend (BambuStudio's `CrtlRackReadNozzle` check).

- <span id="superprinterclient-refresh-all-rack-hotends"></span>`async fn refresh_all_rack_hotends(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Makes the rack re-read every hotend.

  Applies BambuStudio's `CtrlCanReadAll`. **Unverified on hardware**, and the printer's ack
  is unverified.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) when this model has no hotend rack.

  [`Error::InvalidState`](../error/index.md#error) until a full status report has arrived on the current connection:
  poll until `has_full_report()` holds, then
  call again, as for [`exchange_hotend`](#printerclient).

  [`Error::InvalidState`](../error/index.md#error) also, going by what this connection reported, while the print state
  is busy or missing, unless the rack status is idle (an absent or unknown status is refused
  here, as BambuStudio does), unless a hotend is reported on the rack or on the main extruder
  (id 0; the H2C's fixed left hotend, id 1, doesn't count), during a filament change
  (`ams_status` main status `1`, or `device.extruder.state` bit 19, busy loading), or while
  the rack is already reading (`device.nozzle.state` reading count above 0). A missing
  `ams_status`, reading count or extruder state passes, as BambuStudio defaults them; a
  reading count or extruder state that was sent but can't be read is refused. Not applied:
  whether the printer is upgrading, which is not modelled.

- <span id="superprinterclient-refill-query"></span>`async fn refill_query(&mut self) -> Result<RefillQueryResult, Error>` — [`RefillQueryResult`](../mqtt/commands/ams/index.md#refillqueryresult), [`Error`](../error/index.md#error)

  Asks which slots may start a refill group.

  Only slots the printer reports as blocked are listed in the result; see
  [`RefillQueryResult`](../mqtt/commands/ams/index.md#refillqueryresult).

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) without `fun2` bits 25 and 26; [`Timeout`](https://docs.rs/tokio/latest/tokio/time/timeout/struct.Timeout.html) when no reply
  arrives; [`Error::ProtocolViolation`](../error/index.md#error) for a refusal or a reply that isn't a query result;
  [`Error::Serialization`](../error/index.md#error) for a reply to this request that doesn't parse.

- <span id="superprinterclient-request-refill-query"></span>`async fn request_refill_query(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends the [`refill_query`](#printerclient) request without waiting, returning the handle that names it.

  The reply arrives from [`poll_telemetry()`](#printerclient) as
  [`TelemetryEvent::Command`](types/index.md#telemetryevent) carrying this handle and the
  message. Decode the message with [`RefillReply::from_reply`](../mqtt/commands/ams/index.md#refillreply), then
  [`query_verdict()`](../mqtt/commands/ams/index.md#refillreply). The event's
  [`CommandOutcome`](command/index.md#commandoutcome) is not the verdict: the reply carries an integer
  `result`, which the outcome decoder doesn't read.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) without `fun2` bits 25 and 26.

- <span id="superprinterclient-refill-query-next"></span>`async fn refill_query_next(&mut self, to: RefillSlot) -> Result<RefillQueryResult, Error>` — [`RefillSlot`](../types/telemetry/refill/index.md#refillslot), [`RefillQueryResult`](../mqtt/commands/ams/index.md#refillqueryresult), [`Error`](../error/index.md#error)

  Asks which slots may still join a refill group once `to` has been picked.

  # Errors

  As [`refill_query`](#printerclient), plus [`Error::InvalidArgument`](../error/index.md#error) for a slot that
  isn't an AMS slot or external spool; nothing is published then.

- <span id="superprinterclient-request-refill-query-next"></span>`async fn request_refill_query_next(&mut self, to: RefillSlot) -> Result<CommandHandle, Error>` — [`RefillSlot`](../types/telemetry/refill/index.md#refillslot), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends the [`refill_query_next`](#printerclient) request without waiting, returning the handle that names it.

  Decode the reply as [`request_refill_query`](#printerclient) says.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) without `fun2` bits 25 and 26, [`Error::InvalidArgument`](../error/index.md#error) for a
  slot that isn't an AMS slot or external spool.

- <span id="superprinterclient-refill-edit"></span>`async fn refill_edit(&mut self, slot: RefillSlot, to_slot: RefillSlot, as_head: bool) -> Result<RefillResult, Error>` — [`RefillSlot`](../types/telemetry/refill/index.md#refillslot), [`RefillResult`](../mqtt/commands/ams/index.md#refillresult), [`Error`](../error/index.md#error)

  Links `slot` to `to_slot`, making `slot` the chain's head when `as_head`.

  BambuStudio's conventions: `slot == to_slot` with `as_head` opens a new chain on that slot
  (see [`refill_create_group`](#printerclient)), `slot == to_slot` without it
  unlinks the slot ([`refill_remove`](#printerclient)), and two slots with `as_head`
  false append `to_slot` after `slot`.

  Returns [`RefillResult::Success`](../mqtt/commands/ams/index.md#refillresult) or [`RefillResult::SuccessWithWarning`](../mqtt/commands/ams/index.md#refillresult).

  # Errors

  As [`refill_query_next`](#printerclient).

- <span id="superprinterclient-request-refill-edit"></span>`async fn request_refill_edit(&mut self, slot: RefillSlot, to_slot: RefillSlot, as_head: bool) -> Result<CommandHandle, Error>` — [`RefillSlot`](../types/telemetry/refill/index.md#refillslot), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends the [`refill_edit`](#printerclient) request without waiting, returning the handle that names it.

  The reply arrives from [`poll_telemetry()`](#printerclient) as
  [`TelemetryEvent::Command`](types/index.md#telemetryevent) carrying this handle and the
  message. Decode the message with [`RefillReply::from_reply`](../mqtt/commands/ams/index.md#refillreply), then
  [`verdict()`](../mqtt/commands/ams/index.md#refillreply). The event's
  [`CommandOutcome`](command/index.md#commandoutcome) is not the verdict: the reply carries an integer
  `result`, which the outcome decoder doesn't read.

  # Errors

  As [`request_refill_query_next`](#printerclient).

- <span id="superprinterclient-refill-create-group"></span>`async fn refill_create_group(&mut self, head: RefillSlot, members: &[RefillSlot]) -> Result<RefillResult, Error>` — [`RefillSlot`](../types/telemetry/refill/index.md#refillslot), [`RefillResult`](../mqtt/commands/ams/index.md#refillresult), [`Error`](../error/index.md#error)

  Creates a refill group headed by `head`, with `members` after it.

  With no members this is the single-slot edit BambuStudio's `CtrlCreateGroup` sends; with
  members, the version 1 edit that creates the whole group in one shot.

  # Errors

  As [`refill_edit`](#printerclient).

- <span id="superprinterclient-request-refill-create-group"></span>`async fn request_refill_create_group(&mut self, head: RefillSlot, members: &[RefillSlot]) -> Result<CommandHandle, Error>` — [`RefillSlot`](../types/telemetry/refill/index.md#refillslot), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends the [`refill_create_group`](#printerclient) request without waiting, returning the handle that names it.

  Decode the reply as [`request_refill_edit`](#printerclient) says.

  # Errors

  As [`request_refill_edit`](#printerclient).

- <span id="superprinterclient-refill-remove"></span>`async fn refill_remove(&mut self, slot: RefillSlot) -> Result<RefillResult, Error>` — [`RefillSlot`](../types/telemetry/refill/index.md#refillslot), [`RefillResult`](../mqtt/commands/ams/index.md#refillresult), [`Error`](../error/index.md#error)

  Unlinks `slot` from its refill group.

  # Errors

  As [`refill_edit`](#printerclient).

- <span id="superprinterclient-request-refill-remove"></span>`async fn request_refill_remove(&mut self, slot: RefillSlot) -> Result<CommandHandle, Error>` — [`RefillSlot`](../types/telemetry/refill/index.md#refillslot), [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends the [`refill_remove`](#printerclient) request without waiting, returning the handle that names it.

  Decode the reply as [`request_refill_edit`](#printerclient) says.

  # Errors

  As [`request_refill_edit`](#printerclient).

- <span id="superprinterclient-refill-reset"></span>`async fn refill_reset(&mut self, group_tag: &str) -> Result<RefillResult, Error>` — [`RefillResult`](../mqtt/commands/ams/index.md#refillresult), [`Error`](../error/index.md#error)

  Resets the group whose `RefillInfo` `tag` is `group_tag`.

  BambuStudio's comment says a reset drops the manually added members only. Find the tag in
  `refill_info()` via
  `RefillGroup::tag`.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) for an empty `group_tag` (BambuStudio refuses it too); otherwise as
  [`refill_query`](#printerclient).

- <span id="superprinterclient-request-refill-reset"></span>`async fn request_refill_reset(&mut self, group_tag: &str) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sends the [`refill_reset`](#printerclient) request without waiting, returning the handle that names it.

  Decode the reply as [`request_refill_edit`](#printerclient) says.

  # Errors

  [`Error::ModelMismatch`](../error/index.md#error) without `fun2` bits 25 and 26, [`Error::InvalidArgument`](../error/index.md#error) for an
  empty `group_tag`.

- <span id="superprinterclient-attach-ftps"></span>`async fn attach_ftps(&mut self, tls: FtpsTls, factory: FtpsFactory, session: FtpsClient<<FtpsTls as >::Stream>)` — [`FtpsClient`](../ftps/client/index.md#ftpsclient), [`TlsConnector`](../io/index.md#tlsconnector)

  Injects a pre-connected FTPS session, with the connector and factory it runs against.

  Use this for test mocks or Embassy where the caller manages the FTPS
  connection. For lazy connection, use [`.with_ftps()`](#printerclient). On a
  [`from_mqtt()`](#printerclient) client, whose FTPS type parameters are placeholders,
  use [`.with_attached_ftps()`](#printerclient) instead.

  `tls` must be the connector `session` was connected through. It and `factory` replace
  any FTPS configuration, and are kept for the session's data channels and its
  disconnect. A session already in the slot is disconnected first, as
  [`disconnect_ftps()`](#printerclient) does, so its TLS session is closed
  rather than dropped mid-stream.

- <span id="superprinterclient-ftps"></span>`async fn ftps(&mut self) -> Result<Ftps<'_, FtpsRawIO, FtpsTls, FtpsFactory, Timer>, Error>` — [`Ftps`](../ftps/client/index.md#ftps), [`Error`](../error/index.md#error)

  Returns the FTPS operations, connecting first if needed.

  Requires prior FTPS configuration via [`.with_ftps()`](#printerclient) or
  [`.attach_ftps()`](#printerclient). A session poisoned by a transport failure or a
  dropped operation is disconnected and redialed here rather than handed back. The handle
  borrows this client for one use; its FTPS dials, handshakes, reads and writes are bounded
  by the client's timer ([`with_timer()`](#printerclient)).

  The handle borrows the whole client, so nothing else on it runs meanwhile. To read
  telemetry or send a stop while a transfer runs, use the views from
  [`channels()`](#printerclient).

- <span id="superprinterclient-disconnect-ftps"></span>`async fn disconnect_ftps(&mut self)`

  Disconnects the FTPS session, if one exists, keeping its configuration for a reconnect.

  The session is closed through `ftps_config`'s connector, which stays in place, so the
  next [`ftps()`](#printerclient) or [`connect_ftps()`](#printerclient) dials a fresh
  session, as the camera channel does.

  Idempotent — a no-op if no FTPS session is active. Infallible: a close failure on the way
  out is logged and swallowed, since the connection is going away either way.

- <span id="superprinterclient-poll-telemetry"></span>`async fn poll_telemetry(&mut self) -> Result<TelemetryEvent, Error>` — [`TelemetryEvent`](types/index.md#telemetryevent), [`Error`](../error/index.md#error)

  Pulls the next telemetry event from the MQTT channel.

  Returns, in order of precedence:

  - [`ControlAccess`](#controlaccess) when whether the printer accepts this client's
    commands changed since the client last said so, right after the event that changed it.
    It needs no connection. A change made by a reply that a waiting method such as
    [`await_ack()`](#printerclient) read comes after the messages that arrived before it.
  - [`Command`](https://docs.rs/std/latest/std/process/struct.Command.html) for a command outcome that needs no message — a command
    past its deadline, or one lost to a disconnect — before touching the wire.
  - [`Command`](https://docs.rs/std/latest/std/process/struct.Command.html) for an echo answering a command this client published,
    with the printer's verdict decoded.
  - [`TelemetryEvent::Unknown`](types/index.md#telemetryevent) for any other command echo, under any wrapper (`print`,
    `system`, `info`): another client's command, or a response a request method such as
    [`get_version()`](#printerclient) did not claim. An echo shares envelopes and field
    names with telemetry (`extrusion_cali_get`'s reply carries `nozzle_diameter`), so it is
    never read as a report.
  - [`Report`](https://docs.rs/std/latest/std/error/struct.Report.html) if the payload deserializes as telemetry, else `Unknown`.

  Drains any internally buffered messages (from command-response round-trips) before
  reading from the wire. A command that reaches its deadline while this call waits on the
  wire is returned then, whether or not anything arrives.

  A link that delivers nothing at all, not even ping replies, fails with
  [`Error::Network`](../error/index.md#error) (`TimedOut`) once polls have waited 30 s since the last packet. Polls
  cancelled in a `select!` count towards that; time spent not polling doesn't. A link that
  answers this call's keepalives but publishes nothing holds the call for as long as that
  lasts; use [`poll_telemetry_until()`](#printerclient) for a bounded wait.
  Both limits need a real clock ([`with_timer()`](#printerclient)).

  Cancellation-safe in a `select!`: outcome bookkeeping happens only after the wire read
  has returned, never across an await.

  # Example

  ```rust,ignore
  loop {
      match printer.poll_telemetry().await? {
          TelemetryEvent::Report(report, _raw) => {
              // `report.print` is an Option — absent on a report that carries only
              // top-level `device` data.
              if let Some(print) = &report.print {
                  println!("Printer state: {:?}", print.gcode_state);
              }
          }
          TelemetryEvent::Command(resolution, _raw) => {
              println!("{}: {:?}", resolution.handle.command(), resolution.outcome);
          }
          TelemetryEvent::ControlAccess(access) => println!("{access}"),
          TelemetryEvent::Unknown(_) => {}
      }
  }
  ```

- <span id="superprinterclient-await-ack"></span>`async fn await_ack(&mut self, handle: &CommandHandle) -> Result<CommandOutcome, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`CommandOutcome`](command/index.md#commandoutcome), [`Error`](../error/index.md#error)

  Waits for the outcome of one command this client published, reading the wire until its echo arrives or its time runs out.

  The inline counterpart to receiving [`Command`](https://docs.rs/std/latest/std/process/struct.Command.html) from
  [`poll_telemetry()`](#printerclient), for scripts that send one command and act on
  the answer. Messages read while waiting are buffered and still delivered by later
  `poll_telemetry()` calls, and the outcome returned here is not delivered again as an
  event.

  An accepted `print_option` or `project_file` (print start) reply claimed here is applied
  to the cache at once, after the messages buffered ahead of it. The
  [`telemetry()`](#printerclient) getters can then be ahead of the
  [`Report`](https://docs.rs/std/latest/std/error/struct.Report.html) events still waiting for `poll_telemetry()`.

  - A command that never echoes returns [`CommandOutcome::SettledOnPublish`](command/index.md#commandoutcome) at once.
  - A command whose outcome is already known returns it at once — including one the
    caller's event loop has already received, for the most recent 32 outcomes.
  - Otherwise waits up to [`set_command_timeout()`](#printerclient) from this
    call and returns [`CommandOutcome::TimedOut`](command/index.md#commandoutcome) if no echo arrives. Without a real clock
    the wait is bounded only by the 200-message safety valve, which also ends a wait early
    on a busy link. With one, a link that takes no more data can hold a keep-alive or an
    acknowledgement this call is sending for up to 30 s past the timeout; a keep-alive that
    can't be sent ends the wait with [`Error::Network`](../error/index.md#error) (`TimedOut`) instead.

  **Blocks the caller's event loop for up to the timeout.** A UI should consume
  `TelemetryEvent::Command` from its existing `poll_telemetry()` loop instead.

  # Errors

  [`Error::InvalidArgument`](../error/index.md#error) for a handle whose outcome this client no longer holds — it
  was delivered more than 32 outcomes ago, already returned by an earlier `await_ack`, or
  dropped undelivered because the caller let more than 200 pile up without polling.
  Transport errors from reading the wire are returned as-is; the command then resolves as
  [`CommandOutcome::ConnectionLost`](command/index.md#commandoutcome) once the session is re-established. If the session is
  redialed by this call (the old one was poisoned), the wait ends at once with
  `Ok(CommandOutcome::ConnectionLost)`, which is then not delivered again by
  `poll_telemetry()`.

- <span id="superprinterclient-poll-telemetry-until"></span>`async fn poll_telemetry_until(&mut self, timeout: core::time::Duration, done: impl FnMut(Telemetry<'_>) -> bool) -> Result<bool, Error>` — [`Telemetry`](#telemetry), [`Error`](../error/index.md#error)

  Polls telemetry until `done` holds for this client's cache (read through a [`Telemetry`](#telemetry) handle), or `timeout` passes; returns whether `done` was reached.

  `done` is checked before each poll, so an already-satisfied condition returns at once
  without touching the wire. Events read along the way update the cache as
  [`poll_telemetry()`](#printerclient) always does, and are otherwise dropped — use
  `poll_telemetry()` directly to see them. Only a changed
  [`ControlAccess`](access/index.md#controlaccess) is kept, for the next `poll_telemetry()`.

  `timeout` is measured on this client's timer and cuts the read itself short, so the wait
  ends on time on a link that has stopped publishing. It doesn't cut short a keep-alive or an
  acknowledgement being sent, which would cost the session: on a link that takes no more data
  the wait can end up to 30 s after `timeout`, with [`Error::Network`](../error/index.md#error) (`TimedOut`) if a
  keep-alive can't be sent. A link that delivers nothing at all, not even ping replies, fails
  the read with [`Error::Network`](../error/index.md#error) (`TimedOut`) after about 30 s of waiting, earlier polls
  since the last packet included, even if `timeout` has not passed. A read cut off mid-frame
  resumes on the next poll, as for any cancelled
  [`poll_telemetry()`](#printerclient). A connect this needs (a client not yet
  connected, or a poisoned session) is not cut short: it runs to completion under the connect
  timeout ([`with_connect_timeout()`](#printerclient)), so a short `timeout`
  still leaves the client connected, and the wait can end up to that long after `timeout`.
  Without a real clock ([`with_timer()`](#printerclient)) the elapsed time can't be
  measured and the wait ends after the same 200-message backstop `get_version()` uses.

  # Errors

  Connect and transport errors.

- <span id="superprinterclient-refresh-state"></span>`async fn refresh_state(&mut self, timeout: core::time::Duration) -> Result<bool, Error>` — [`Error`](../error/index.md#error)

  Requests a full state dump and waits until the cache holds a `gcode_state`, or `timeout` passes; returns whether it does.

  A `pushall` reply carries `gcode_state`, so this waits for the reply on a cold cache; on a
  cache that already holds one it returns at once without waiting for the new dump. For
  a field that only some frames carry (an AMS unit's type, say), follow this with
  [`poll_telemetry_until()`](#printerclient) on that field. Incremental reports
  can carry `gcode_state` too, so this can return before the dump arrives; to wait for the
  dump itself, poll until [`has_full_report()`](telemetry/index.md#telemetry).

- <span id="superprinterclient-poll-raw"></span>`async fn poll_raw(&mut self) -> Result<MqttMessage, Error>` — [`MqttMessage`](../mqtt/client/index.md#mqttmessage), [`Error`](../error/index.md#error)

  Pulls the next raw MQTT message without deserialization.

  Bypasses command-outcome tracking: an echo read here is not matched to its command, so
  that command later resolves as [`CommandOutcome::TimedOut`](command/index.md#commandoutcome) instead. Don't mix this with
  [`poll_telemetry()`](#printerclient) while commands are outstanding.

- <span id="superprinterclient-set-bed-temperature"></span>`async fn set_bed_temperature(&mut self, target_temp: u16) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the heated bed target temperature.

  Values exceeding the model's maximum are clamped automatically. Most models have a flat
  per-model ceiling (e.g. 80°C for A1 Mini), but the X1C's and X1's ceiling is
  voltage-dependent — 110°C on a 220V-region unit, 120°C on a 110V-region unit, per the
  official spec sheet. This is
  derived from the most recently observed `home_flag` telemetry
  (`self.core.mqtt.cache.last_home_flag`, bit 3 — see `PrinterTelemetry::is_220v_power`);
  before any `home_flag` has been received (fresh connection, no `pushall` yet) the mains
  region is unknown and the X1C/X1 conservatively clamp to 110°C.

  # Example

  ```rust,ignore
  printer.set_bed_temperature(60).await?;
  ```

- <span id="superprinterclient-set-nozzle-temperature"></span>`async fn set_nozzle_temperature(&mut self, nozzle_id: u8, target_temp: u16) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the target temperature of a specific hotend/nozzle [REF-MOTO-GCODE].

  * `nozzle_id`: The carriage ID (usually `0` for primary/single, or `1` for secondary on
    IDEX). On a tool changer (H2C, H3C) `0` is the mounted hotend (the fixed one on an H2C)
    and the rack docks are
    [`ModelQuirks::rack_nozzle_ids`](../quirks/index.md#modelquirks) — see
    [`ModelQuirks::is_valid_nozzle_id`](../quirks/index.md#modelquirks).

  Values exceeding the model's maximum nozzle temperature are clamped automatically.

  On a model with one extruder
  ([`ModelQuirks::extruder_count`](../quirks/index.md#modelquirks)), nozzle `0`
  is sent as `M104 S<t>` with no `T`, as BambuStudio and bambuddy do: an H3C ignores
  `M104 T0`. Every other case is `M104 T<id> S<t>`.

- <span id="superprinterclient-set-chamber-temperature"></span>`async fn set_chamber_temperature(&mut self, target_temp: u16) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Sets the target temperature of the active heated chamber loop [REF-MOTO-GCODE].

  **Chamber Temperature Safety Check [REF-THER-DECODE]:**
  Only supported on models with active PTC chamber heaters (X1E, X2D, H2 series).
  Models with passive chamber sensors but no heater (X1C, P2S) will return a capability
  mismatch error — their firmware silently ignores M141.

  **This does not manage the airduct flap, and on a model that has one the target will not
  be reached without it.** `M141` and the flap are independent: the flap stays wherever it
  was last left, and its default cooling position actively vents the chamber, so a
  chamber-heat request issued with the flap in cooling never converges — the heater is
  fighting an open exhaust, and this method still returns `Ok`. Use
  [`preheat_chamber()`](#printerclient) to drive both together, or call
  [`set_airduct_mode()`](#printerclient) yourself.

- <span id="superprinterclient-preheat-chamber"></span>`async fn preheat_chamber(&mut self, target_temp: u16) -> Result<PreheatHandles, Error>` — [`PreheatHandles`](#preheathandles), [`Error`](../error/index.md#error)

  Sets the chamber target *and* the airduct flap that has to agree with it.

  [`set_chamber_temperature()`](#printerclient) is the primitive: it emits
  `M141` and nothing else. That is not enough on any model fitted with the cooling/heating
  flap (H2C, H2D, H2D Pro, H2S, X2D, and P2S for the cooling direction only, having the
  flap but no active chamber heater). The flap is independent of `M141` and **persists**
  across jobs, and its default cooling position actively vents the chamber — so a heat
  request with the flap left in cooling never converges.

  This method sets the flap to [`AirductMode::Heating`](../mqtt/commands/hardware/index.md#airductmode) before raising the target, and back
  to [`AirductMode::Cooling`](../mqtt/commands/hardware/index.md#airductmode) when `target_temp` is `0`. The second half is not optional:
  a PLA job following an ABS job on the same machine would otherwise inherit the heating
  flap and overheat.

  On a model with no flap ([`ModelQuirks::supports_airduct_mode`](../quirks/index.md#modelquirks) false), this is exactly
  `set_chamber_temperature`. On a model with a flap but no heater (P2S), a non-zero
  `target_temp` still returns the same `ModelMismatch` the primitive would, and the flap is
  left alone — the caller wanted heat this model cannot make.

  Returns the handle of each command sent, so a caller can await the flap's outcome as well
  as the heater's — the flap is the command this method exists for.

- <span id="printerclient-new"></span>`fn new(tls: MqttTls, factory: MqttFactory, identity: PrinterIdentity) -> Self` — [`PrinterIdentity`](../identity/index.md#printeridentity)

  Creates a lazy client that defers MQTT connection until first use.

  The MQTT session is established automatically on the first method call that
  requires it (e.g. [`poll_telemetry()`](#printerclient),
  [`request_pushall()`](#printerclient)), or eagerly via
  [`connect_mqtt()`](#printerclient). `tls`/`factory` mirror
  [`.with_ftps(tls, factory, timer)`](#printerclient)'s call shape — `factory.dial()` opens the
  raw TCP socket, then `tls.connect()` wraps it in TLS.

  Without a [`TimerProvider`](../io/index.md#timerprovider), command-response methods like
  [`get_version()`](#printerclient) rely on a message-count safety valve
  instead of wall-clock timeouts. Chain [`.with_timer()`](#printerclient)
  for real timeouts.

- <span id="printerclient-from-mqtt"></span>`fn from_mqtt(mqtt_client: MqttClient<IO>, model: PrinterModel) -> Self` — [`MqttClient`](../mqtt/client/index.md#mqttclient), [`PrinterModel`](../models/index.md#printermodel)

  Wraps an already-connected [`MqttClient`](../mqtt/client/index.md#mqttclient) in a `PrinterClient`.

  Use this when you have a pre-established MQTT session (tests, Embassy,
  or any context where the caller manages the connection). The resulting client uses
  `PreConnected` for both the MQTT `Tls` and `Factory` slots, which can't dial. Once the
  session is gone, after [`disconnect_mqtt()`](#printerclient) or because a command
  or [`connect_all()`](#printerclient) found it poisoned and dropped it, connecting
  fails with [`SocketError::NotConnected`](../io/index.md#socketerror) until
  [`attach_mqtt()`](#printerclient) supplies a new session.

  Being synchronous, this skips the connect-time `pushall` a dialled session gets, so
  connection-scoped telemetry stays `None` until the printer next reports it. Call
  [`request_pushall()`](#printerclient) once to refill it. The sequence counter is
  reseeded when [`with_timer()`](#printerclient) supplies a real clock.

- <span id="printerclient-next-sequence-id"></span>`fn next_sequence_id(&mut self) -> u64`

  Increments and returns the next transaction/sequence identifier tracking commands.

  Stays below the 32-bit signed integer limit firmware parses [REF-MQTT-ENV], and on
  reaching it wraps back to `SEQUENCE_ID_FLOOR` rather than to 0, so a long session never
  drifts into the low range the printer's own `push_status` counter and other clients use.

- <span id="printerclient-set-command-timeout"></span>`fn set_command_timeout(&mut self, timeout: Option<Duration>)`

  Sets the timeout used by command-response methods like [`get_version()`](#printerclient) and [`get_k_profiles()`](#printerclient); `None` disables it.

  The same value is the deadline after which a fire-and-forget command with no echo
  resolves as [`CommandOutcome::TimedOut`](command/index.md#commandoutcome), measured from its publish. A command keeps the
  deadline in force when it was sent; changing this later does not move it. The default is
  [`DEFAULT_COMMAND_TIMEOUT`](#default-command-timeout) (10 seconds), the same window write-zombie detection allows
  for an echo.

  The timeout needs a real clock ([`with_timer()`](#printerclient)). Without one this
  setting has no effect: a wait for a reply gives up once it has read 200 other messages,
  so a link that delivers nothing, and doesn't fail, holds it indefinitely. With a real
  clock, `None` leaves a wait bounded only by the printer answering or the connection
  failing.

- <span id="printerclient-with-command-timeout"></span>`fn with_command_timeout(self, timeout: Option<Duration>) -> Self`

  Builder form of [`set_command_timeout()`](#printerclient).

- <span id="printerclient-set-developer-mode-override"></span>`fn set_developer_mode_override(&mut self, developer_mode: Option<bool>)`

  Tells the client whether the printer's Developer Mode is on, instead of having it detected; `None` detects it.

  Changes nothing on the printer. It decides the [`ControlAccess`](#controlaccess) the client reports, over
  anything the printer shows, until it is set again; it survives a reconnect. Useful for a P1
  or A1, which don't report the mode: it also saves the query the connect otherwise sends
  them to find out. If this changes the access, the next
  [`poll_telemetry()`](#printerclient) returns it as
  [`ControlAccess`](#controlaccess).

- <span id="printerclient-with-developer-mode-override"></span>`fn with_developer_mode_override(self, developer_mode: Option<bool>) -> Self`

  Builder form of [`set_developer_mode_override()`](#printerclient).

- <span id="printerclient-request-pushall"></span>`async fn request_pushall(&mut self) -> Result<CommandHandle, Error>` — [`CommandHandle`](command/index.md#commandhandle), [`Error`](../error/index.md#error)

  Requests a full state dump from the printer [REF-MQTT-LIFECYCLE].

  Settles on publish: `pushall` has no echo, the state dump that follows is the answer.
  It arrives through [`poll_telemetry()`](#printerclient) like any other report.

  **Refreshing a long session is the caller's job.** The client sends one `pushall` at
  connect and none after, so a session lives on the printer's incremental (`msg: 1`)
  reports, and anything a printer sends only in a full dump is as old as the connection.
  A caller that keeps printer state for a long session should call this on a timer.
  BambuStudio does so every 5 minutes for its selected printer, and the P1/A1 caution asks
  for no more often than that; bambuddy and ha-bambulab send one only on a user's refresh
  (`reference/03_mqtt_telemetry.md`, "Refreshing Full State During a Session").

- <span id="printerclient-send-ping"></span>`async fn send_ping(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Dispatches a PINGREQ keep-alive frame to maintain connection liveness.

- <span id="printerclient-keepalive-tick"></span>`async fn keepalive_tick(&mut self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Keeps the MQTT connection alive and checks its liveness; call every [`KEEPALIVE_TICK_SECS`](#keepalive-tick-secs).

  For a loop that races [`poll_telemetry()`](#printerclient) against other events
  in `select!`, where a branch that runs long can keep the poll from sending its pings:
  sends a PINGREQ if one is due, then advances
  [`tick_zombie_check()`](../mqtt/client/index.md#mqttclient) by `KEEPALIVE_TICK_SECS`.

  An `Err` from either step means the connection is unusable — a failed write poisons
  it, and a zombie is dead by definition. Don't retry on it: a poisoned session is
  dropped and redialed by the next command (or `keepalive_tick()`), and a zombie by
  [`disconnect_mqtt()`](#printerclient). While a poisoned session still holds
  messages already read, this leaves it for `poll_telemetry()` to deliver them first.

  It reads nothing and sends no `pushall`: to refresh a long session's state, see
  [`request_pushall()`](#printerclient).

- <span id="printerclient-serial"></span>`fn serial(&self) -> &str`

  Returns a reference to the printer's unique hardware serial number.

- <span id="printerclient-model"></span>`fn model(&self) -> PrinterModel` — [`PrinterModel`](../models/index.md#printermodel)

  Returns the resolved printer hardware model.

- <span id="printerclient-quirks"></span>`fn quirks(&self) -> &'static crate::quirks::ModelQuirks` — [`ModelQuirks`](../quirks/index.md#modelquirks)

  Returns the model quirks for this printer's resolved model.

  Equivalent to `client.model().quirks()` but skips the intermediate `model()` call —
  the single entry point for every model-level limit (`nozzle_temp_max()`, axis travel
  bounds, fan/AMS predicates, etc.). `bed_temp_max()` additionally needs the printer's
  mains region, which lives on the client, not the model — see
  [`is_220v_power()`](telemetry/index.md#telemetry).

  This is the model's static row: it knows the model and nothing about what this printer
  has reported. Quirks whose answer depends on the machine's own report take a
  [`QuirkContext`](../quirks/index.md) and cannot be called from here without one
  — use [`Telemetry::capabilities()`](telemetry/index.md#telemetry) for those, which supplies it from the cache.

- <span id="printerclient-telemetry"></span>`fn telemetry(&self) -> Telemetry<'_>` — [`Telemetry`](#telemetry)

  Returns a read-only [`Telemetry`](#telemetry) handle over this client's telemetry cache.

  Cheap to build and a snapshot: call it per question rather than holding one across a
  [`poll_telemetry()`](#printerclient). The borrow checker enforces that, since
  polling needs `&mut self`.

- <span id="printerclient-mqtt"></span>`async fn mqtt(&mut self) -> Result<&mut MqttClient<<MqttTls as >::Stream>, Error>` — [`MqttClient`](../mqtt/client/index.md#mqttclient), [`TlsConnector`](../io/index.md#tlsconnector), [`Error`](../error/index.md#error)

  Returns direct access to the underlying [`MqttClient`](../mqtt/client/index.md#mqttclient), auto-connecting if needed.

  Use this for sending custom MQTT payloads, managing zombie detection via
  [`tick_zombie_check()`](../mqtt/client/index.md#mqttclient), or inspecting
  in-flight state — anything that [`PrinterClient`](#printerclient) doesn't expose directly.

  Pipelining multiple commands through this handle before awaiting a response forfeits
  write-zombie coverage beyond the first outstanding command: `tick_zombie_check()` tracks
  only one armed `(sequence_id, elapsed_secs)` pair at a time, so a second `publish_command`
  issued while the first is still unanswered gets no tracking of its own — if the broker
  acks the first but silently drops the second, the second can hang forever undetected.
  The default [`PrinterClient`](#printerclient) request flow awaits each command in turn and isn't affected.

#### Trait Implementations

### `FileKind`

```rust
enum FileKind {
    Timelapse,
    Video,
    Model,
}
```

Which kind of file a listing asks for: `LIST_INFO`'s `type`, and the kind `PrinterClient::list_files` lists over either service.

Re-exported as `bambino::client::FileKind`.

#### Variants

- **`Timelapse`**

  Timelapse videos.

- **`Video`**

  Recorded videos.

- **`Model`**

  Print files (`.3mf`).

#### Trait Implementations

##### `impl Clone for FileKind`

- <span id="filekind-clone"></span>`fn clone(&self) -> FileKind` — [`FileKind`](../file_tunnel/index.md#filekind)

##### `impl Copy for FileKind`

##### `impl Debug for FileKind`

- <span id="filekind-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FileKind`

##### `impl Hash for FileKind`

- <span id="filekind-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for FileKind`

- <span id="filekind-partialeq-eq"></span>`fn eq(&self, other: &FileKind) -> bool` — [`FileKind`](../file_tunnel/index.md#filekind)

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
reads the same `action` numbers differently: see [`DirectRackPosition`](../mqtt/commands/rack/index.md#directrackposition).

#### Variants

- **`Home`**

  Home (`0`).

- **`ATop`**

  Row A on top (`1`).

- **`BTop`**

  Row B on top (`2`).

#### Trait Implementations

##### `impl Clone for AbRackPosition`

- <span id="abrackposition-clone"></span>`fn clone(&self) -> AbRackPosition` — [`AbRackPosition`](../mqtt/commands/rack/index.md#abrackposition)

##### `impl Copy for AbRackPosition`

##### `impl Debug for AbRackPosition`

- <span id="abrackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AbRackPosition`

##### `impl Hash for AbRackPosition`

- <span id="abrackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AbRackPosition`

- <span id="abrackposition-partialeq-eq"></span>`fn eq(&self, other: &AbRackPosition) -> bool` — [`AbRackPosition`](../mqtt/commands/rack/index.md#abrackposition)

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
  
  Probably the airflow for laser work, which the firmware selects itself (inferred; no Bambu
  source ties the id to laser). In ha-bambulab's captures only H2-series printers and the R1
  laser list it, and the chamber exhaust is the only fan the user controls in it.
  
  Sendable here, but a consumer should not offer it as a choice, and should still show it
  when `modeCur` reports it. BambuStudio leaves it out of its mode list (`DevFan::ParseV3_0`),
  and ha-bambulab shows it, as "laser", without letting the user select it.

- **`FullCooling`**

  "Strong cooling mode is suitable for printing PLA/TPU materials. In this mode, the printouts will be fully cooled."

#### Trait Implementations

##### `impl Clone for AirductMode`

- <span id="airductmode-clone"></span>`fn clone(&self) -> AirductMode` — [`AirductMode`](../mqtt/commands/hardware/index.md#airductmode)

##### `impl Copy for AirductMode`

##### `impl Debug for AirductMode`

- <span id="airductmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AirductMode`

##### `impl PartialEq for AirductMode`

- <span id="airductmode-partialeq-eq"></span>`fn eq(&self, other: &AirductMode) -> bool` — [`AirductMode`](../mqtt/commands/hardware/index.md#airductmode)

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
differently: see [`AbRackPosition`](../mqtt/commands/rack/index.md#abrackposition).

#### Variants

- **`Centre`**

  Centre (`0`), which is also this rack's home.

- **`Up`**

  Up (`1`).

- **`Down`**

  Down (`2`).

#### Trait Implementations

##### `impl Clone for DirectRackPosition`

- <span id="directrackposition-clone"></span>`fn clone(&self) -> DirectRackPosition` — [`DirectRackPosition`](../mqtt/commands/rack/index.md#directrackposition)

##### `impl Copy for DirectRackPosition`

##### `impl Debug for DirectRackPosition`

- <span id="directrackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DirectRackPosition`

##### `impl Hash for DirectRackPosition`

- <span id="directrackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for DirectRackPosition`

- <span id="directrackposition-partialeq-eq"></span>`fn eq(&self, other: &DirectRackPosition) -> bool` — [`DirectRackPosition`](../mqtt/commands/rack/index.md#directrackposition)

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

- <span id="idleignorescope-clone"></span>`fn clone(&self) -> IdleIgnoreScope` — [`IdleIgnoreScope`](../mqtt/commands/control/index.md#idleignorescope)

##### `impl Copy for IdleIgnoreScope`

##### `impl Debug for IdleIgnoreScope`

- <span id="idleignorescope-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for IdleIgnoreScope`

##### `impl Hash for IdleIgnoreScope`

- <span id="idleignorescope-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for IdleIgnoreScope`

- <span id="idleignorescope-partialeq-eq"></span>`fn eq(&self, other: &IdleIgnoreScope) -> bool` — [`IdleIgnoreScope`](../mqtt/commands/control/index.md#idleignorescope)

### `RackPosition`

```rust
enum RackPosition {
    Toolhead,
    Dock(u8),
}
```

Where a hotend sits for [`NozzleExchangeRequest`](../mqtt/commands/rack/index.md#nozzleexchangerequest): on the toolhead or in a rack dock.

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

- <span id="rackposition-clone"></span>`fn clone(&self) -> RackPosition` — [`RackPosition`](../mqtt/commands/rack/index.md#rackposition)

##### `impl Copy for RackPosition`

##### `impl Debug for RackPosition`

- <span id="rackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackPosition`

##### `impl Hash for RackPosition`

- <span id="rackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RackPosition`

- <span id="rackposition-partialeq-eq"></span>`fn eq(&self, other: &RackPosition) -> bool` — [`RackPosition`](../mqtt/commands/rack/index.md#rackposition)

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

- <span id="axis-clone"></span>`fn clone(&self) -> Axis` — [`Axis`](../quirks/index.md#axis)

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

- <span id="axis-partialeq-eq"></span>`fn eq(&self, other: &Axis) -> bool` — [`Axis`](../quirks/index.md#axis)

##### `impl ToString for Axis`

- <span id="axis-tostring-to-string"></span>`fn to_string(&self) -> String`

### `AirPurificationMode`

```rust
enum AirPurificationMode {
    Disabled,
    Inside,
    Outside,
}
```

Where the chamber air is purified at the end of a print, `print_option`'s `air_purification` and `print.cfg` bits 36-37 [REF-MQTT-TELEMETRY].

#### Variants

- **`Disabled`**

  No purification at print end.

- **`Inside`**

  Recirculate through the internal filter.

- **`Outside`**

  Exhaust to the outside.

#### Implementations

- <span id="airpurificationmode-code"></span>`const fn code(self) -> u8`

  The wire code: `0` disabled, `1` inside, `2` outside.

- <span id="airpurificationmode-from-code"></span>`const fn from_code(code: u32) -> Option<Self>`

  Decodes a wire code; `None` for any value outside `0..=2`.

#### Trait Implementations

##### `impl Clone for AirPurificationMode`

- <span id="airpurificationmode-clone"></span>`fn clone(&self) -> AirPurificationMode` — [`AirPurificationMode`](../types/control/index.md#airpurificationmode)

##### `impl Copy for AirPurificationMode`

##### `impl Debug for AirPurificationMode`

- <span id="airpurificationmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AirPurificationMode`

##### `impl Hash for AirPurificationMode`

- <span id="airpurificationmode-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AirPurificationMode`

- <span id="airpurificationmode-partialeq-eq"></span>`fn eq(&self, other: &AirPurificationMode) -> bool` — [`AirPurificationMode`](../types/control/index.md#airpurificationmode)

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

- <span id="buzzermode-clone"></span>`fn clone(&self) -> BuzzerMode` — [`BuzzerMode`](../types/control/index.md#buzzermode)

##### `impl Copy for BuzzerMode`

##### `impl Debug for BuzzerMode`

- <span id="buzzermode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for BuzzerMode`

##### `impl Hash for BuzzerMode`

- <span id="buzzermode-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for BuzzerMode`

- <span id="buzzermode-partialeq-eq"></span>`fn eq(&self, other: &BuzzerMode) -> bool` — [`BuzzerMode`](../types/control/index.md#buzzermode)

### `DoorOpenCheck`

```rust
enum DoorOpenCheck {
    Disabled,
    Warn,
    PausePrint,
    SlowDown,
}
```

What the printer does when its door opens mid-print, `set_door_stat`'s `config` and `print.cfg` bits 20-21 [REF-MQTT-TELEMETRY].

#### Variants

- **`Disabled`**

  Nothing.

- **`Warn`**

  Show a notification.

- **`PausePrint`**

  Pause the print.

- **`SlowDown`**

  Keep printing but slow the toolhead down.
  
  Only on firmware reporting `fun2` bit 27; BambuStudio never sends it elsewhere
  (`MachineObject::command_set_door_open_check`).

#### Implementations

- <span id="dooropencheck-code"></span>`const fn code(self) -> u8`

  The wire code: `0` disabled, `1` warn, `2` pause print, `3` slow down.

- <span id="dooropencheck-from-code"></span>`const fn from_code(code: u32) -> Option<Self>`

  Decodes a wire code; `None` for any value outside `0..=3`.

#### Trait Implementations

##### `impl Clone for DoorOpenCheck`

- <span id="dooropencheck-clone"></span>`fn clone(&self) -> DoorOpenCheck` — [`DoorOpenCheck`](../types/control/index.md#dooropencheck)

##### `impl Copy for DoorOpenCheck`

##### `impl Debug for DoorOpenCheck`

- <span id="dooropencheck-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DoorOpenCheck`

##### `impl Hash for DoorOpenCheck`

- <span id="dooropencheck-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for DoorOpenCheck`

- <span id="dooropencheck-partialeq-eq"></span>`fn eq(&self, other: &DoorOpenCheck) -> bool` — [`DoorOpenCheck`](../types/control/index.md#dooropencheck)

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
  [`Auxiliary`](../types/control/index.md#fantarget)'s port-2 fan (`FAN_REMOTE_COOLING_0_IDX`, mirrored into
  `big_fan1_speed`). Reads at `device.airduct.parts[id=160].state`.
  
  The side is per model (BambuStudio `resources/printers/<model_id>.json`, `fan` block):
  right on the X2D, left on the P2S and H3C/N10. Port 2 is the opposite side on each.

#### Implementations

- <span id="fantarget-const-all"></span>`const ALL: &'static [FanTarget]`

- <span id="fantarget-write-port"></span>`const fn write_port(self) -> u16`

  The M106 `P` port that drives this fan.

- <span id="fantarget-airduct-part-id"></span>`const fn airduct_part_id(self) -> u32`

  The `device.airduct.parts[].id` this fan reports under: 16, 32, 48 or 160.

  The fan's [`write_port`](../types/control/index.md#fantarget) shifted left 4, the shift BambuStudio's
  `DevFan::ParseV3_0` undoes. A printer that sends no airduct parts reports the first three
  fans only through the `print.*_fan_speed` strings.

- <span id="fantarget-is-supported-by"></span>`fn is_supported_by(self, quirks: &crate::quirks::ModelQuirks) -> bool` — [`ModelQuirks`](../quirks/index.md#modelquirks)

  Whether `quirks` says this model has the fan.

#### Trait Implementations

##### `impl Clone for FanTarget`

- <span id="fantarget-clone"></span>`fn clone(&self) -> FanTarget` — [`FanTarget`](../types/control/index.md#fantarget)

##### `impl Copy for FanTarget`

##### `impl Debug for FanTarget`

- <span id="fantarget-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FanTarget`

##### `impl Hash for FanTarget`

- <span id="fantarget-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for FanTarget`

- <span id="fantarget-partialeq-eq"></span>`fn eq(&self, other: &FanTarget) -> bool` — [`FanTarget`](../types/control/index.md#fantarget)

### `IdleHeatingProtection`

```rust
enum IdleHeatingProtection {
    Off,
    On,
    Unavailable,
}
```

Idle heating protection as reported in `print.cfg` bits 32-33 [REF-MQTT-TELEMETRY].

Three states, though the setter takes a bool. BambuStudio's Safety Options dialog greys the
toggle out on `2` with "Unavailable while heating maintenance function is on."
(`SafetyOptionsDialog.cpp`, `updateIdelHeatingProtect`); that meaning comes from UI text only.

#### Variants

- **`Off`**

  Off.

- **`On`**

  On.

- **`Unavailable`**

  Can't be changed while the heating maintenance function runs.

#### Implementations

- <span id="idleheatingprotection-from-code"></span>`const fn from_code(code: u32) -> Option<Self>`

  Decodes the two-bit field; `None` for the unassigned code `3`.

#### Trait Implementations

##### `impl Clone for IdleHeatingProtection`

- <span id="idleheatingprotection-clone"></span>`fn clone(&self) -> IdleHeatingProtection` — [`IdleHeatingProtection`](../types/control/index.md#idleheatingprotection)

##### `impl Copy for IdleHeatingProtection`

##### `impl Debug for IdleHeatingProtection`

- <span id="idleheatingprotection-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for IdleHeatingProtection`

##### `impl Hash for IdleHeatingProtection`

- <span id="idleheatingprotection-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for IdleHeatingProtection`

- <span id="idleheatingprotection-partialeq-eq"></span>`fn eq(&self, other: &IdleHeatingProtection) -> bool` — [`IdleHeatingProtection`](../types/control/index.md#idleheatingprotection)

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

- <span id="lednode-clone"></span>`fn clone(&self) -> LedNode` — [`LedNode`](../types/control/index.md#lednode)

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

- <span id="lednode-partialeq-eq"></span>`fn eq(&self, other: &LedNode) -> bool` — [`LedNode`](../types/control/index.md#lednode)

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

- <span id="lightmode-clone"></span>`fn clone(&self) -> LightMode` — [`LightMode`](../types/control/index.md#lightmode)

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

- <span id="lightmode-partialeq-eq"></span>`fn eq(&self, other: &LightMode) -> bool` — [`LightMode`](../types/control/index.md#lightmode)

##### `impl ToString for LightMode`

- <span id="lightmode-tostring-to-string"></span>`fn to_string(&self) -> String`

### `NozzleBlobDetectMode`

```rust
enum NozzleBlobDetectMode {
    Off,
    On,
    Auto,
}
```

Smart nozzle blob detection mode, `print_option`'s `nozzle_blob_detect_v2` and `print.cfg` bits 43-44 [REF-MQTT-TELEMETRY].

#### Variants

- **`Off`**

  Detection off.

- **`On`**

  Detection on.

- **`Auto`**

  The printer decides per print.

#### Implementations

- <span id="nozzleblobdetectmode-code"></span>`const fn code(self) -> u8`

  The wire code: `0` off, `1` on, `2` auto.

- <span id="nozzleblobdetectmode-from-code"></span>`const fn from_code(code: u32) -> Option<Self>`

  Decodes a wire code; `None` for any value outside `0..=2`.

#### Trait Implementations

##### `impl Clone for NozzleBlobDetectMode`

- <span id="nozzleblobdetectmode-clone"></span>`fn clone(&self) -> NozzleBlobDetectMode` — [`NozzleBlobDetectMode`](../types/control/index.md#nozzleblobdetectmode)

##### `impl Copy for NozzleBlobDetectMode`

##### `impl Debug for NozzleBlobDetectMode`

- <span id="nozzleblobdetectmode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for NozzleBlobDetectMode`

##### `impl Hash for NozzleBlobDetectMode`

- <span id="nozzleblobdetectmode-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for NozzleBlobDetectMode`

- <span id="nozzleblobdetectmode-partialeq-eq"></span>`fn eq(&self, other: &NozzleBlobDetectMode) -> bool` — [`NozzleBlobDetectMode`](../types/control/index.md#nozzleblobdetectmode)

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

  The wire level, `1`-`4` — the inverse of [`from_level`](../types/control/index.md#printspeed).

#### Trait Implementations

##### `impl Clone for PrintSpeed`

- <span id="printspeed-clone"></span>`fn clone(&self) -> PrintSpeed` — [`PrintSpeed`](../types/control/index.md#printspeed)

##### `impl Copy for PrintSpeed`

##### `impl Debug for PrintSpeed`

- <span id="printspeed-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PrintSpeed`

##### `impl Hash for PrintSpeed`

- <span id="printspeed-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for PrintSpeed`

- <span id="printspeed-partialeq-eq"></span>`fn eq(&self, other: &PrintSpeed) -> bool` — [`PrintSpeed`](../types/control/index.md#printspeed)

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

  The `gcode_state` wire value for this status; `None` for [`Unknown`](../types/control/index.md#printstatus).

- <span id="printstatus-is-busy"></span>`fn is_busy(self) -> bool`

  True while a job is in flight — preparing, slicing, running or paused — so the printer
  shouldn't be given new work or motion that could collide with a part.

  `Unknown` is not busy, so a caller gating on safety must treat a missing status
  (`PrinterClient::print_status() == None`) or `Unknown` as "can't confirm idle" itself.

#### Trait Implementations

##### `impl Clone for PrintStatus`

- <span id="printstatus-clone"></span>`fn clone(&self) -> PrintStatus` — [`PrintStatus`](../types/control/index.md#printstatus)

##### `impl Copy for PrintStatus`

##### `impl Debug for PrintStatus`

- <span id="printstatus-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PrintStatus`

##### `impl Hash for PrintStatus`

- <span id="printstatus-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for PrintStatus`

- <span id="printstatus-partialeq-eq"></span>`fn eq(&self, other: &PrintStatus) -> bool` — [`PrintStatus`](../types/control/index.md#printstatus)

### `XcamHaltSensitivity`

```rust
enum XcamHaltSensitivity {
    NeverHalt,
    Low,
    Medium,
    High,
}
```

How eagerly a camera detector halts the print, as `xcam_control_set`'s `halt_print_sensitivity`.

`NeverHalt` only notifies. It is the AI-monitoring level BambuStudio offers alongside the three
`XcamSensitivity` levels the per-detector telemetry reports.

#### Variants

- **`NeverHalt`**

  Notify only.

- **`Low`**

  Least eager to halt.

- **`Medium`**

  Medium.

- **`High`**

  Most eager to halt.

#### Implementations

- <span id="xcamhaltsensitivity-const-all"></span>`const ALL: &'static [XcamHaltSensitivity]`

- <span id="xcamhaltsensitivity-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The value's wire spelling.

#### Trait Implementations

##### `impl Clone for XcamHaltSensitivity`

- <span id="xcamhaltsensitivity-clone"></span>`fn clone(&self) -> XcamHaltSensitivity` — [`XcamHaltSensitivity`](../types/control/index.md#xcamhaltsensitivity)

##### `impl Copy for XcamHaltSensitivity`

##### `impl Debug for XcamHaltSensitivity`

- <span id="xcamhaltsensitivity-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for XcamHaltSensitivity`

- <span id="xcamhaltsensitivity-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for XcamHaltSensitivity`

##### `impl FromStr for XcamHaltSensitivity`

- <span id="xcamhaltsensitivity-fromstr-type-err"></span>`type Err = Error`

- <span id="xcamhaltsensitivity-fromstr-from-str"></span>`fn from_str(s: &str) -> Result<Self, Error>` — [`Error`](../error/index.md#error)

##### `impl Hash for XcamHaltSensitivity`

- <span id="xcamhaltsensitivity-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for XcamHaltSensitivity`

- <span id="xcamhaltsensitivity-partialeq-eq"></span>`fn eq(&self, other: &XcamHaltSensitivity) -> bool` — [`XcamHaltSensitivity`](../types/control/index.md#xcamhaltsensitivity)

##### `impl ToString for XcamHaltSensitivity`

- <span id="xcamhaltsensitivity-tostring-to-string"></span>`fn to_string(&self) -> String`

### `XcamModule`

```rust
enum XcamModule {
    PrintingMonitor,
    SpaghettiDetector,
    PileupDetector,
    ClumpDetector,
    AirprintDetector,
    FirstLayerInspector,
    BuildplateMarkerDetector,
    PlateOffsetSwitch,
    FodCheck,
    ModelMovementCheck,
}
```

A camera detector `xcam_control_set` addresses by `module_name` (BambuStudio `DevPrintOptions.cpp`).

#### Variants

- **`PrintingMonitor`**

  AI monitoring, the older global switch.

- **`SpaghettiDetector`**

  Spaghetti detection.

- **`PileupDetector`**

  Purge chute pile-up detection.

- **`ClumpDetector`**

  Nozzle clumping detection.

- **`AirprintDetector`**

  Camera air-printing detection (not `print_option`'s non-visual one).

- **`FirstLayerInspector`**

  First-layer inspection.

- **`BuildplateMarkerDetector`**

  Build plate marker (plate type) detection.

- **`PlateOffsetSwitch`**

  Build plate alignment detection.

- **`FodCheck`**

  Foreign object detection.

- **`ModelMovementCheck`**

  Displacement detection.

#### Implementations

- <span id="xcammodule-const-all"></span>`const ALL: &'static [XcamModule]`

- <span id="xcammodule-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The value's wire spelling.

- <span id="xcammodule-takes-sensitivity"></span>`const fn takes_sensitivity(self) -> bool`

  Whether BambuStudio sends a `halt_print_sensitivity` with this module.

#### Trait Implementations

##### `impl Clone for XcamModule`

- <span id="xcammodule-clone"></span>`fn clone(&self) -> XcamModule` — [`XcamModule`](../types/control/index.md#xcammodule)

##### `impl Copy for XcamModule`

##### `impl Debug for XcamModule`

- <span id="xcammodule-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for XcamModule`

- <span id="xcammodule-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for XcamModule`

##### `impl FromStr for XcamModule`

- <span id="xcammodule-fromstr-type-err"></span>`type Err = Error`

- <span id="xcammodule-fromstr-from-str"></span>`fn from_str(s: &str) -> Result<Self, Error>` — [`Error`](../error/index.md#error)

##### `impl Hash for XcamModule`

- <span id="xcammodule-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for XcamModule`

- <span id="xcammodule-partialeq-eq"></span>`fn eq(&self, other: &XcamModule) -> bool` — [`XcamModule`](../types/control/index.md#xcammodule)

##### `impl ToString for XcamModule`

- <span id="xcammodule-tostring-to-string"></span>`fn to_string(&self) -> String`

### `ControlAccess`

```rust
enum ControlAccess {
    Full,
    ReadOnly(ReadOnlyReason),
    Unknown,
}
```

Whether the printer accepts this client's control commands.

Returned by [`connect_mqtt()`](#printerclient) and delivered by
[`poll_telemetry()`](#printerclient) as
[`TelemetryEvent::ControlAccess`](types/index.md#telemetryevent) when it changes. It is
information only: commands are sent whatever it says, and a printer that refuses one answers
with a [`CommandRefusal`](command/index.md#commandrefusal).

The [`Display`](fmt::Display) text is written for a user to read.

#### Variants

- **`Full`**

  Developer Mode is on, so the printer accepts commands.

- **`ReadOnly`**

  The printer refuses most control commands; status, files and the camera still work.

- **`Unknown`**

  The printer hasn't shown yet whether Developer Mode is on.
  
  Usual right after connecting to a printer that reports the mode, since that comes with its
  first full report. P1 and A1 printers never report it. On those, `connect_mqtt()` and
  `connect_all()` ask with a harmless query, which needs a real clock
  ([`with_timer()`](#printerclient)). A client that connects lazily, or
  gets no answer, learns it from the printer's reply to a command, or from the caller
  ([`with_developer_mode_override()`](#printerclient)).
  Don't read it as [`Full`](access/index.md#controlaccess).

#### Trait Implementations

##### `impl Clone for ControlAccess`

- <span id="controlaccess-clone"></span>`fn clone(&self) -> ControlAccess` — [`ControlAccess`](#controlaccess)

##### `impl Debug for ControlAccess`

- <span id="controlaccess-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for ControlAccess`

- <span id="controlaccess-default"></span>`fn default() -> ControlAccess` — [`ControlAccess`](#controlaccess)

##### `impl Display for ControlAccess`

- <span id="controlaccess-display-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for ControlAccess`

##### `impl PartialEq for ControlAccess`

- <span id="controlaccess-partialeq-eq"></span>`fn eq(&self, other: &ControlAccess) -> bool` — [`ControlAccess`](#controlaccess)

##### `impl ToString for ControlAccess`

- <span id="controlaccess-tostring-to-string"></span>`fn to_string(&self) -> String`

### `ReadOnlyReason`

```rust
enum ReadOnlyReason {
    SigningKeyRequired,
}
```

Why a printer is read-only for this client.

#### Variants

- **`SigningKeyRequired`**

  Developer Mode is off, so the printer wants commands signed, and this client doesn't sign them.

#### Trait Implementations

##### `impl Clone for ReadOnlyReason`

- <span id="readonlyreason-clone"></span>`fn clone(&self) -> ReadOnlyReason` — [`ReadOnlyReason`](#readonlyreason)

##### `impl Debug for ReadOnlyReason`

- <span id="readonlyreason-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for ReadOnlyReason`

- <span id="readonlyreason-display-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for ReadOnlyReason`

##### `impl PartialEq for ReadOnlyReason`

- <span id="readonlyreason-partialeq-eq"></span>`fn eq(&self, other: &ReadOnlyReason) -> bool` — [`ReadOnlyReason`](#readonlyreason)

##### `impl ToString for ReadOnlyReason`

- <span id="readonlyreason-tostring-to-string"></span>`fn to_string(&self) -> String`

### `AckExpectation`

```rust
enum AckExpectation {
    Echoes,
    SettlesOnPublish,
}
```

Whether the printer answers a command with an echo of its `sequence_id`.

#### Variants

- **`Echoes`**

  The printer echoes the command.
  
  Confirmed on a P1S for every command bambino sends except `pushall`
  (`reference/03_mqtt_telemetry.md` §REF-MQTT-ACK); other models are unmeasured.

- **`SettlesOnPublish`**

  The printer sends no echo, so publishing is the whole outcome.
  
  `pushall` is the one such command: it triggers a state dump instead
  [REF-MQTT-LIFECYCLE].

#### Trait Implementations

##### `impl Clone for AckExpectation`

- <span id="ackexpectation-clone"></span>`fn clone(&self) -> AckExpectation` — [`AckExpectation`](command/index.md#ackexpectation)

##### `impl Copy for AckExpectation`

##### `impl Debug for AckExpectation`

- <span id="ackexpectation-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AckExpectation`

##### `impl Hash for AckExpectation`

- <span id="ackexpectation-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AckExpectation`

- <span id="ackexpectation-partialeq-eq"></span>`fn eq(&self, other: &AckExpectation) -> bool` — [`AckExpectation`](command/index.md#ackexpectation)

### `CommandOutcome`

```rust
enum CommandOutcome {
    Accepted,
    Refused(CommandRefusal),
    NoVerdict,
    TimedOut,
    ConnectionLost,
    SettledOnPublish,
}
```

The terminal outcome of one published command.

#### Variants

- **`Accepted`**

  The printer echoed the command with `result: "success"` and no error code.
  
  Confirms receipt only, not that the command had any effect — see the module docs.

- **`Refused`**

  The printer echoed the command with a failure verdict.

- **`NoVerdict`**

  The printer echoed the command without any verdict.
  
  bambuddy #2732 records a P1S (01.10.00.00) answering commands it refused with a bare
  `{command, sequence_id}` and neither `result` nor `err_code`. Receipt is all
  this proves; it is not success.

- **`TimedOut`**

  No echo arrived before the command's deadline.
  
  Not evidence of rejection: the command may still have been executed. Deadlines are
  [`set_command_timeout()`](#printerclient) from publish, and are
  only measured with a real clock ([`with_timer()`](#printerclient)).

- **`ConnectionLost`**

  The MQTT session ended between publish and echo, so no echo can arrive.
  
  Sessions use Clean Session and subscribe afresh, and an echo arrives within milliseconds
  while a reconnect takes seconds, so an answer addressed to the old session is never
  delivered on the new one. The command may still have been executed.

- **`SettledOnPublish`**

  The command never echoes ([`AckExpectation::SettlesOnPublish`](command/index.md#ackexpectation)), so publishing was the
  whole outcome.

#### Trait Implementations

##### `impl Clone for CommandOutcome`

- <span id="commandoutcome-clone"></span>`fn clone(&self) -> CommandOutcome` — [`CommandOutcome`](command/index.md#commandoutcome)

##### `impl Debug for CommandOutcome`

- <span id="commandoutcome-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for CommandOutcome`

##### `impl PartialEq for CommandOutcome`

- <span id="commandoutcome-partialeq-eq"></span>`fn eq(&self, other: &CommandOutcome) -> bool` — [`CommandOutcome`](command/index.md#commandoutcome)

### `SigningRefusal`

```rust
enum SigningRefusal {
    NotSigned,
}
```

Why the printer refused a command over its signature.

#### Variants

- **`NotSigned`**

  The command wasn't signed, and with Developer Mode off the printer requires it.

#### Trait Implementations

##### `impl Clone for SigningRefusal`

- <span id="signingrefusal-clone"></span>`fn clone(&self) -> SigningRefusal` — [`SigningRefusal`](command/index.md#signingrefusal)

##### `impl Copy for SigningRefusal`

##### `impl Debug for SigningRefusal`

- <span id="signingrefusal-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for SigningRefusal`

- <span id="signingrefusal-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for SigningRefusal`

##### `impl Hash for SigningRefusal`

- <span id="signingrefusal-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for SigningRefusal`

- <span id="signingrefusal-partialeq-eq"></span>`fn eq(&self, other: &SigningRefusal) -> bool` — [`SigningRefusal`](command/index.md#signingrefusal)

##### `impl ToString for SigningRefusal`

- <span id="signingrefusal-tostring-to-string"></span>`fn to_string(&self) -> String`

### `Channel`

```rust
enum Channel {
    Mqtt,
    Ftps,
    Camera,
}
```

One of [`PrinterClient`](#printerclient)'s connection channels.

#### Variants

- **`Mqtt`**

  The MQTT command/telemetry session.

- **`Ftps`**

  The FTPS storage session.

- **`Camera`**

  The binary-JPEG camera stream.

#### Trait Implementations

##### `impl Clone for Channel`

- <span id="channel-clone"></span>`fn clone(&self) -> Channel` — [`Channel`](#channel)

##### `impl Copy for Channel`

##### `impl Debug for Channel`

- <span id="channel-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for Channel`

##### `impl Hash for Channel`

- <span id="channel-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for Channel`

- <span id="channel-partialeq-eq"></span>`fn eq(&self, other: &Channel) -> bool` — [`Channel`](#channel)

### `FileTime`

```rust
enum FileTime {
    Calendar {
        at: crate::ftps::FtpTimestamp,
        year_inferred: bool,
    },
    NoYear {
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
    },
    Unix(u64),
    Unknown,
}
```

When a [`PrinterFile`](#printerfile) was last modified, in the form the service that listed it gives.

Every form is the printer's own clock at the time it wrote the file, and Bambu printers in
LAN mode often run months behind real time (see [`CurrentDateTime`](../ftps/parser/index.md#currentdatetime)).

#### Variants

- **`Calendar`**

  A calendar time from FTPS: a listing's, with no seconds, or an `MDTM` reply's, to the second.

- **`NoYear`**

  A calendar time from an FTPS listing that left the year out, with no reference clock to rebuild it.
  
  Happens without `std`, where there is no host clock, or with a host clock that was never
  set (one reading before 2000, as an embedded clock that never synced does). Turn on
  [`with_printer_clock_probe`](#printerclient) to get the year
  from the printer's clock.

- **`Unix`**

  Unix seconds, as the file tunnel reports them, or laid over an FTPS folder listing's entry by [`PrinterClient::list_folder`](#printerclient).

- **`Unknown`**

  The listing gave no time.

#### Trait Implementations

##### `impl Clone for FileTime`

- <span id="filetime-clone"></span>`fn clone(&self) -> FileTime` — [`FileTime`](#filetime)

##### `impl Copy for FileTime`

##### `impl Debug for FileTime`

- <span id="filetime-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FileTime`

##### `impl PartialEq for FileTime`

- <span id="filetime-partialeq-eq"></span>`fn eq(&self, other: &FileTime) -> bool` — [`FileTime`](#filetime)

### `FolderEntry`

```rust
enum FolderEntry {
    Folder(FtpsFolder),
    File(PrinterFile),
}
```

One entry of an FTPS directory listing: a folder, or a file.

#### Variants

- **`Folder`**

  A sub-directory.

- **`File`**

  A file, always on [`StorageKind::External`](files/index.md#storagekind) and addressed over FTPS.

#### Trait Implementations

##### `impl Clone for FolderEntry`

- <span id="folderentry-clone"></span>`fn clone(&self) -> FolderEntry` — [`FolderEntry`](#folderentry)

##### `impl Debug for FolderEntry`

- <span id="folderentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FolderEntry`

##### `impl PartialEq for FolderEntry`

- <span id="folderentry-partialeq-eq"></span>`fn eq(&self, other: &FolderEntry) -> bool` — [`FolderEntry`](#folderentry)

### `ModelCheck`

```rust
enum ModelCheck {
    Enforce,
    Skip,
}
```

Whether [`PrinterClient::upload_file`](#printerclient) checks the model a `.3mf` was sliced for against the printer's.

A file's start G-code is written for the model it was sliced for, and a file for another model
can command moves past this printer's travel (#657); see [`SlicedFor`](../mqtt/index.md).

#### Variants

- **`Enforce`**

  Refuse a file sliced for a model the printer doesn't accept, or that records none, before
  anything is sent. The default choice.

- **`Skip`**

  Send the file whatever it was sliced for. Don't add this casually; see
  [`PrintJobConfig::model_unchecked`](../mqtt/index.md).
  
  A file the reader can't parse (not a ZIP, or an unsliced project) is sent too, with no
  [`PrinterFile::sliced_for`](files/index.md#printerfile).

#### Trait Implementations

##### `impl Clone for ModelCheck`

- <span id="modelcheck-clone"></span>`fn clone(&self) -> ModelCheck` — [`ModelCheck`](#modelcheck)

##### `impl Copy for ModelCheck`

##### `impl Debug for ModelCheck`

- <span id="modelcheck-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for ModelCheck`

- <span id="modelcheck-default"></span>`fn default() -> ModelCheck` — [`ModelCheck`](#modelcheck)

##### `impl Eq for ModelCheck`

##### `impl PartialEq for ModelCheck`

- <span id="modelcheck-partialeq-eq"></span>`fn eq(&self, other: &ModelCheck) -> bool` — [`ModelCheck`](#modelcheck)

### `StorageKind`

```rust
enum StorageKind {
    External,
    Internal,
}
```

Where a [`PrinterFile`](#printerfile) is stored.

**Neither kind says which medium it is.** No upstream source tells a microSD card from a USB
stick, per model or in telemetry, so bambino can't either (`reference/08_file_service.md`,
"Naming storages to a user"). BambuStudio's send dialog calls the two "External" and
"Cache". Its file browser calls them "External" and "Internal".

Which storages a printer has is reported live: [`PrinterClient::upload_storages`](#printerclient) reads both.
For a printer not connected yet, the model's answer is
[`ModelQuirks::internal_storage_support`](../quirks/index.md#modelquirks)
and [`external_storage_support`](../quirks/index.md#modelquirks), each
with its provenance.

- Internal storage exists when the file tunnel's storage list
  ([`FileTunnel::media_ability`](../file_tunnel/index.md)) holds
  `emmc`. BambuStudio builds its send dialog's targets from that list and shows every
  other label as "External".
- External storage's state is `crate::client::Telemetry::sdcard_status`. An H2S has reported
  `sdcard: true` for its eMMC, so on a printer whose list holds `emmc` the flag may not be
  about a removable medium.

#### Variants

- **`External`**

  The removable card or USB stick: everything FTPS serves [REF-FTPS-OPS].
  
  bambino can't tell which of the two a printer has (see [`StorageKind`](#storagekind)).

- **`Internal`**

  The printer's internal storage, which only the port-6000 file tunnel reaches.
  
  [`PrinterClient::tunnel_list_files`](#printerclient) lists it on a printer that serves the tunnel, and
  [`PrinterClient::upload_file`](#printerclient) sends to it over the tunnel. FTPS never reaches it.

#### Trait Implementations

##### `impl Clone for StorageKind`

- <span id="storagekind-clone"></span>`fn clone(&self) -> StorageKind` — [`StorageKind`](#storagekind)

##### `impl Copy for StorageKind`

##### `impl Debug for StorageKind`

- <span id="storagekind-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for StorageKind`

##### `impl Hash for StorageKind`

- <span id="storagekind-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for StorageKind`

- <span id="storagekind-partialeq-eq"></span>`fn eq(&self, other: &StorageKind) -> bool` — [`StorageKind`](#storagekind)

### `PlateSource`

```rust
enum PlateSource {
    Telemetry,
    StartCommand,
    ProjectFile,
}
```

Where a running job's plate number came from; see the module doc for the chain.

#### Variants

- **`Telemetry`**

  Telemetry's `plate_idx`.

- **`StartCommand`**

  The `param` of the `project_file` start command the printer echoed for this job.

- **`ProjectFile`**

  The job's `.3mf`, which holds G-code for this plate only.

#### Trait Implementations

##### `impl Clone for PlateSource`

- <span id="platesource-clone"></span>`fn clone(&self) -> PlateSource` — [`PlateSource`](#platesource)

##### `impl Copy for PlateSource`

##### `impl Debug for PlateSource`

- <span id="platesource-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PlateSource`

##### `impl PartialEq for PlateSource`

- <span id="platesource-partialeq-eq"></span>`fn eq(&self, other: &PlateSource) -> bool` — [`PlateSource`](#platesource)

### `TelemetryEvent`

```rust
enum TelemetryEvent {
    Report(Box<crate::types::TelemetryReport>, crate::mqtt::MqttMessage),
    Command(super::command::CommandResolution, Option<crate::mqtt::MqttMessage>),
    Unknown(crate::mqtt::MqttMessage),
    ControlAccess(super::access::ControlAccess),
}
```

Typed telemetry event from the printer's MQTT channel.

The library deserializes wire payloads into structured types so consumers don't
have to reimplement JSON parsing and model-quirk handling. Raw access is always
available via [`into_raw`](types/index.md#telemetryevent).

#### Variants

- **`Report`**

  State telemetry update (print status, device hardware, or both).

- **`Command`**

  The terminal outcome of a command this client published.
  
  Carries the echo that decided it, or `None` for an outcome no message produced
  ([`CommandOutcome::TimedOut`](command/index.md#commandoutcome), [`CommandOutcome::ConnectionLost`](command/index.md#commandoutcome)).

- **`Unknown`**

  Payload that didn't match any known telemetry structure, including command echoes for
  `sequence_id`s this client did not send (other clients share the report topic).

- **`ControlAccess`**

  Whether the printer accepts this client's commands, when that changed since the client last said.
  
  [`connect_mqtt()`](#printerclient) returns the first value.
  The access is [`ControlAccess::Unknown`](access/index.md#controlaccess) on a new connection until the printer shows it,
  so a reconnect can deliver that and then the value again.

#### Implementations

- <span id="telemetryevent-into-raw"></span>`fn into_raw(self) -> Option<MqttMessage>` — [`MqttMessage`](../mqtt/client/index.md#mqttmessage)

  Consumes the event and returns the underlying raw MQTT message, if one produced it.

  `None` for a [`Command`](types/index.md#telemetryevent) outcome that no message produced, and for
  [`ControlAccess`](types/index.md#telemetryevent).

- <span id="telemetryevent-raw"></span>`fn raw(&self) -> Option<&MqttMessage>` — [`MqttMessage`](../mqtt/client/index.md#mqttmessage)

  Returns a reference to the underlying raw MQTT message, if one produced it.

  `None` for a [`Command`](types/index.md#telemetryevent) outcome that no message produced, and for
  [`ControlAccess`](types/index.md#telemetryevent).

- <span id="telemetryevent-report"></span>`fn report(&self) -> Option<&TelemetryReport>` — [`TelemetryReport`](../types/telemetry/index.md#telemetryreport)

  Returns the typed report if this is a `Report` variant.

- <span id="telemetryevent-command"></span>`fn command(&self) -> Option<&CommandResolution>` — [`CommandResolution`](command/index.md#commandresolution)

  Returns the command resolution if this is a `Command` variant.

#### Trait Implementations

##### `impl Clone for TelemetryEvent`

- <span id="telemetryevent-clone"></span>`fn clone(&self) -> TelemetryEvent` — [`TelemetryEvent`](types/index.md#telemetryevent)

##### `impl Debug for TelemetryEvent`

- <span id="telemetryevent-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`


---

## Traits

### `UploadSource`

```rust
trait UploadSource { ... }
```


A file's bytes, read by offset, for an upload.

The read is positional because the file tunnel's init reply can ask to resume from an offset,
and the whole file's MD5 goes on the last chunk, so the bytes before that offset are read
too. It is async so an SD-card read doesn't block an embassy executor.

Implemented for `&[u8]` and for `&mut S` of any source, so an upload takes a source by value:
a slice directly, or a file as `&mut file`.

#### Required Methods

- `fn len(&self) -> u64`

  Total size in bytes, known before the upload starts.

- `fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error>`

  Reads up to `buf.len()` bytes starting at `offset` into `buf`, and returns how many.

  Returning 0 for an `offset` before [`len`](../upload/index.md#uploadsource) is a short source, which fails the
  upload.

  # Errors

  Whatever the source's own read fails with.

#### Provided Methods 

- `fn is_empty(&self) -> bool`

  Whether the source holds no bytes.

#### Implementors

- `&[u8]`
- `&mut S`


---

## Constants

### `TUNNEL_STORAGE_UNAVAILABLE`
```rust
const TUNNEL_STORAGE_UNAVAILABLE: i64 = 17i64;
```

The file tunnel `result` for a storage that isn't there: no stick in the port, or no internal storage (`STORAGE_UNAVAILABLE`).

An H2C on `01.02.00.00` with no stick answers it for every label, internal ones included.

### `HOMING_WAIT_TIMEOUT`
```rust
const HOMING_WAIT_TIMEOUT: core::time::Duration;
```

How long [`PrinterClient::wait_for_homing`](#printerclient) waits for a homing cycle to complete.

Homing took up to ~46s across wire-confirmed P1S runs [REF-HOMEFLAG]; 90s leaves margin.

### `DEFAULT_COMMAND_TIMEOUT`
```rust
const DEFAULT_COMMAND_TIMEOUT: core::time::Duration;
```

Default command timeout; override with [`PrinterClient::with_command_timeout`](#printerclient).

### `DEFAULT_CONNECT_TIMEOUT`
```rust
const DEFAULT_CONNECT_TIMEOUT: core::time::Duration;
```

Default bound on each channel's dial+TLS+handshake; override with [`PrinterClient::with_connect_timeout`](#printerclient).

### `KEEPALIVE_TICK_SECS`
```rust
const KEEPALIVE_TICK_SECS: u32 = 15u32;
```

How often to call [`PrinterClient::keepalive_tick`]: half the 30s keepalive this client
advertises in CONNECT, so a missed tick still leaves margin before the broker's 45s cutoff.

### `SEQUENCE_ID_FLOOR`
```rust
const SEQUENCE_ID_FLOOR: u64 = 30_000u64;
```

Lowest `sequence_id` this client mints, above every range another party on the shared report topic is known to use.

Every subscriber receives every client's command echoes on the one report topic, so an id
minted inside someone else's range can be mistaken for theirs, and theirs for ours. The
printer's `push_status` counter and bambuddy's counter both start near 0 (bambuddy also
hardcodes `"0"` for pause/resume/stop), and BambuStudio reserves `20000..30000`
(`DevUtil.h` `STUDIO_START_SEQ_ID`/`STUDIO_END_SEQ_ID`) — it raises an error dialog for any
echo in that range carrying an `err_code`, so an id of ours landing there would pop dialogs
in a user's open BambuStudio.

