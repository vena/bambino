*[bambino](../../index.md) / [types](../index.md) / [version](index.md)*

---

# Module `version`

Firmware version information returned by the `get_version` command.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`VersionInfo`](#versioninfo) | struct | Typed response from a `get_version` command containing all expansion bus modules. |
| [`VersionModule`](#versionmodule) | struct | Hardware or firmware module entry from the printer's expansion bus version database. |
| [`OTA_MODULE_NAME`](#ota-module-name) | const | Name of the module carrying the printer's own controller firmware. |

## Types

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

- <span id="versioninfo-from-reply"></span>`fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>>` — [`Error`](../../error/index.md#error)

  Reads a `get_version` reply out of a report-topic payload.

  Reads the fields under `info`, falling back to the top level, which is where the reply
  sits on the wire. Works on the payload of a `TelemetryEvent::Command` message and of a
  `TelemetryEvent::Unknown` one (a reply to another client's request) alike.

  - `None`: the payload is not a `get_version` reply (another or no `command`, or not JSON).
  - `Some(Err(Error::Serialization(_)))`: it names `get_version` but doesn't parse.
  - `Some(Ok(_))`: parsed.

  The `sequence_id` is not checked; matching a reply to a request is the command handle's job.

- <span id="versioninfo-module"></span>`fn module(&self, name: &str) -> Option<&VersionModule>` — [`VersionModule`](#versionmodule)

  The module named `name` (e.g. [`OTA_MODULE_NAME`](#ota-module-name), `"esp32"`, `"mc"`), if reported.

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

- <span id="versioninfo-clone"></span>`fn clone(&self) -> VersionInfo` — [`VersionInfo`](#versioninfo)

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

- <span id="versionmodule-clone"></span>`fn clone(&self) -> VersionModule` — [`VersionModule`](#versionmodule)

##### `impl Debug for VersionModule`

- <span id="versionmodule-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for VersionModule`

- <span id="versionmodule-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for VersionModule`


---

## Constants

### `OTA_MODULE_NAME`
```rust
const OTA_MODULE_NAME: &str;
```

Name of the module carrying the printer's own controller firmware.

