*[bambino](../index.md) / [error](index.md)*

---

# Module `error`

# Error Types

[`Error`](#error) is the single error type returned by all fallible operations in the
crate. It covers network failures, TLS handshake issues, protocol violations,
authentication rejections, timeouts, and model capability mismatches.

One `core::fmt::Display` and one `core::error::Error` impl serve every target: `std`,
`alloc`-only and embassy alike.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`Error`](#error) | enum | Unified error type for the `bambino` crate. |

## Types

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
  [`SocketError::CertificateInvalid`](../io/index.md#socketerror), which
  says why; any other handshake failure is the `SocketError` kind that fits it best.

- **`TimerFailure`**

  Encapsulates platform timer/sleep scheduling failures (e.g. ESP-IDF FreeRTOS timer resource exhaustion).

- **`ProtocolViolation`**

  Emitted when a printer violates expected protocol states or emits illegal data lines.
  
  The printer's fault, not the caller's: a misconfigured client is [`Error::NotConfigured`](#error),
  a bad argument [`Error::InvalidArgument`](#error), a missing capability [`Error::ModelMismatch`](#error).

- **`Serialization`**

  A payload failed to serialize (outbound) or deserialize (inbound), with serde's message.

- **`NotConfigured`**

  The client was not configured for the channel a call needs (no `.with_ftps()`, no camera,
  no address on a `from_mqtt()` client).
  
  A code change fixes this, not a retry or a reconnect.

- **`Liveness`**

  The MQTT connection failed a liveness check — see [`Liveness`](../mqtt/index.md).
  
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
  
  Carries the printer's code; [`file_tunnel::result_name`](../file_tunnel/index.md#result-name)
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
  file"). Distinct from [`Error::InvalidArgument`](#error) (a bad name or buffer) and from
  [`Error::InvalidProjectFile`](#error) (a `slice_info.config` that can't be read).

- **`InvalidProjectFile`**

  The `.3mf`'s own bytes are faulty or unsupported, whichever route read them.
  
  Not a ZIP archive this crate follows (Zip64, multi-disk, an encrypted member, a method
  other than stored or deflate), a member that fails to inflate or fails its size or CRC-32,
  a file that ends inside its structure, a member over its own read cap (bambino's memory
  bound, not a format limit), or markup or JSON the parsers can't read. Retrying the same
  file, or giving it a larger buffer, gives the same error. Distinct from
  [`Error::InvalidArgument`](#error) (a buffer too small for what was asked: retry with more room),
  [`Error::NotSliced`](#error) (a readable project with nothing sliced) and
  [`Error::ProtocolViolation`](#error) (the printer misbehaved).

- **`MappingMismatch`**

  A job's AMS mapping feeds a filament from a tray that can't print it, and the job asked for the check.
  
  Returned by [`start_print`](../client/index.md#printerclient) for a config that
  called [`require_matching_materials`](../mqtt/index.md).
  Holds only the blocking findings: an unmapped filament, an unreported or empty tray, or a
  tray of another material. Nothing was published.

- **`InvalidState`**

  Emitted when a command is refused because the printer's observed state cannot act on it.
  
  For example, skipping objects with no job loaded, or extruding while the printer switches
  extruders.
  
  Distinct from [`Error::InvalidArgument`]: the caller's arguments are well-formed, the
  machine is simply in the wrong state. Distinct from [`Error::ModelMismatch`](#error), which is a
  permanent capability gap rather than a transient one — retrying after the printer reaches
  the right state is the correct response to this error, and is not for `ModelMismatch`.
  
  These gates read `PrinterClient`'s *cached* telemetry, so they are only as fresh as
  the last `poll_telemetry()`. A caller that has not polled recently can be refused on a
  stale reading; poll and retry rather than treating it as final.

- **`DryingBlocked`**

  A drying start was refused because the AMS unit reports a reason it won't dry.
  
  Returned by `DryingCycle::send`; nothing was published.
  Holds the reason most worth showing;
  [`AmsUnit::dry_block_reasons`](../types/telemetry/index.md) has them
  all. [`needs_user_action`](../types/telemetry/index.md) tells
  one that clears on its own from one that needs the user. Like [`Error::InvalidState`](#error), it
  rests on cached telemetry, so poll before retrying.

- **`Cancelled`**

  The caller stopped the call through the progress callback it passed.
  
  Returned by [`read_project_with_progress`](../client/index.md#printerclient)
  when its `progress` returns [`ControlFlow::Break`](core::ops::ControlFlow::Break). The
  client stays usable; that method's docs say what the stop left behind.
  
  A sink or [`UploadSource`](../upload/index.md#uploadsource) of the caller's may return it
  too, to stop a download or upload of its own: over the file tunnel it then keeps the
  session, which the cancel left working, where another error closes it.

- **`UploadIncomplete`**

  An upload failed after the printer accepted it, so a file may remain under `path`.
  
  Over FTPS the printer accepted it by answering `STOR` with `150`; over the file tunnel, by
  answering the init with `CONTINUE` or `FILE_EXIST`. What the printer holds under `path`
  afterwards is unknown: nothing, part of the file, or all of it (a final reply that never
  came may hide a complete write). bambino never deletes it, as no upstream client does
  outside its own cancel (`reference/02_ftps.md` [REF-FTPS-PARTIAL-UPLOAD]); remove it with
  [`PrinterClient::delete_file`](../client/index.md#printerclient) if wanted. A
  failure before the printer accepted the upload is returned unwrapped, and the printer's
  storage is unchanged.
  
  [`upload_cause`](#error) returns `cause` for matching on what went wrong.

#### Implementations

- <span id="error-upload-cause"></span>`fn upload_cause(&self) -> &Error` — [`Error`](#error)

  Returns the error that ended an upload: `cause` for an [`Error::UploadIncomplete`](#error), else `self`.

#### Trait Implementations

##### `impl Clone for Error`

- <span id="error-clone"></span>`fn clone(&self) -> Error` — [`Error`](#error)

##### `impl Debug for Error`

- <span id="error-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for Error`

- <span id="error-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Error for Error`

- <span id="error-error-source"></span>`fn source(&self) -> Option<&dyn core::error::Error>`

##### `impl ToString for Error`

- <span id="error-tostring-to-string"></span>`fn to_string(&self) -> String`

