# Crate `bambino`

**Version:** 0.1.0

Talk to Bambu Lab 3D printers over your local network.

`bambino` is an async Rust library that speaks the Bambu Lab LAN protocol —
MQTT for commands and telemetry, implicit FTPS and the port-6000 file tunnel for
file management, the port-6000 binary camera stream, and SSDP for printer
discovery. It compiles to three targets from one codebase:

| Target | Runtime | TLS | Feature flags |
|--------|---------|-----|---------------|
| Host (desktop/server) | tokio | rustls | `default` = `["std", "tokio"]` |
| ESP-IDF (ESP32, FreeRTOS) | std threads | ESP-TLS | `esp-idf` |
| Bare-metal (embassy) | embassy | mbedtls-rs | `embassy` with `default-features = false` (implies `alloc`) |

All network I/O goes through abstract traits in the [`io`](io/index.md) module, so library
code never touches `tokio::` or `std::net::` directly.

# Quick start

```rust,ignore
use bambino::client::{PrinterClient, TelemetryEvent};
use bambino::identity::PrinterIdentity;
use bambino::io::TlsVersions;
use bambino::io::tokio::{TokioRawStreamFactory, TokioTlsConnector, TokioTimer};

async fn example() -> Result<(), bambino::Error> {
    // Printer certs chain to BBL's private CA, absent from OS trust stores;
    // skip verification unless you can supply that CA
    let tls = TokioTlsConnector::unverified(TlsVersions::Default);

    // Create a lazy client — MQTT connects automatically on first use
    let mut printer = PrinterClient::new(
        tls, TokioRawStreamFactory,
        PrinterIdentity::new("192.168.1.100", "SERIAL123456", "12345678"),
    )
    .with_timer(TokioTimer::new());

    // First method call triggers the MQTT connection
    printer.request_pushall().await?;

    loop {
        match printer.poll_telemetry().await? {
            TelemetryEvent::Report(report, _raw) => {
                if let Some(bed) = report.bed_temperatures() {
                    println!("Bed: {}°C / {}°C target", bed.actual, bed.target);
                }
            }
            // Every command's outcome: accepted, refused, no verdict, timed out, or lost
            TelemetryEvent::Command(resolution, _raw) => {
                println!("{}: {:?}", resolution.handle.command(), resolution.outcome);
            }
            // Whether the printer accepts commands; read-only with Developer Mode off
            TelemetryEvent::ControlAccess(access) => println!("{access}"),
            TelemetryEvent::Unknown(_) => {}
        }
    }
}
```

# Feature flags

| Flag | What it enables |
|------|-----------------|
| `std` | Standard library, `serde`/`serde_json` std features |
| `tokio` | Tokio runtime, rustls TLS (implies `std`) |
| `cli` | The `bambino-cli` binary (implies `tokio`) |
| `esp-idf` | ESP-IDF (`esp-idf-svc`) on ESP32 FreeRTOS targets (implies `std`) |
| `embassy` | Embassy async runtime, mbedtls-rs TLS, embassy-net (implies `alloc`; pair with `default-features = false` / `--no-default-features` for a no_std build, since features only add) |
| `alloc` | Heap allocation for `no_std` environments (String, Vec, format!) |

# Module guide

- [`identity`](identity/index.md) — [`PrinterIdentity`](identity/index.md#printeridentity), the IP + serial + access code bundle every
  connection is built from.
- [`client`](client/index.md) — The main entry point. [`PrinterClient`](client/index.md#printerclient) coordinates MQTT, FTPS,
  the file tunnel and the binary camera in one interface, with methods for thermal
  control, motion, print jobs, files, etc. It routes each file call to FTPS or the
  tunnel by printer and storage, and applies the model's quirks itself.
- [`mqtt`](mqtt/index.md) — Low-level MQTT v3.1.1 client and command serialization.
- [`ftps`](ftps/index.md#ftps) — Low-level implicit FTPS client for SD card file operations.
- [`file_tunnel`](file_tunnel/index.md) — Low-level port-6000 file service on newer printers: internal storage and
  the running job's files.
- [`upload`](upload/index.md) — [`UploadSource`](upload/index.md#uploadsource), the byte source an upload reads its file from a chunk
  at a time, so a large `.3mf` can stream from an SD card instead of sitting in RAM.
- [`discovery`](discovery/index.md) — SSDP-based printer discovery on the local network.
- [`types`](client/types/index.md#types) — Telemetry schemas, version info, and shared data types.
- [`models`](models/index.md) — Printer model identification from serial numbers.
- [`quirks`](quirks/index.md) — Per-model behavioral differences (fan mapping, door sensors, temp limits, etc.).
- [`io`](io/index.md) — Transport abstraction traits ([`AsyncIo`](io/index.md#asyncio), [`TlsConnector`](io/index.md#tlsconnector), etc.).
- [`ams`](ams/index.md) — AMS filament system helpers (slot mapping, presence detection).
- [`camera`](camera/index.md) — Camera streaming protocols (binary JPEG on port 6000, RTSPS on port 322).
- [`diagnostics`](diagnostics/index.md) — HMS alert decoding and K-profile (Linear Advance) management.
- [`error`](error/index.md#error) — The unified [`Error`](https://docs.rs/asn1_rs/latest/asn1_rs/error/enum.Error.html) type.

`mqtt`, `ftps` and `file_tunnel` are building blocks below `PrinterClient`: calling them
directly skips its storage routing and model checks (safety limits, the sliced-for-model
check).

## Contents

- [Modules](#modules)
  - [`ams`](ams/index.md)
  - [`camera`](camera/index.md)
  - [`client`](client/index.md)
  - [`diagnostics`](diagnostics/index.md)
  - [`discovery`](discovery/index.md)
  - [`error`](#error)
  - [`file_tunnel`](file_tunnel/index.md)
  - [`ftps`](ftps/index.md)
  - [`identity`](identity/index.md)
  - [`io`](io/index.md)
  - [`models`](models/index.md)
  - [`mqtt`](mqtt/index.md)
  - [`quirks`](quirks/index.md)
  - [`types`](#types)
  - [`upload`](upload/index.md)
- [Types](#types)
- [Functions](#functions)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`ams`](ams/index.md) | mod | # AMS Filament System |
| [`camera`](camera/index.md) | mod | # Camera & Video Streaming |
| [`client`](client/index.md) | mod | # Printer Client |
| [`diagnostics`](diagnostics/index.md) | mod | # Diagnostics & Calibration |
| [`discovery`](discovery/index.md) | mod | # Printer Discovery (SSDP) |
| [`error`](#error) | mod | # Error Types |
| [`file_tunnel`](file_tunnel/index.md) | mod | # Port-6000 File Tunnel |
| [`ftps`](ftps/index.md) | mod | # FTPS File Transfer Client |
| [`identity`](identity/index.md) | mod | # Printer Identity |
| [`io`](io/index.md) | mod | # Transport Abstraction Layer |
| [`models`](models/index.md) | mod | # Printer Model Identification |
| [`mqtt`](mqtt/index.md) | mod | # MQTT Client & Command Serialization |
| [`quirks`](quirks/index.md) | mod | # Model-Specific Quirks |
| [`types`](#types) | mod | # Types & Telemetry Schemas |
| [`upload`](upload/index.md) | mod | The caller-supplied byte source an upload reads its file from, a chunk at a time. |

## Modules

- [`ams`](ams/index.md) — # AMS Filament System
- [`camera`](camera/index.md) — # Camera & Video Streaming
- [`client`](client/index.md) — # Printer Client
- [`diagnostics`](diagnostics/index.md) — # Diagnostics & Calibration
- [`discovery`](discovery/index.md) — # Printer Discovery (SSDP)
- [`error`](error/index.md#error) — # Error Types
- [`file_tunnel`](file_tunnel/index.md) — # Port-6000 File Tunnel
- [`ftps`](ftps/index.md#ftps) — # FTPS File Transfer Client
- [`identity`](identity/index.md) — # Printer Identity
- [`io`](io/index.md) — # Transport Abstraction Layer
- [`models`](models/index.md) — # Printer Model Identification
- [`mqtt`](mqtt/index.md) — # MQTT Client & Command Serialization
- [`quirks`](quirks/index.md) — # Model-Specific Quirks
- [`types`](types/index.md#types) — # Types & Telemetry Schemas
- [`upload`](upload/index.md) — The caller-supplied byte source an upload reads its file from, a chunk at a time.


---

## Types

### `PrinterIdentity`

```rust
struct PrinterIdentity {
    pub ip: String,
    pub serial: String,
    pub access_code: String,
    pub model: crate::models::PrinterModel,
}
```

Address, serial number, and access code identifying one printer on the LAN.

[`Debug`](https://docs.rs/core/latest/core/fmt/trait.Debug.html) is implemented manually to redact `access_code`; see the impl below.

#### Fields

- **`ip`**: `String`

  LAN IP address or hostname of the printer.

- **`serial`**: `String`

  Printer's serial number, used for TLS SNI and MQTT topic scoping.

- **`access_code`**: `String`

  Printer's local network access code (found in its LAN-only settings screen).

- **`model`**: `crate::models::PrinterModel`

  Printer model, used for quirks dispatch. Derivable from `serial` via
  [`resolve_model`](models/index.md#resolve-model); see [`PrinterIdentity::new`](identity/index.md#printeridentity) for the common case.

#### Implementations

- <span id="printeridentity-new"></span>`fn new(ip: impl Into<String>, serial: impl Into<String>, access_code: impl Into<String>) -> Self`

  Builds an identity, deriving `model` from `serial` via [`resolve_model`](models/index.md#resolve-model).

  To use a specific model regardless of what the serial prefix implies, chain
  [`with_model`](identity/index.md#printeridentity); for a discovered printer, use
  [`SsdpDevice::into_identity`](discovery/index.md), which keeps the
  model discovery resolved from its headers.

- <span id="printeridentity-with-model"></span>`fn with_model(self, model: PrinterModel) -> Self` — [`PrinterModel`](models/index.md#printermodel)

  Replaces the model `new()` derived from the serial.

- <span id="printeridentity-try-new"></span>`fn try_new(ip: impl Into<String>, serial: impl Into<String>, access_code: impl Into<String>) -> Result<Self, Error>` — [`Error`](error/index.md#error)

  Like [`PrinterIdentity::new`](identity/index.md#printeridentity), but rejects a malformed serial or access code up front.

- <span id="printeridentity-validate"></span>`fn validate(&self) -> Result<(), Error>` — [`Error`](error/index.md#error)

  Checks the serial and access code with [`validate_serial`](identity/index.md#validate-serial) and [`validate_access_code`](identity/index.md#validate-access-code).

  `ip` is not checked: it may be a hostname, which only the dial can resolve.

#### Trait Implementations

##### `impl Clone for PrinterIdentity`

- <span id="printeridentity-clone"></span>`fn clone(&self) -> PrinterIdentity` — [`PrinterIdentity`](identity/index.md#printeridentity)

##### `impl Debug for PrinterIdentity`

- <span id="printeridentity-debug-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for PrinterIdentity`

##### `impl PartialEq for PrinterIdentity`

- <span id="printeridentity-partialeq-eq"></span>`fn eq(&self, other: &PrinterIdentity) -> bool` — [`PrinterIdentity`](identity/index.md#printeridentity)

### `Error`

```rust
enum Error {
    Network(crate::io::SocketError),
    TimerFailure(crate::io::TimerError),
    ProtocolViolation(std::borrow::Cow<'static, str>),
    Serialization(std::borrow::Cow<'static, str>),
    NotConfigured(std::borrow::Cow<'static, str>),
    Liveness(crate::mqtt::Liveness),
    AccessDenied,
    Timeout,
    DiskWriteFailure,
    FtpReply {
        command: &'static str,
        code: u16,
        text: std::borrow::Cow<'static, str>,
    },
    TunnelReply {
        command: &'static str,
        result: i64,
    },
    ModelMismatch(std::borrow::Cow<'static, str>),
    Backpressure,
    InvalidArgument(std::borrow::Cow<'static, str>),
    NotSliced(std::borrow::Cow<'static, str>),
    InvalidProjectFile(std::borrow::Cow<'static, str>),
    MappingMismatch(Vec<crate::ams::MappingFinding>),
    InvalidState(std::borrow::Cow<'static, str>),
    DryingBlocked(crate::types::telemetry::DryBlockReason),
    Cancelled,
    UploadIncomplete {
        path: String,
        may_have_replaced: bool,
        cause: Box<Error>,
    },
}
```

Unified error type for the `bambino` crate.

This enum wraps all protocol, serialization, and transport-level failures. `Network` and
`TimerFailure` return the wrapped I/O error from `source()`, and `UploadIncomplete` its cause.

It is `#[non_exhaustive]`: a `match` on it needs a wildcard arm, so a new variant isn't a
breaking change (#769).

#### Variants

- **`Network`**

  Encapsulates direct socket-level failures on TCP, UDP, or TLS streams.
  
  A failed TLS handshake arrives here too. A rejected certificate is
  [`SocketError::CertificateInvalid`](io/index.md#socketerror), which
  says why; any other handshake failure is the `SocketError` kind that fits it best.

- **`TimerFailure`**

  Encapsulates platform timer/sleep scheduling failures (e.g. ESP-IDF FreeRTOS timer resource exhaustion).

- **`ProtocolViolation`**

  Emitted when a printer violates expected protocol states or emits illegal data lines.
  
  The printer's fault, not the caller's: a misconfigured client is [`Error::NotConfigured`](error/index.md#error),
  a bad argument [`Error::InvalidArgument`](error/index.md#error), a missing capability [`Error::ModelMismatch`](error/index.md#error).

- **`Serialization`**

  A payload failed to serialize (outbound) or deserialize (inbound), with serde's message.

- **`NotConfigured`**

  The client was not configured for the channel a call needs (no `.with_ftps()`, no camera,
  no address on a `from_mqtt()` client).
  
  A code change fixes this, not a retry or a reconnect.

- **`Liveness`**

  The MQTT connection failed a liveness check — see [`Liveness`](mqtt/index.md).
  
  Both conditions mean the connection is unusable; reconnect rather than retry.

- **`AccessDenied`**

  Emitted when the broker refuses the connection with MQTT CONNACK code 4 or 5.
  
  Both codes mean the printer refused the credentials. Usually the 8-character LAN access
  code is wrong or has been rotated (a factory reset regenerates it); on some firmware the
  serial used as the username is the part it rejected, so a caller reporting this should
  name both rather than only the access code. Confirmed against bambuddy, which maps
  CONNACK 4 and 5 to one auth-rejected state on the same reasoning.
  
  A field report (ha-bambulab issue #1863) also attributes code 5 to a printer that is
  powered off or still booting. That is **not** corroborated by either reference client and
  is recorded here as reported, not established — do not present it to a user as a known
  cause without checking it independently.

- **`Timeout`**

  Handshake, read, or write negotiations exceeded designated timeouts.

- **`DiskWriteFailure`**

  Upload verification failed — printer reported unexpected file size after transfer.

- **`FtpReply`**

  The printer's FTP server answered a command with a reply code other than the one it needed.
  
  Carries the server's own code and text, so a `550 No such file` and a `553 Permission
  denied` stay distinguishable. The control channel is still in sync after this error (the
  reply was read in full), so the client remains usable.

- **`TunnelReply`**

  The printer's port-6000 file tunnel answered a request with a failure `result`.
  
  Carries the printer's code; [`file_tunnel::result_name`](file_tunnel/index.md#result-name)
  names the ones BambuStudio defines (`10` is `FILE_NO_EXIST`, `17` `STORAGE_UNAVAILABLE`).
  The reply was read in full, so the tunnel session is still in sync and usable.

- **`ModelMismatch`**

  Emitted when requesting capabilities (e.g. door sensor checking on an open-frame printer) not present on the active model target.

- **`Backpressure`**

  The unacknowledged QoS 1 command queue is full; the command was not sent.
  
  Distinct from [`Timeout`](https://docs.rs/tokio/latest/tokio/time/timeout/struct.Timeout.html) on purpose: saturation is not a transient stall, so the
  natural retry-on-timeout policy is exactly the wrong response — a caller that keeps
  retrying spins against a queue only inbound PUBACKs (or the in-flight entries aging out)
  can drain.

- **`InvalidArgument`**

  Emitted when a caller-supplied argument fails client-side validation (e.g. an unknown
  axis name) before any command is sent to the printer.

- **`NotSliced`**

  The `.3mf` is not a sliced file: it has no `Metadata/slice_info.config`, or that member
  lists no sliced plate.
  
  A project saved with the slicer's Save holds no G-code, so there is nothing to print and no
  `printer_model_id` to check. Export it sliced instead (Bambu Studio's "Export plate sliced
  file"). Distinct from [`Error::InvalidArgument`](error/index.md#error) (a bad name or buffer) and from
  [`Error::InvalidProjectFile`](error/index.md#error) (a `slice_info.config` that can't be read).

- **`InvalidProjectFile`**

  The `.3mf`'s own bytes are faulty or unsupported, whichever route read them.
  
  Not a ZIP archive this crate follows (Zip64, multi-disk, an encrypted member, a method
  other than stored or deflate), a member that fails to inflate or fails its size or CRC-32,
  a file that ends inside its structure, a member over its own read cap (bambino's memory
  bound, not a format limit), or markup or JSON the parsers can't read. Retrying the same
  file, or giving it a larger buffer, gives the same error. Distinct from
  [`Error::InvalidArgument`](error/index.md#error) (a buffer too small for what was asked: retry with more room),
  [`Error::NotSliced`](error/index.md#error) (a readable project with nothing sliced) and
  [`Error::ProtocolViolation`](error/index.md#error) (the printer misbehaved).

- **`MappingMismatch`**

  A job's AMS mapping feeds a filament from a tray that can't print it, and the job asked for the check.
  
  Returned by [`start_print`](client/index.md#printerclient) for a config that
  called [`require_matching_materials`](mqtt/index.md).
  Holds only the blocking findings: an unmapped filament, an unreported or empty tray, or a
  tray of another material. Nothing was published.

- **`InvalidState`**

  Emitted when a command is refused because the printer's observed state cannot act on it.
  
  For example, skipping objects with no job loaded, or extruding while the printer switches
  extruders.
  
  Distinct from [`Error::InvalidArgument`]: the caller's arguments are well-formed, the
  machine is simply in the wrong state. Distinct from [`Error::ModelMismatch`](error/index.md#error), which is a
  permanent capability gap rather than a transient one — retrying after the printer reaches
  the right state is the correct response to this error, and is not for `ModelMismatch`.
  
  These gates read `PrinterClient`'s *cached* telemetry, so they are only as fresh as
  the last `poll_telemetry()`. A caller that has not polled recently can be refused on a
  stale reading; poll and retry rather than treating it as final.

- **`DryingBlocked`**

  A drying start was refused because the AMS unit reports a reason it won't dry.
  
  Returned by `DryingCycle::send`; nothing was published.
  Holds the reason most worth showing;
  [`AmsUnit::dry_block_reasons`](types/telemetry/index.md) has them
  all. [`needs_user_action`](types/telemetry/index.md) tells
  one that clears on its own from one that needs the user. Like [`Error::InvalidState`](error/index.md#error), it
  rests on cached telemetry, so poll before retrying.

- **`Cancelled`**

  The caller stopped the call through the progress callback it passed.
  
  Returned by [`read_project_with_progress`](client/index.md#printerclient)
  when its `progress` returns [`ControlFlow::Break`](core::ops::ControlFlow::Break). The
  client stays usable; that method's docs say what the stop left behind.
  
  A sink or [`UploadSource`](upload/index.md#uploadsource) of the caller's may return it
  too, to stop a download or upload of its own: over the file tunnel it then keeps the
  session, which the cancel left working, where another error closes it.

- **`UploadIncomplete`**

  An upload failed after the printer accepted it, so a file may remain under `path`.
  
  Over FTPS the printer accepted it by answering `STOR` with `150`; over the file tunnel, by
  answering the init with `CONTINUE` or `FILE_EXIST`. What the printer holds under `path`
  afterwards is unknown: nothing, part of the file, or all of it (a final reply that never
  came may hide a complete write). bambino never deletes it, as no upstream client does
  outside its own cancel (`reference/02_ftps.md` [REF-FTPS-PARTIAL-UPLOAD]); remove it with
  [`PrinterClient::delete_file`](client/index.md#printerclient) if wanted. A
  failure before the printer accepted the upload is returned unwrapped, and the printer's
  storage is unchanged.
  
  [`upload_cause`](error/index.md#error) returns `cause` for matching on what went wrong.

#### Implementations

- <span id="error-upload-cause"></span>`fn upload_cause(&self) -> &Error` — [`Error`](error/index.md#error)

  Returns the error that ended an upload: `cause` for an [`Error::UploadIncomplete`](error/index.md#error), else `self`.

#### Trait Implementations

##### `impl Clone for Error`

- <span id="error-clone"></span>`fn clone(&self) -> Error` — [`Error`](error/index.md#error)

##### `impl Debug for Error`

- <span id="error-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for Error`

- <span id="error-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Error for Error`

- <span id="error-error-source"></span>`fn source(&self) -> Option<&dyn core::error::Error>`

##### `impl ToString for Error`

- <span id="error-tostring-to-string"></span>`fn to_string(&self) -> String`

### `PrinterModel`

```rust
enum PrinterModel {
    X1C,
    X1,
    X1E,
    X2D,
    A1Mini,
    A1,
    A2L,
    P1P,
    P1S,
    P2S,
    H2D,
    H2DPro,
    H2C,
    H3C,
    P3C,
    H2S,
    Unknown,
}
```

Enumeration of physical Bambu Lab printer models supported on the local interface.

#### Variants

- **`X1C`**

  X1 Carbon (CoreXY architecture, RTSP-capable)

- **`X1`**

  X1, the original non-Carbon X1 (CoreXY architecture, RTSP-capable)

- **`X1E`**

  X1E (Enterprise CoreXY architecture, wired Ethernet)

- **`X2D`**

  X2D Series (CoreXY architecture, dual auxiliary cooling)

- **`A1Mini`**

  A1 Mini (Constrained bed-slinger, binary camera stream)

- **`A1`**

  A1 (Standard bed-slinger, binary camera stream)

- **`A2L`**

  A2L Series

- **`P1P`**

  P1P (Early CoreXY architecture, binary camera stream)

- **`P1S`**

  P1S (Enclosed CoreXY architecture, binary camera stream)

- **`P2S`**

  P2S Series (RTSP-capable)

- **`H2D`**

  H2D (Dual-nozzle IDEX platform)

- **`H2DPro`**

  H2D Pro (Premium IDEX platform)

- **`H2C`**

  H2C (Vortek tool-changer + fixed hotend, 7 nozzles total)

- **`H3C`**

  H3C (Tool-changer with a nine-dock hotend rack and no fixed hotend)

- **`P3C`**

  P3C (Tool-changer with a seven-dock hotend rack and no fixed hotend)

- **`H2S`**

  H2S (Single-nozzle platform sharing H2 mechanics)

- **`Unknown`**

  Fallback variant for newly released or unrecognized printer targets

#### Implementations

- <span id="printermodel-display-name"></span>`fn display_name(self) -> &'static str`

  Returns the human-readable model name, e.g. `"H2D Pro"` or `"A1 mini"`.

  Follows Bambu's own naming, so it is safe to show to a user directly.
  [`PrinterModel::Unknown`](models/index.md#printermodel) renders as `"Unknown"`.

- <span id="printermodel-serial-prefix"></span>`fn serial_prefix(self) -> Option<&'static str>`

  Returns the 3-character serial number prefix identifying this model.

  `None` for [`PrinterModel::Unknown`](models/index.md#printermodel). Useful for validating a serial before
  attempting a connection.

- <span id="printermodel-from-serial"></span>`fn from_serial(serial: &str) -> Option<Self>`

  Returns the model whose serial prefix `serial` starts with, case-insensitively.

  `None` when no row matches, so a caller can validate a serial without comparing
  against [`PrinterModel::Unknown`](models/index.md#printermodel). [`resolve_model`](models/index.md#resolve-model) is the lenient form that also
  consults an SSDP `DevModel` token and falls back to `Unknown`.

- <span id="cratemodelsprintermodel-quirks"></span>`fn quirks(&self) -> &'static ModelQuirks` — [`ModelQuirks`](quirks/index.md#modelquirks)

  Returns the [`ModelQuirks`](quirks/index.md#modelquirks) for this model variant.

  This is the single dispatch point — all model-specific behavior goes through the row
  returned here, rather than match-blocks scattered across the crate.

#### Trait Implementations

##### `impl Clone for PrinterModel`

- <span id="printermodel-clone"></span>`fn clone(&self) -> PrinterModel` — [`PrinterModel`](models/index.md#printermodel)

##### `impl Copy for PrinterModel`

##### `impl Debug for PrinterModel`

- <span id="printermodel-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for PrinterModel`

- <span id="printermodel-display-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PrinterModel`

##### `impl Hash for PrinterModel`

- <span id="printermodel-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for PrinterModel`

- <span id="printermodel-partialeq-eq"></span>`fn eq(&self, other: &PrinterModel) -> bool` — [`PrinterModel`](models/index.md#printermodel)

##### `impl ToString for PrinterModel`

- <span id="printermodel-tostring-to-string"></span>`fn to_string(&self) -> String`


---

## Functions

### `resolve_model`

```rust
fn resolve_model(serial: &str, dev_model: Option<&str>) -> PrinterModel
```

**Types:** [`PrinterModel`](models/index.md#printermodel)

Resolves the specific printer model using physical serial number prefixes combined with target SSDP model advertisements as a secondary signal.

Each H2-series model has a distinct serial prefix confirmed by the Bambu Lab wiki:
`094` = H2D, `093` = H2S, `239` = H2D Pro, `31B` = H2C. When the prefix is
unrecognized, the optional `DevModel` SSDP header provides a fallback path.

The two lookups are **separate full passes over the table**, and must stay that way:
a serial prefix on any row outranks a `dev_model` token on every row. Folding them
into a single pass would let an earlier row's token beat a later row's prefix,
silently changing which signal wins when the two disagree.

Both `serial` and `dev_model` are matched case-insensitively: SSDP USN serial casing
varies by firmware compile target (reference/01_network_discovery.md §1.6), and a
caller can also pass either value straight into [`PrinterIdentity::new`](identity/index.md#printeridentity) with no
discovery-layer normalization.

### `supported_models`

```rust
fn supported_models() -> impl Iterator<Item = PrinterModel>
```

**Types:** [`PrinterModel`](models/index.md#printermodel)

Returns every printer model this crate supports, in table order.

[`PrinterModel::Unknown`](models/index.md#printermodel) is excluded: it is the fallback for targets this crate does
not recognize, not a supported model. Pair each item with [`quirks`](quirks/index.md) to
build a capability matrix without matching on variants.

