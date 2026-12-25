*[bambino](../index.md) / [io](index.md)*

---

# Module `io`

# Transport Abstraction Layer

Defines the async I/O traits that let the rest of the crate work without knowing
which runtime it's running on. The key traits:

- [`AsyncIo`](#asyncio) — Read + Write (blanket-implemented for anything satisfying `embedded-io-async`).
- [`TlsConnector`](#tlsconnector) — Wraps a raw stream in TLS (used by tokio/rustls and embassy/mbedtls-rs).
- [`RawStreamFactory`](#rawstreamfactory) — Dials a fresh raw (pre-TLS) stream to a host:port. Used for MQTT's
  lazy connect and FTPS's per-transfer data channel.
- [`AsyncUdpSocket`](#asyncudpsocket) — UDP send/recv for SSDP discovery.
- [`BindableUdpSocket`](#bindableudpsocket) — construct-and-bind a new UDP socket by address (std/tokio, ESP-IDF only).
- [`TimerProvider`](#timerprovider) — Async sleep and monotonic clock for platform-agnostic timeouts.

Platform implementations live in the `tokio`, `esp_idf`, and `embassy` submodules
(each gated behind its respective feature flag):

| Trait | `tokio` | `esp-idf` | `embassy` |
|---|---|---|---|
| [`AsyncIo`](#asyncio) (raw stream) | `TokioIo<TcpStream>` | `EspIdfTcpStream` | `EmbassyTcpStream` |
| [`AsyncIo`](#asyncio) (TLS stream) | `TokioIo<TlsStream<TcpStream>>` | `EspIdfTlsStream` | `EmbassyTlsStream` |
| [`TlsConnector`](#tlsconnector) | `TokioTlsConnector` | `EspIdfTlsConnector` | `EmbassyTlsConnector` |
| [`RawStreamFactory`](#rawstreamfactory) | `TokioRawStreamFactory` | `EspIdfRawStreamFactory` | `EmbassyRawStreamFactory` (over an `EmbassySocketPool`) |
| [`AsyncUdpSocket`](#asyncudpsocket) | `TokioUdpSocket` | `EspIdfUdpSocket` | `EmbassyUdpSocket` |
| [`BindableUdpSocket`](#bindableudpsocket) | `TokioUdpSocket` | `EspIdfUdpSocket` | n/a (see [`BindableUdpSocket`](#bindableudpsocket)) |
| [`TimerProvider`](#timerprovider) | `TokioTimer` | `EspIdfTimer` | `EmbassyTimer` |

`TokioIo` bridges Tokio's `AsyncRead`/`AsyncWrite` to `embedded-io-async`.

## Contents

- [Modules](#modules)
  - [`embassy`](embassy/index.md)
  - [`tokio`](tokio/index.md)
- [Types](#types)
  - [`StdIoError`](#stdioerror)
  - [`CertificateFailure`](#certificatefailure)
  - [`SocketError`](#socketerror)
  - [`TimerError`](#timererror)
  - [`TlsVersion`](#tlsversion)
  - [`TlsVersions`](#tlsversions)
- [Traits](#traits)
  - [`AsyncIo`](#asyncio)
  - [`AsyncUdpSocket`](#asyncudpsocket)
  - [`BindableUdpSocket`](#bindableudpsocket)
  - [`RawStreamFactory`](#rawstreamfactory)
  - [`TimerProvider`](#timerprovider)
  - [`TlsConnector`](#tlsconnector)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`embassy`](embassy/index.md) | mod | # Bare-Metal Embassy Runtime Integration |
| [`tokio`](tokio/index.md) | mod | # Tokio Host Runtime Implementation |
| [`StdIoError`](#stdioerror) | struct | A `std::io::Error` as an `embedded_io_async::Error`, for the std backends' streams (`TokioIo`, `EspIdfTcpStream`). |
| [`CertificateFailure`](#certificatefailure) | enum | Why a peer's certificate was rejected, in terms every backend can express. |
| [`SocketError`](#socketerror) | enum | Unified transport-level Socket Errors, agnostic of runtime implementations. |
| [`TimerError`](#timererror) | enum | Unified timer/sleep errors, agnostic of runtime implementations. |
| [`TlsVersion`](#tlsversion) | enum | TLS protocol version negotiated during a handshake. |
| [`TlsVersions`](#tlsversions) | enum | Which TLS versions a connector may offer the printer. |
| [`AsyncIo`](#asyncio) | trait | Consolidated Async Read + Write trait boundary. |
| [`AsyncUdpSocket`](#asyncudpsocket) | trait | Asynchronous UDP Socket trait for unicast and multicast printer discovery. |
| [`BindableUdpSocket`](#bindableudpsocket) | trait | Dynamically constructs a new UDP socket bound to a local address. |
| [`RawStreamFactory`](#rawstreamfactory) | trait | Dials a fresh, un-encrypted (pre-TLS) raw stream to a host:port. |
| [`TimerProvider`](#timerprovider) | trait | Platform-neutral asynchronous sleep controller. |
| [`TlsConnector`](#tlsconnector) | trait | Abstract TLS secure stream connector trait. |

## Modules

- [`embassy`](embassy/index.md) — # Bare-Metal Embassy Runtime Integration
- [`tokio`](tokio/index.md) — # Tokio Host Runtime Implementation


---

## Types

### `TokioIo<T>`

```rust
struct TokioIo<T>();
```

Adapter wrapping any Tokio `AsyncRead` and `AsyncWrite` implementation to satisfy `embedded-io-async` bounds.

#### Implementations

- <span id="tokioio-new"></span>`fn new(inner: T) -> Self`

  Wraps a Tokio stream.

- <span id="tokioio-into-inner"></span>`fn into_inner(self) -> T`

  Returns the wrapped stream.

- <span id="tokioio-get-ref"></span>`fn get_ref(&self) -> &T`

  Borrows the wrapped stream.

- <span id="tokioio-get-mut"></span>`fn get_mut(&mut self) -> &mut T`

  Mutably borrows the wrapped stream.

#### Trait Implementations

##### `impl<T> AsyncIo for TokioIo<T>`

##### `impl<T> ErrorType for TokioIo<T>`

- <span id="tokioio-errortype-type-error"></span>`type Error = StdIoError`

##### `impl RawStreamFactory<TokioIo<TcpStream>> for TokioRawStreamFactory`

- <span id="tokiorawstreamfactory-rawstreamfactory-dial"></span>`async fn dial(&self, host: &str, port: u16) -> Result<TokioIo<::tokio::net::TcpStream>, SocketError>` — [`TokioIo`](tokio/index.md#tokioio), [`SocketError`](#socketerror)

- <span id="tokiorawstreamfactory-rawstreamfactory-abort-on-drop"></span>`fn abort_on_drop(&self, stream: &mut TokioIo<::tokio::net::TcpStream>)` — [`TokioIo`](tokio/index.md#tokioio)

  Sets a zero linger, so dropping the stream sends an RST whatever is left unread.

  Reaches only a stream this factory hands out directly (the plaintext data channel):
  `TokioTlsConnector` keeps the default `raw_stream_mut`, so under TLS the OS's own RST on a
  close with unread data does the job (see `RawStreamFactory::abort_on_drop`).

##### `impl<T: ::tokio::io::AsyncRead + Unpin> Read for TokioIo<T>`

- <span id="tokioio-read"></span>`async fn read(&mut self, buf: &mut [u8]) -> Result<usize, <Self as >::Error>`

##### `impl TlsConnector<TokioIo<TcpStream>> for TokioTlsConnector`

- <span id="tokiotlsconnector-tlsconnector-type-stream"></span>`type Stream = TokioIo<TlsStream<TcpStream>>`

- <span id="tokiotlsconnector-tlsconnector-connect"></span>`async fn connect(&self, host: &str, raw_stream: TokioIo<::tokio::net::TcpStream>) -> Result<<Self as >::Stream, SocketError>` — [`TokioIo`](tokio/index.md#tokioio), [`TlsConnector`](#tlsconnector), [`SocketError`](#socketerror)

- <span id="tokiotlsconnector-tlsconnector-close"></span>`async fn close(&self, stream: &mut <Self as >::Stream) -> Result<(), SocketError>` — [`TlsConnector`](#tlsconnector), [`SocketError`](#socketerror)

  Sends `close_notify` via `AsyncWriteExt::shutdown`, which `tokio-rustls` implements as a
  TLS-level shutdown (queue the alert, flush it) rather than a bare socket close.

  Idempotent: rustls only queues the alert once, so a second call just re-flushes an empty
  buffer.

- <span id="tokiotlsconnector-tlsconnector-negotiated-version"></span>`fn negotiated_version(&self, stream: &<Self as >::Stream) -> Option<TlsVersion>` — [`TlsConnector`](#tlsconnector), [`TlsVersion`](#tlsversion)

- <span id="tokiotlsconnector-tlsconnector-peer-chain-der"></span>`fn peer_chain_der(&self, stream: &<Self as >::Stream) -> Option<Vec<Vec<u8>>>` — [`TlsConnector`](#tlsconnector)

  rustls retains the peer chain on the connection after the handshake, so this is a
  straight copy of what the server sent, in wire order (leaf first).

##### `impl<T: ::tokio::io::AsyncWrite + Unpin> Write for TokioIo<T>`

- <span id="tokioio-write"></span>`async fn write(&mut self, buf: &[u8]) -> Result<usize, <Self as >::Error>`

- <span id="tokioio-write-flush"></span>`async fn flush(&mut self) -> Result<(), <Self as >::Error>`

### `StdIoError`

```rust
struct StdIoError();
```

A `std::io::Error` as an `embedded_io_async::Error`, for the std backends' streams (`TokioIo`, `EspIdfTcpStream`).

`embedded-io-async` has no impl for `std::io::Error` itself, only for types that opt in.

#### Implementations

- <span id="stdioerror-into-inner"></span>`fn into_inner(self) -> std::io::Error`

  Returns the wrapped error.

- <span id="stdioerror-get-ref"></span>`fn get_ref(&self) -> &std::io::Error`

  Borrows the wrapped error.

#### Trait Implementations

##### `impl Debug for StdIoError`

- <span id="stdioerror-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for StdIoError`

- <span id="stdioerror-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Error for StdIoError`

- <span id="stdioerror-error-source"></span>`fn source(&self) -> Option<&dyn core::error::Error>`

##### `impl ToString for StdIoError`

- <span id="stdioerror-tostring-to-string"></span>`fn to_string(&self) -> String`

### `CertificateFailure`

```rust
enum CertificateFailure {
    UntrustedAnchor,
    NameMismatch,
    Expired,
    NotYetValid,
    Revoked,
    UnsupportedAlgorithm,
    InvalidPurpose,
    Missing,
    Malformed,
    IncompleteTrustStore,
    PinMismatch,
    Unspecified,
}
```

Why a peer's certificate was rejected, in terms every backend can express.

Deliberately coarser than any one backend's native error type: rustls names ~20 distinct
certificate errors and mbedTLS reports a bitmask of ~14 flags, but a caller acts on far
fewer distinctions than that. What matters is that "the chain reached no trusted anchor"
and "the chain verified and the name did not match" never collapse into each other — they
are different problems with different remedies.

`Unspecified` means the backend rejected the certificate for a reason with no portable
counterpart here (rustls's `UnhandledCriticalExtension`, mbedTLS's `BADCERT_OTHER`, …). It
is a *lack of detail*, never "probably fine" — the handshake failed either way.

Revocation *status* has no variant: [`Revoked`](#certificatefailure) means a certificate was
positively revoked, and nothing here reports "revocation could not be checked". That is
deliberate — this crate performs no CRL or OCSP lookup and Bambu certificates carry no CRL
distribution points, so a variant for it could never be produced. Add one only alongside a
backend that can actually reach that state.

#### Variants

- **`UntrustedAnchor`**

  Chain terminated at no anchor the caller supplied. The one cause for which offering
  to capture and pin the presented certificate is a sensible remedy.
  
  Broader than "the peer is self-signed": the tokio backend's `CnFallbackServerVerifier`
  also reports a chain hop rejected for a *non-CA-capable* intermediate this way (see
  `check_ca_capable` in `io/tokio/cert_verify.rs`, which chooses `UnknownIssuer`
  deliberately). Trust-on-first-use is unauthenticated at first contact by construction,
  so this doesn't weaken it — but don't read this variant as "a benign self-signed
  printer certificate".

- **`NameMismatch`**

  Chain verified, but no name in the certificate matched the host that was dialed.

- **`Expired`**

  A certificate in the chain is past its `notAfter`.

- **`NotYetValid`**

  A certificate in the chain is before its `notBefore` — on an embedded target this is
  far more often an unset system clock than a genuinely premature certificate.

- **`Revoked`**

  A certificate in the chain was revoked by its issuer.

- **`UnsupportedAlgorithm`**

  The chain uses a signature algorithm, key type, or key size the backend refuses.

- **`InvalidPurpose`**

  Chain and name are fine, but a certificate is not authorized for this use — key usage,
  extended key usage, or Netscape cert type forbids TLS server authentication.
  
  Explicitly *not* a trust-on-first-use candidate, unlike
  [`UntrustedAnchor`](#certificatefailure): capturing and pinning the certificate
  changes nothing, because it will be rejected for the same reason on every later
  connection. Usually the wrong certificate installed, or one mis-issued by a proxy.

- **`Missing`**

  Peer presented no certificate at all — there is nothing to evaluate, and nothing a
  caller could capture or pin.

- **`Malformed`**

  A certificate could not be parsed at all.

- **`IncompleteTrustStore`**

  No trusted anchor matched, but the handshake held fewer anchors than the connector was given.
  
  Reported *instead of* [`UntrustedAnchor`](#certificatefailure), because the anchor that
  went missing may be the one this chain needed: the certificate may be one the caller
  already trusts. So, unlike `UntrustedAnchor`, this is **not** a trust-on-first-use
  candidate. Two causes: memory ran short while the handshake parsed its trust store
  (mbedTLS skips an anchor whose PEM decode cannot allocate and carries on), or an anchor
  never parses at all, which is also logged at error level when the connector is built.
  Retrying may help with the first; the second needs the anchor fixed.
  
  Only the ESP-IDF backend can see how many anchors a handshake actually held, so only it
  produces this (GitHub issue #384).

- **`PinMismatch`**

  A pinned connector's peer presented a leaf certificate that differs from the pinned one.
  
  Produced only by the pinned connectors (`TokioTlsConnector::pinned`,
  `EspIdfTlsConnector::pinned`), which trust exactly one certificate by byte comparison
  and check no chain, name or dates (GitHub issue #642). **Not** a trust-on-first-use
  candidate, unlike [`UntrustedAnchor`](#certificatefailure): the caller already holds a
  pin for this printer, so a different certificate means the printer's identity changed (a
  replaced certificate, a different device at that address, or an interception). Whether to
  re-pin is the caller's decision, and it should not look like first contact.

- **`Unspecified`**

  Rejected for a reason with no portable counterpart above.

#### Trait Implementations

##### `impl Clone for CertificateFailure`

- <span id="certificatefailure-clone"></span>`fn clone(&self) -> CertificateFailure` — [`CertificateFailure`](#certificatefailure)

##### `impl Copy for CertificateFailure`

##### `impl Debug for CertificateFailure`

- <span id="certificatefailure-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for CertificateFailure`

- <span id="certificatefailure-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for CertificateFailure`

##### `impl Error for CertificateFailure`

##### `impl PartialEq for CertificateFailure`

- <span id="certificatefailure-partialeq-eq"></span>`fn eq(&self, other: &CertificateFailure) -> bool` — [`CertificateFailure`](#certificatefailure)

##### `impl ToString for CertificateFailure`

- <span id="certificatefailure-tostring-to-string"></span>`fn to_string(&self) -> String`

### `SocketError`

```rust
enum SocketError {
    ConnectionRefused,
    ConnectionAborted,
    ConnectionReset,
    NotConnected,
    TimedOut,
    AddressInUse,
    AddressNotAvailable,
    InvalidInput,
    CertificateInvalid(CertificateFailure),
    ResourceExhausted,
    Other(std::borrow::Cow<'static, str>),
}
```

Unified transport-level Socket Errors, agnostic of runtime implementations.

`Other` carries `Cow<'static, str>` (not `Copy`, hence the enum overall isn't either)
rather than a fixed `&'static str` so platform backends can attach dynamic content —
e.g. ESP-IDF's error mapping (`src/io/esp_idf.rs::map_esp_tls_connect_error`) formats
the actual numeric `EspError` code into the message instead of a fixed compile-time
string. Mirrors `Error::ProtocolViolation`'s existing use of the same type for the
same reason (dynamic message content in a `no_std`+`alloc`-compatible way).

#### Variants

- **`ConnectionRefused`**

  Remote socket explicitly refused connection.

- **`ConnectionAborted`**

  Connection was terminated by the local or remote software stack.

- **`ConnectionReset`**

  Connection was abruptly terminated by the remote host.

- **`NotConnected`**

  Socket is in an un-established state.

- **`TimedOut`**

  Handshake, read, or write boundaries timed out.

- **`AddressInUse`**

  Local port or address is already bound by another process.

- **`AddressNotAvailable`**

  Bound interface address is no longer valid or accessible.

- **`InvalidInput`**

  Supplied connection or routing parameters are malformed.

- **`CertificateInvalid`**

  Peer's certificate was rejected during the TLS handshake, with the reason it failed.
  
  Separate from `Other` so a consumer can *act* on the distinction — offering
  trust-on-first-use certificate capture is only correct for
  [`CertificateFailure::UntrustedAnchor`](#certificatefailure), and prompting on any other cause would be a
  security-relevant misfire, not just poor UX. Every backend that can name the cause
  populates this; a backend that only knows "the handshake failed" still returns the
  error it always did rather than guessing a cause (GitHub issue #157).

- **`ResourceExhausted`**

  The device ran out of memory, or of a fixed local resource, before the operation could finish.
  
  A local condition that says nothing about the peer, which may not have been reached: an
  ESP-IDF handshake that cannot allocate its trust store fails before sending anything over
  TLS. Retrying once memory has been freed may succeed; retrying before that fails the same
  way, since each TLS session needs tens of KB. Separate from `Other` so a caller can make
  that retry decision without parsing a message.
  
  Produced from an OS `ENOMEM` (`std::io::ErrorKind::OutOfMemory`) on every std platform,
  from an mbedTLS `*_ALLOC_FAILED` code on ESP-IDF and Embassy, and from `ESP_ERR_NO_MEM` on
  ESP-IDF, including a timer that `EspIdfTimer::sleep` has to allocate mid-operation
  ([`TimerError::ResourceExhausted`](#timererror), GitHub issue #390). Not every out-of-memory failure
  arrives here: a failed Rust heap allocation aborts rather than returning, `ENOBUFS` and
  file-descriptor exhaustion are deliberately left as `Other`, and ESP-IDF's hardware-AES
  path reports its allocation failure as mbedTLS's generic error, which also stays `Other`
  (GitHub issue #385).
  
  Also produced on Embassy when a dial finds every socket of its `EmbassySocketPool` held by
  a live stream. That too is local, says nothing about the printer, and clears once a stream
  is dropped.

- **`Other`**

  Catch-all variant for atypical OS-specific networking errors.

#### Trait Implementations

##### `impl Clone for SocketError`

- <span id="socketerror-clone"></span>`fn clone(&self) -> SocketError` — [`SocketError`](#socketerror)

##### `impl Debug for SocketError`

- <span id="socketerror-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for SocketError`

- <span id="socketerror-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for SocketError`

##### `impl Error for SocketError`

- <span id="socketerror-error-source"></span>`fn source(&self) -> Option<&dyn core::error::Error>`

##### `impl PartialEq for SocketError`

- <span id="socketerror-partialeq-eq"></span>`fn eq(&self, other: &SocketError) -> bool` — [`SocketError`](#socketerror)

##### `impl ToString for SocketError`

- <span id="socketerror-tostring-to-string"></span>`fn to_string(&self) -> String`

### `TimerError`

```rust
enum TimerError {
    ResourceExhausted,
    Other(std::borrow::Cow<'static, str>),
}
```

Unified timer/sleep errors, agnostic of runtime implementations.

Mirrors the subset of [`SocketError`](#socketerror) a timer can fail with. Tokio and Embassy sleeps are
infallible, so only ESP-IDF's `EspAsyncTimer` (which can fail on FreeRTOS timer/task
resource exhaustion) ever constructs this.

#### Variants

- **`ResourceExhausted`**

  The device ran out of memory allocating the timer.
  
  Every consumer reports it as [`SocketError::ResourceExhausted`](#socketerror) (or its `OutOfMemory`
  error-kind form), never as `Other` or `TimedOut` (GitHub issue #390).

- **`Other`**

  Catch-all for platform-specific timer scheduling failures, carrying the platform's error code where it has one.

#### Trait Implementations

##### `impl Clone for TimerError`

- <span id="timererror-clone"></span>`fn clone(&self) -> TimerError` — [`TimerError`](#timererror)

##### `impl Debug for TimerError`

- <span id="timererror-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for TimerError`

- <span id="timererror-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for TimerError`

##### `impl Error for TimerError`

##### `impl PartialEq for TimerError`

- <span id="timererror-partialeq-eq"></span>`fn eq(&self, other: &TimerError) -> bool` — [`TimerError`](#timererror)

##### `impl ToString for TimerError`

- <span id="timererror-tostring-to-string"></span>`fn to_string(&self) -> String`

### `TlsVersion`

```rust
enum TlsVersion {
    Tls12,
    Tls13,
}
```

TLS protocol version negotiated during a handshake.

#### Variants

- **`Tls12`**

  TLS 1.2 negotiated.

- **`Tls13`**

  TLS 1.3 negotiated.

#### Trait Implementations

##### `impl Clone for TlsVersion`

- <span id="tlsversion-clone"></span>`fn clone(&self) -> TlsVersion` — [`TlsVersion`](#tlsversion)

##### `impl Copy for TlsVersion`

##### `impl Debug for TlsVersion`

- <span id="tlsversion-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for TlsVersion`

##### `impl PartialEq for TlsVersion`

- <span id="tlsversion-partialeq-eq"></span>`fn eq(&self, other: &TlsVersion) -> bool` — [`TlsVersion`](#tlsversion)

### `TlsVersions`

```rust
enum TlsVersions {
    Default,
    Tls12Only,
}
```

Which TLS versions a connector may offer the printer.

#### Variants

- **`Default`**

  Every version the backend supports (TLS 1.2 and 1.3).

- **`Tls12Only`**

  TLS 1.2 only — what
  [`ModelQuirks::ftps_tls_versions`](../quirks/index.md#modelquirks) returns
  for P2S and X2D [REF-FTPS-CONN].

#### Trait Implementations

##### `impl Clone for TlsVersions`

- <span id="tlsversions-clone"></span>`fn clone(&self) -> TlsVersions` — [`TlsVersions`](#tlsversions)

##### `impl Copy for TlsVersions`

##### `impl Debug for TlsVersions`

- <span id="tlsversions-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for TlsVersions`

- <span id="tlsversions-default"></span>`fn default() -> TlsVersions` — [`TlsVersions`](#tlsversions)

##### `impl Eq for TlsVersions`

##### `impl PartialEq for TlsVersions`

- <span id="tlsversions-partialeq-eq"></span>`fn eq(&self, other: &TlsVersions) -> bool` — [`TlsVersions`](#tlsversions)


---

## Traits

### `AsyncIo`

```rust
trait AsyncIo: embedded_io_async::Read + embedded_io_async::Write { ... }
```


Consolidated Async Read + Write trait boundary.

Intermediates communication across all layers (MQTTS, FTPS, RTSPS, Port 6000).
Automatically implemented for any types satisfying the core `embedded-io-async` traits.

#### Implementors

- `T`

### `AsyncUdpSocket`

```rust
trait AsyncUdpSocket { ... }
```


Asynchronous UDP Socket trait for unicast and multicast printer discovery.

Interlaces with Port 2021 SSDP traffic defined in [REF-NET-DISC]. Implemented by every
platform on an already-existing socket. For constructing a *new* socket bound to an
address string, see [`BindableUdpSocket`](#bindableudpsocket) — kept separate because Embassy's network
stack cannot support it (see that trait's doc comment).

#### Required Methods

- `fn send_to(&self, buf: &[u8], target: SocketAddr) -> Result<usize, SocketError>`

  Dispatches a raw datagram payload to the given target address.

- `fn recv_from(&self, buf: &mut [u8]) -> Result<(usize, SocketAddr), SocketError>`

  Listens for incoming datagrams, populating the buffer and returning the source address.

  Implementations must not busy-spin: on a "no data yet" outcome, either genuinely
  block/wait for data, or internally yield for a bounded duration (e.g. via
  [`TimerProvider::sleep`](#timerprovider)) before reporting `Err`. A synchronous non-blocking read
  that returns instantly on every "would block" call defeats the caller's own pacing
  — `discover_devices` (`src/discovery/mod.rs`) polls this in a tight loop relying on
  each call to provide some wait/yield, and an implementation that returns immediately
  turns that loop into a genuine busy-spin, burning 100% CPU and potentially starving
  other tasks on single-core/cooperative-scheduler platforms.

  `Err(SocketError::TimedOut)` is the "no data yet" signal discovery retries on. Any
  other error reaches `DiscoveryEngine::poll_next_device`'s caller as a socket fault —
  on Embassy, which drives that engine directly, typically ending the pass — so an
  implementation must not report a recoverable per-datagram condition (e.g. one
  oversized packet) as an error.

#### Implementors

- [`EmbassyUdpSocket`](embassy/index.md#embassyudpsocket)
- [`TokioUdpSocket`](tokio/index.md#tokioudpsocket)

### `BindableUdpSocket`

```rust
trait BindableUdpSocket: AsyncUdpSocket + Sized { ... }
```


Dynamically constructs a new UDP socket bound to a local address.

Only implementable on platforms with OS-level dynamic socket creation (std/tokio,
ESP-IDF's BSD sockets). Embassy-net sockets must be constructed from pre-allocated
buffer slices supplied by the caller and bound via a typed `IpListenEndpoint` on an
already-existing socket, not a `SocketAddr` — so `EmbassyUdpSocket` does not implement
this trait. Mirrors the existing `TlsConnector`/`RawStreamFactory` split, which draws the
same boundary for TLS connection setup.

#### Required Methods

- `fn bind(addr: SocketAddr) -> Result<Self, SocketError>`

  Binds to the designated local address, constructing a new socket.

#### Implementors

- [`TokioUdpSocket`](tokio/index.md#tokioudpsocket)

### `RawStreamFactory<RawIO: AsyncIo>`

```rust
trait RawStreamFactory<RawIO: AsyncIo> { ... }
```


Dials a fresh, un-encrypted (pre-TLS) raw stream to a host:port.

Protocol-neutral by design: MQTT's lazy connect (`PrinterClient::ensure_mqtt`) and FTPS's
per-transfer passive data channel (`Ftps::list_directory`/`upload_file`/
`download_file`) both just need "give me a raw stream to host:port" with no
protocol-specific semantics in the trait itself — confirmed by every implementor
(`TokioRawStreamFactory`, `EspIdfRawStreamFactory`, `EmbassyRawStreamFactory`) having zero
FTP- or MQTT-specific logic. Non-consuming (`&self`) so a `PrinterClient` can hold one
persistently and call it on every lazy (re)connect, mirroring `TlsConnector::connect`.

#### Required Methods

- `fn dial(&self, host: &str, port: u16) -> Result<RawIO, SocketError>`

  Connects a raw, un-encrypted socket to the designated host and port.

  A backend may accept only some address forms and reject the rest with
  [`SocketError::InvalidInput`]: embassy takes IPv4 literals only.

#### Provided Methods 

- `fn abort_on_drop(&self, _stream: &mut RawIO)`

  Arranges for `stream`'s connection to end with a TCP RST, not a FIN, when it is dropped.

  Only for a download stopped early (`Ftps::download_prefix`): a Bambu printer ignores
  a FIN on a data channel and sends the rest of the file, but stops at once on an RST (P1S,
  GitHub issue #629). Every other teardown keeps its FIN, which protects data the printer
  has not read yet.

  The default does nothing. That is enough where the stack already ends such a connection
  with an RST once it is closed with received data unread: lwIP (ESP-IDF) sends one from
  `tcp_close_shutdown` in that case, and answers data arriving after the close with another
  from `tcp_input`; Linux does the same on close (RFC 2525), and macOS was seen to on the
  P1S. The embassy pool closes with a FIN and then drains, so its factory overrides this;
  tokio's sets a zero linger so the RST doesn't depend on what was left unread. A factory
  that wraps another must forward this, or the default silently turns the RST back into
  the wrapped stack's normal close.

#### Implementors

- [`EmbassyRawStreamFactory`](embassy/index.md#embassyrawstreamfactory)
- [`TokioRawStreamFactory`](tokio/index.md#tokiorawstreamfactory)

### `TimerProvider`

```rust
trait TimerProvider { ... }
```


Platform-neutral asynchronous sleep controller.

Required to resolve post-boot handshakes, retry throttling, and camera frame pacing
without burning processor cycles on embedded platforms.

#### Required Methods

- `fn sleep(&self, duration: core::time::Duration) -> Result<(), TimerError>`

  Suspends execution of the calling task for the specified duration.

  Returns an error on platforms where sleep scheduling can genuinely fail
  (e.g. ESP-IDF's FreeRTOS timer/task resources). Infallible platforms
  (tokio, embassy) always return `Ok(())`.

  `duration` can be as long as `Duration::MAX`, from a caller's timeout meant as "wait
  forever", so an implementation must not overflow its clock. Ending so long a sleep early
  is fine, as long as it is still far beyond any real wait: the built-in embedded timers
  cap it at a year.

- `fn now_millis(&self) -> u64`

  Returns the current monotonic clock value in milliseconds.

  The epoch is platform-specific (process start, system boot, etc.) — only
  *differences* between two calls are meaningful.

#### Provided Methods 

- `fn unix_millis(&self) -> Option<u64>`

  Returns wall-clock milliseconds since the Unix epoch, or `None` when the platform has no calendar clock.

  Only used as a seed that differs between independent processes (command `sequence_id`s),
  never for timing, so an unsynchronised clock is acceptable. `None` (the default) makes
  callers fall back to [`now_millis`](#timerprovider), whose epoch two processes started
  together can share.

- `fn has_real_clock(&self) -> bool`

  Whether this timer provides genuine wall-clock timing.
  `true` (the default) for every real platform implementation (`TokioTimer`, `EmbassyTimer`,
  `EspIdfTimer`). Only `PrinterClient`'s `DummyTimer` default overrides this to `false`.

  Exists so code that races an I/O operation against
  [`sleep()`](#timerprovider) — e.g. `src/mqtt/client/mod.rs`'s `poll_wire`/
  `src/mqtt/client/frame.rs`'s `read_exact_packet` per-read deadline — can tell whether
  doing so will actually bound anything. `DummyTimer::sleep()` intentionally completes
  instantly regardless of the requested duration (so it never blocks retry/backoff loops
  that happen to be generic over `TimerProvider`); racing against it would make
  such a race resolve to "timed out" on essentially every call that doesn't also
  complete synchronously, silently turning "no wall-clock timeout configured" into
  "everything times out immediately" instead of the intended "no wall-clock
  protection here, fall back to other safety valves" (the same tradeoff
  `PrinterClient::poll_until`'s elapsed-time check already documents for
  `DummyTimer`). Callers should check this before racing against `sleep()` and
  skip the race entirely (plain unbounded await) when it's `false`.

#### Implementors

- [`EmbassyTimer`](embassy/index.md#embassytimer)
- [`TokioTimer`](tokio/index.md#tokiotimer)

### `TlsConnector<RawStream: AsyncIo>`

```rust
trait TlsConnector<RawStream: AsyncIo> { ... }
```


Abstract TLS secure stream connector trait.

Facilitates wrapping raw TCP transport interfaces inside secure SSL/TLS sessions
without enforcing a static library provider.

#### Associated Types

- `type Stream: 1`

#### Required Methods

- `fn connect(&self, host: &str, raw_stream: RawStream) -> Result<<Self as >::Stream, SocketError>`

  Negotiates a secure TLS handshake with the targeted printer.

#### Provided Methods 

- `fn close(&self, _stream: &mut <Self as >::Stream) -> Result<(), SocketError>`

  Sends the TLS `close_notify` alert, shutting the session down in an orderly way.

  Called by every teardown path in this crate (`PrinterClient::disconnect_mqtt`/
  `disconnect_ftps`/`disconnect_camera`, `FtpsClient::disconnect`, and the end of each
  FTPS data transfer) immediately before the stream is dropped. Without it the peer sees a
  truncated connection rather than a clean shutdown, which makes a real truncation attack
  indistinguishable from a normal teardown for anyone inspecting the wire.

  Defaults to a no-op so a backend whose TLS library exposes no shutdown seam stays
  honest rather than pretending — the ESP-IDF backend is exactly that case
  (`esp_idf_svc::tls::EspTls` only tears down in `Drop`). Takes `&mut Self::Stream` rather
  than consuming it so the caller keeps ownership and decides when the stream is released;
  closing does not necessarily free the session's buffers (on `mbedtls-rs` it does not —
  see `FtpsClient::disconnect`, which drops the stream for that reason).

  Best-effort by contract: the connection is going away regardless, so callers log and
  continue rather than propagating. Implementations must be idempotent — a second call
  on an already-closed stream is a no-op, not an error.

- `fn negotiated_version(&self, _stream: &<Self as >::Stream) -> Option<TlsVersion>`

  Returns the TLS protocol version negotiated on the given stream.

  Platforms that cannot inspect the negotiated version return `None`. This does **not**
  mean "skip validation" — a caller enforcing a specific version (e.g.
  `ftps::client::require_tls_1_2_if_enforced`, which P2S/X2D need) treats an
  undetermined `None` as a failure to confirm the required version and rejects the
  connection, the same as a confirmed wrong version. `None` only means "this platform
  has nothing useful to report" — whether that's fail-open or fail-closed is entirely
  up to the caller.

- `fn peer_chain_der(&self, _stream: &<Self as >::Stream) -> Option<Vec<Vec<u8>>>`

  Returns the peer's certificate chain exactly as presented during the handshake,
  DER-encoded, leaf first.

  Exists so a consumer can pin a printer's certificate — this crate ships no CA material
  and deliberately treats certificates as runtime input, so trust-on-first-use has to be
  built on top of it. Storage and policy (where a pin lives, what happens on a mismatch)
  belong to the caller; all this provides is read access to what the peer actually sent.
  To enforce a captured leaf on later connections, use `TokioTlsConnector::pinned` or
  `EspIdfTlsConnector::pinned`, which compare it inside `connect` (GitHub issue #642).

  Returns `None` where the platform cannot report it — a *lack of information*, never
  "the peer sent nothing" and never "skip validation". A caller enforcing a pin must treat
  `None` as a failure to confirm, exactly as `negotiated_version` documents above.

  Whether the chain contains the issuing CA or only the leaf is up to the peer, and that
  decides what pinning is possible. Confirmed on a P1S: two certificates, the `CN=<serial>`
  leaf followed by the self-signed `CN=BBL CA` root (`CA:TRUE`) — so an anchor *can* be
  captured at first contact and fed back through `with_certs(..)` for genuine chain
  verification, as an alternative to pinning the leaf. Only the P1S has
  been checked; use `bambino-cli inspect-cert` to confirm any other model rather than
  assuming it generalizes.

  The returned DER is copied out of the live session: on ESP-IDF the chain is owned by the
  SSL context and is freed on drop or renegotiation, so borrowing it would dangle.

- `fn raw_stream_mut<'s>(&self, _stream: &'s mut <Self as >::Stream) -> Option<&'s mut RawStream>`

  Returns the raw stream under `stream`'s TLS session, for [`RawStreamFactory::abort_on_drop`](#rawstreamfactory) only.

  Never read or write through it: bytes that bypass the session corrupt it. `None` (the
  default) where the backend can't hand the raw stream out; an abort then relies on the
  stack's own close, as [`RawStreamFactory::abort_on_drop`](#rawstreamfactory) describes.

#### Implementors

- [`EmbassyTlsConnector`](embassy/index.md#embassytlsconnector)
- [`TokioTlsConnector`](tokio/index.md#tokiotlsconnector)

