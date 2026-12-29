*[bambino](../index.md) / [discovery](index.md)*

---

# Module `discovery`

# Printer Discovery (SSDP)

Find Bambu Lab printers on the local network using SSDP (Simple Service Discovery Protocol).

[`DiscoveryEngine`](#discoveryengine) sends M-SEARCH queries on UDP port 2021 (and the alternate port 1990)
and parses incoming NOTIFY/response packets into [`SsdpDevice`](parser/index.md#ssdpdevice) records.
[`DiscoveryEngine`](#discoveryengine) itself works across std, ESP-IDF, and Embassy via the
[`AsyncUdpSocket`](../io/index.md#asyncudpsocket) trait. The
[`discover_devices()`](#discover-devices)
convenience function runs a timed broadcast-and-listen sweep and returns all unique
printers found, but is std-only (`BindableUdpSocket` isn't implemented on Embassy — see
`.claude/rules/udp-socket-binding.md`); Embassy callers must drive `DiscoveryEngine`
directly instead.

## Contents

- [Modules](#modules)
  - [`parser`](parser/index.md)
- [Types](#types)
  - [`DiscoveryEngine`](#discoveryengine)
- [Functions](#functions)
  - [`discover`](#discover)
  - [`discover_devices`](#discover-devices)
  - [`discover_devices_with`](#discover-devices-with)
  - [`discover_with`](#discover-with)
- [Constants](#constants)
  - [`MULTICAST_ADDR`](#multicast-addr)
  - [`SSDP_PORT`](#ssdp-port)
  - [`SSDP_PORT_ALT`](#ssdp-port-alt)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`parser`](parser/index.md) | mod | # HTTP-style SSDP Parsing |
| [`DiscoveryEngine`](#discoveryengine) | struct | Asynchronous Discovery Engine providing search orchestration and passive monitoring. |
| [`discover`](#discover) | fn | Runs [`discover_devices()`](#discover-devices) on the tokio backend. |
| [`discover_devices`](#discover-devices) | fn | Broadcasts SSDP search queries and listens for printer responses for the given duration. |
| [`discover_devices_with`](#discover-devices-with) | fn | Runs the same sweep as [`discover_devices()`](#discover-devices), reporting each printer as it is found. |
| [`discover_with`](#discover-with) | fn | Runs [`discover_devices_with()`](#discover-devices-with) on the tokio backend. |
| [`MULTICAST_ADDR`](#multicast-addr) | const | Standard Bambu Lab multicast group target for SSDP operations. |
| [`SSDP_PORT`](#ssdp-port) | const | Primary UDP port allocated to physical Bambu Lab printer local services [REF-NET-PORTS]. |
| [`SSDP_PORT_ALT`](#ssdp-port-alt) | const | Alternative SSDP port listed in Bambu Lab documentation [REF-NET-PORTS]. |

## Modules

- [`parser`](parser/index.md) — # HTTP-style SSDP Parsing


---

## Types

### `SsdpDevice`

```rust
struct SsdpDevice {
    pub serial: String,
    pub model: crate::models::PrinterModel,
    pub name: String,
    pub ip: core::net::IpAddr,
    pub location_port: u16,
    pub discovery_port: Option<u16>,
    pub version: String,
    pub connect_type: String,
    pub raw_model_str: String,
    pub signal_dbm: Option<i32>,
    pub bind_state: String,
    pub security_link: String,
}
```

Normalized device details extracted directly from SSDP UDP datagram payloads.

#### Fields

- **`serial`**: `String`

  The unique uppercase physical hardware serial number.

- **`model`**: `crate::models::PrinterModel`

  Resolved printer capability profile based on prefixes and headers.

- **`name`**: `String`

  Human-friendly printer name defined by the user.

- **`ip`**: `core::net::IpAddr`

  Printer IP address from the LOCATION header. A packet whose LOCATION host isn't an IP
  literal is rejected, so this is always safe to dial or interpolate into a URL.

- **`location_port`**: `u16`

  Port of the LOCATION URI (80 when absent). This is an inert HTTP endpoint, **not** the
  MQTT, FTPS or camera port — see [REF-NET-DISC] Protocol Violation #2.

- **`discovery_port`**: `Option<u16>`

  SSDP port the device was first heard on (2021 or 1990), or `None` if unknown.
  
  Not a property of the printer: one that advertises on both ports (the P1S does) reports
  whichever packet arrived first, so the value can differ between sweeps. The discovery
  debug log records the port and message type of every packet.
  
  The port is not carried in the payload, so [`parse_ssdp_payload`](parser/index.md#parse-ssdp-payload) — which sees only the
  datagram bytes — always leaves this `None`. It is filled in by
  [`DiscoveryEngine::poll_next_device`](#discoveryengine),
  which knows which socket the datagram arrived on.

- **`version`**: `String`

  Device firmware target version.

- **`connect_type`**: `String`

  Connection mode set on the printer: `"lan"` in LAN-only mode, `"cloud"` otherwise, empty if not reported.
  
  Doesn't say whether Developer Mode is on, and `"cloud"` doesn't mean the printer is
  unreachable over the LAN.

- **`raw_model_str`**: `String`

  Hardware identifier from the `DevModel.bambu.com` header, or the NT/ST URN-derived fallback string when that header is absent/empty (see `effective_dev_model`).

- **`signal_dbm`**: `Option<i32>`

  WiFi signal strength in dBm (e.g. -43), if reported by the device.

- **`bind_state`**: `String`

  Cloud binding state (e.g. "bound", "free").

- **`security_link`**: `String`

  Security link state (e.g. "secure").

#### Implementations

- <span id="ssdpdevice-into-identity"></span>`fn into_identity(self, access_code: impl Into<String>) -> crate::identity::PrinterIdentity` — [`PrinterIdentity`](../identity/index.md#printeridentity)

  The identity to connect to this printer with, keeping the model discovery resolved.

  Unlike `PrinterIdentity::new(dev.ip, dev.serial, ..)`, which re-resolves the model from
  the serial alone, this keeps [`model`](parser/index.md#ssdpdevice) — resolved from the serial *and* the
  `DevModel`/NT/ST headers — so a printer with an unrecognized serial prefix doesn't fall
  back to the conservative `Unknown` quirks.

#### Trait Implementations

##### `impl Clone for SsdpDevice`

- <span id="ssdpdevice-clone"></span>`fn clone(&self) -> SsdpDevice` — [`SsdpDevice`](parser/index.md#ssdpdevice)

##### `impl Debug for SsdpDevice`

- <span id="ssdpdevice-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for SsdpDevice`

##### `impl PartialEq for SsdpDevice`

- <span id="ssdpdevice-partialeq-eq"></span>`fn eq(&self, other: &SsdpDevice) -> bool` — [`SsdpDevice`](parser/index.md#ssdpdevice)

### `DiscoveryEngine<U: AsyncUdpSocket>`

```rust
struct DiscoveryEngine<U: AsyncUdpSocket> {
    // [REDACTED: Private Fields]
}
```

Asynchronous Discovery Engine providing search orchestration and passive monitoring.

#### Implementations

- <span id="discoveryengine-new"></span>`fn new(socket: U, port: u16) -> Self`

  Creates a new Discovery Engine bound to a specific SSDP port.

- <span id="discoveryengine-port"></span>`fn port(&self) -> u16`

  The SSDP port this engine sends to and was bound for.

- <span id="discoveryengine-broadcast-search"></span>`async fn broadcast_search(&self) -> Result<(), Error>` — [`Error`](../error/index.md#error)

  Dispatches active search queries to trigger local printer reports.

  **Dual Multicast/Broadcast Fallback:**
  Sends the query to both standard SSDP multicast (`239.255.255.250`) and global subnet
  broadcast (`255.255.255.255`). This ensures that even if local routers filter IGMP multicast,
  or if OS network interface routing routes multicast to inactive adapters, the query is
  successfully broadcast across all active local interfaces.

- <span id="discoveryengine-poll-next-device"></span>`async fn poll_next_device(&self, buf: &mut [u8]) -> Result<Option<SsdpDevice>, Error>` — [`SsdpDevice`](parser/index.md#ssdpdevice), [`Error`](../error/index.md#error)

  Listens on the bound socket interface and processes the next incoming SSDP packet.

  Returns `Ok(Some(SsdpDevice))` if a valid printer signature was parsed,
  `Ok(None)` if a timeout occurred or a non-printer packet was received,
  and `Err(Error)` for terminal network socket faults.

#### Trait Implementations


---

## Functions

### `parse_ssdp_payload`

```rust
fn parse_ssdp_payload(buf: &[u8]) -> Option<SsdpDevice>
```

**Types:** [`SsdpDevice`](parser/index.md#ssdpdevice)

Parse an incoming raw UDP datagram buffer into normalized printer credentials.

Under the SSDP specification, responses map to standard HTTP responses, while
advertisements map to HTTP requests. This parser automatically evaluates the envelope
and routes the payload buffer to the appropriate parsing schema of `httparse`.

### `discover`

```rust
async fn discover(timeout: core::time::Duration) -> Result<Vec<SsdpDevice>, crate::error::Error>
```

**Types:** [`SsdpDevice`](parser/index.md#ssdpdevice), [`Error`](../error/index.md#error)

Runs [`discover_devices()`](#discover-devices) on the tokio backend.

# Example

```rust,ignore
// Allow at least 20s. Models that never answer M-SEARCH (notably the P1S) are found
// only through their NOTIFY advertisements, ~10.1s apart on port 2021, so a shorter
// window intermittently returns nothing at all — see `reference/01_network_discovery.md`.
let printers = bambino::discovery::discover(std::time::Duration::from_secs(20)).await?;

for printer in &printers {
    println!("{} ({:?}) at {}", printer.name, printer.model, printer.ip);
}
```

### `discover_devices`

```rust
async fn discover_devices<U, T>(timeout: core::time::Duration, timer: &T) -> Result<Vec<SsdpDevice>, crate::error::Error>
where
    U: BindableUdpSocket,
    T: TimerProvider
```

**Types:** [`SsdpDevice`](parser/index.md#ssdpdevice), [`Error`](../error/index.md#error)

Broadcasts SSDP search queries and listens for printer responses for the given duration.

Returns a deduplicated list of all printers found. The timer parameter drives sleep
timing, making this work across std and ESP-IDF (not Embassy — this function is
`#[cfg(feature = "std")]` and bounded on `U: BindableUdpSocket`, which
`EmbassyUdpSocket` does not implement; see the module-level doc. Embassy callers
must drive `DiscoveryEngine` directly).

See [`discover_devices_with()`](#discover-devices-with) for a variant that reports each printer to a callback as
it is found, instead of only returning the whole set once the window has elapsed. On the
`tokio` backend, `discover()` fixes the socket and timer types so callers need no turbofish.

# Example

```rust,ignore
use bambino::discovery::discover_devices;
use bambino::io::esp_idf::{EspIdfTimer, EspIdfUdpSocket};

let printers = discover_devices::<EspIdfUdpSocket, _>(
    core::time::Duration::from_secs(20),
    &EspIdfTimer::new()?,
).await?;
```

### `discover_devices_with`

```rust
async fn discover_devices_with<U, T, F>(timeout: core::time::Duration, timer: &T, on_device: F) -> Result<Vec<SsdpDevice>, crate::error::Error>
where
    U: BindableUdpSocket,
    T: TimerProvider,
    F: FnMut(&SsdpDevice)
```

**Types:** [`SsdpDevice`](parser/index.md#ssdpdevice), [`Error`](../error/index.md#error)

Runs the same sweep as [`discover_devices()`](#discover-devices), reporting each printer as it is found.

`on_device` is called once per unique printer, immediately after the serial passes the
dedup check and before the printer is pushed onto the returned `Vec`. The set and the
order are identical to what [`discover_devices()`](#discover-devices) returns — the only difference is that
delivery is incremental instead of deferred to the end of the window. A caller rendering a
picker can therefore show a printer that answered in the first few hundred milliseconds
without shortening the window, which would trade away the models that are only found
through their ~10.1s NOTIFY advertisements.

The callback is synchronous, so it cannot `.await`. Hand the device to a channel (or push
it onto shared state) if delivery needs to do async work.

The sweep holds no state outside this future, so dropping the future cancels it — a caller
that wants to stop early, because someone picked a printer at the three-second mark, just
stops polling. There is no separate cancellation handle to plumb through.

On the `tokio` backend, `discover_with()` is the same call with the socket and timer
types fixed.

### `discover_with`

```rust
async fn discover_with<F: FnMut(&SsdpDevice)>(timeout: core::time::Duration, on_device: F) -> Result<Vec<SsdpDevice>, crate::error::Error>
```

**Types:** [`SsdpDevice`](parser/index.md#ssdpdevice), [`Error`](../error/index.md#error)

Runs [`discover_devices_with()`](#discover-devices-with) on the tokio backend.

# Example

```rust,ignore
let printers = bambino::discovery::discover_with(
    std::time::Duration::from_secs(20),
    |printer| println!("found {} at {}", printer.name, printer.ip),
).await?;
```


---

## Constants

### `MULTICAST_ADDR`
```rust
const MULTICAST_ADDR: core::net::Ipv4Addr;
```

Standard Bambu Lab multicast group target for SSDP operations.

### `SSDP_PORT`
```rust
const SSDP_PORT: u16 = 2_021u16;
```

Primary UDP port allocated to physical Bambu Lab printer local services [REF-NET-PORTS].

### `SSDP_PORT_ALT`
```rust
const SSDP_PORT_ALT: u16 = 1_990u16;
```

Alternative SSDP port listed in Bambu Lab documentation [REF-NET-PORTS].

