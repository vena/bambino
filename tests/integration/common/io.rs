//! # Shared In-Memory I/O Mock Primitives
//!
//! Provides dummy TLS connectors and dynamic stream factories to allow
//! integration tests to run entirely in-memory over `tokio::io::duplex` pipes.
//!
//! **Why this is necessary:**
//! Establishing actual TLS sessions in tests requires generating and trusting
//! self-signed certificates, which makes tests flaky and dependent on the host OS's
//! networking stack. These dummies strip away the cryptographic and physical transport
//! layers, allowing us to verify the pure state-machine logic of our protocol clients.

use std::sync::Arc;
use tokio::sync::Mutex;

use bambino::io::{
    AsyncIo, RawStreamFactory, SocketError, TimerError, TimerProvider, TlsConnector, TlsVersion,
    TokioIo,
};

/// A stream factory that hands out its queued streams in order, one per dial, then refuses.
#[derive(Clone, Default)]
pub struct QueueFactory(
    Arc<std::sync::Mutex<std::collections::VecDeque<TokioIo<tokio::io::DuplexStream>>>>,
);

impl QueueFactory {
    /// Queues `stream` for a later dial.
    pub fn push(&self, stream: TokioIo<tokio::io::DuplexStream>) {
        self.0.lock().unwrap().push_back(stream);
    }
}

impl RawStreamFactory<TokioIo<tokio::io::DuplexStream>> for QueueFactory {
    async fn dial(
        &self,
        _host: &str,
        _port: u16,
    ) -> Result<TokioIo<tokio::io::DuplexStream>, SocketError> {
        let next = self.0.lock().unwrap().pop_front();
        next.ok_or(SocketError::ConnectionRefused)
    }
}

/// The slot a [`MockDataStreamFactory`] dials from: one preloaded duplex stream, or none.
pub type DataContainer = Arc<Mutex<Option<TokioIo<tokio::io::DuplexStream>>>>;

/// True on the first call for `flag`, false on every later one — the "first connect is the
/// FTPS control channel, the rest are data channels" rule the data-channel connectors share.
///
/// `TlsConnector::connect` takes no port (the raw stream is already connected), so "which
/// channel" is exactly "was this the first `connect()` on this instance", matching how
/// `FtpsClient` sequences connects: control once, then one data connect per transfer.
fn first_connect(flag: &std::sync::atomic::AtomicBool) -> bool {
    !flag.swap(true, std::sync::atomic::Ordering::SeqCst)
}

/// A pass-through TLS connector for testing.
///
/// Immediately returns the raw stream unchanged without attempting any cryptographic
/// handshake. This allows tests to evaluate plaintext protocol interactions while
/// satisfying the client's strict `TlsConnector` trait bounds.
pub struct DummyTlsConnector;

impl<RawIO: AsyncIo> TlsConnector<RawIO> for DummyTlsConnector {
    type Stream = RawIO;

    async fn connect(&self, _host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        Ok(raw_stream)
    }

    /// The stream is its own raw stream, so an abort reaches the factory as on embassy.
    fn raw_stream_mut<'s>(&self, stream: &'s mut RawIO) -> Option<&'s mut RawIO> {
        Some(stream)
    }
}

/// A pass-through TLS connector that reports a specific negotiated TLS version.
pub struct VersionReportingTlsConnector(pub Option<TlsVersion>);

impl<RawIO: AsyncIo> TlsConnector<RawIO> for VersionReportingTlsConnector {
    type Stream = RawIO;

    async fn connect(&self, _host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        Ok(raw_stream)
    }

    fn negotiated_version(&self, _stream: &Self::Stream) -> Option<TlsVersion> {
        self.0
    }
}

/// A pass-through TLS connector that reports a different negotiated version on the first
/// `negotiated_version()` call than on every later one.
///
/// It counts `negotiated_version()` calls, not `connect()`s: the stream is the raw stream passed
/// through, so it carries no tag saying which connect produced it. The first call is the control
/// channel's only because `ftps::client::require_tls_1_2_if_enforced` asks exactly once per
/// connect, and only on a model that enforces TLS 1.2 — use this with such a model (P2S), and
/// revisit it if that check gains a second call site. Exercises `open_data_channel`'s own `require_tls_1_2_if_enforced` recheck
/// (`src/ftps/client.rs`'s "defense in depth" comment) independently of the control-channel
/// check `FtpsClient::connect` already performs, since TLS session resumption isn't
/// verified to carry the negotiated version forward.
pub struct PerCallVersionReportingTlsConnector {
    pub control: Option<TlsVersion>,
    pub data: Option<TlsVersion>,
    call_count: std::sync::atomic::AtomicUsize,
}

impl PerCallVersionReportingTlsConnector {
    pub fn new(control: Option<TlsVersion>, data: Option<TlsVersion>) -> Self {
        Self {
            control,
            data,
            call_count: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl<RawIO: AsyncIo> TlsConnector<RawIO> for PerCallVersionReportingTlsConnector {
    type Stream = RawIO;

    async fn connect(&self, _host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        Ok(raw_stream)
    }

    fn negotiated_version(&self, _stream: &Self::Stream) -> Option<TlsVersion> {
        let call = self
            .call_count
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if call == 0 { self.control } else { self.data }
    }
}

/// A TLS connector that succeeds on the first `connect()` call (the FTPS implicit
/// control channel) but fails on every subsequent call — i.e. it always fails a PASV
/// data-channel connect attempt.
///
/// Used to exercise the `poisoned` flag (`.claude/rules/ftps-poisoning.md`): simulates a
/// data-channel TLS handshake failure after the server has already sent its `150`/`125`
/// "opening data connection" reply, to verify the control channel doesn't get left desynced.
///
/// Tells the channels apart with [`first_connect`].
pub struct FailingDataTlsConnector {
    control_channel_connected: std::sync::atomic::AtomicBool,
}

impl FailingDataTlsConnector {
    pub fn new() -> Self {
        Self {
            control_channel_connected: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl<RawIO: AsyncIo> TlsConnector<RawIO> for FailingDataTlsConnector {
    type Stream = RawIO;

    async fn connect(&self, _host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        if first_connect(&self.control_channel_connected) {
            Ok(raw_stream)
        } else {
            Err(SocketError::ConnectionAborted)
        }
    }
}

/// A TLS connector that succeeds on the first `connect()` (the FTPS control channel) and never
/// finishes a later one, like a printer that accepts TCP on the data port and never handshakes.
pub struct StallingDataTlsConnector {
    control_channel_connected: std::sync::atomic::AtomicBool,
}

impl StallingDataTlsConnector {
    pub fn new() -> Self {
        Self {
            control_channel_connected: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl<RawIO: AsyncIo> TlsConnector<RawIO> for StallingDataTlsConnector {
    type Stream = RawIO;

    async fn connect(&self, _host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        if !first_connect(&self.control_channel_connected) {
            std::future::pending::<()>().await;
        }
        Ok(raw_stream)
    }
}

/// A factory whose dial never completes, like a data port behind a firewall that drops packets.
pub struct StallingFactory;

impl<RawIO: AsyncIo> RawStreamFactory<RawIO> for StallingFactory {
    async fn dial(&self, _host: &str, _port: u16) -> Result<RawIO, SocketError> {
        std::future::pending().await
    }
}

/// A stream, connector or factory that suspends once before each operation of the one it wraps.
///
/// In-memory I/O mostly completes on its first poll, which hides the points where a caller could
/// drop the future. This makes every one of them a real suspension.
pub struct Yielding<Inner>(pub Inner);

impl<S: AsyncIo> embedded_io_async::ErrorType for Yielding<S> {
    type Error = S::Error;
}

impl<S: AsyncIo> embedded_io_async::Read for Yielding<S> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        tokio::task::yield_now().await;
        self.0.read(buf).await
    }
}

impl<S: AsyncIo> embedded_io_async::Write for Yielding<S> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        tokio::task::yield_now().await;
        self.0.write(buf).await
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        tokio::task::yield_now().await;
        self.0.flush().await
    }
}

impl<RawIO: AsyncIo, Tls: TlsConnector<RawIO>> TlsConnector<RawIO> for Yielding<Tls> {
    type Stream = Yielding<Tls::Stream>;

    async fn connect(&self, host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        tokio::task::yield_now().await;
        self.0.connect(host, raw_stream).await.map(Yielding)
    }

    async fn close(&self, stream: &mut Self::Stream) -> Result<(), SocketError> {
        tokio::task::yield_now().await;
        self.0.close(&mut stream.0).await
    }
}

impl<RawIO: AsyncIo, Factory: RawStreamFactory<RawIO>> RawStreamFactory<RawIO>
    for Yielding<Factory>
{
    async fn dial(&self, host: &str, port: u16) -> Result<RawIO, SocketError> {
        tokio::task::yield_now().await;
        self.0.dial(host, port).await
    }
}

/// A stream whose writes or flushes fail with a chosen `ErrorKind`; reads pass through.
pub struct FaultyStream<RawIO> {
    inner: RawIO,
    write_error: Option<embedded_io_async::ErrorKind>,
    flush_error: Option<embedded_io_async::ErrorKind>,
}

impl<RawIO: AsyncIo> embedded_io_async::ErrorType for FaultyStream<RawIO> {
    type Error = embedded_io_async::ErrorKind;
}

impl<RawIO: AsyncIo> embedded_io_async::Read for FaultyStream<RawIO> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        self.inner
            .read(buf)
            .await
            .map_err(|e| embedded_io_async::Error::kind(&e))
    }
}

impl<RawIO: AsyncIo> embedded_io_async::Write for FaultyStream<RawIO> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        if let Some(kind) = self.write_error {
            return Err(kind);
        }
        self.inner
            .write(buf)
            .await
            .map_err(|e| embedded_io_async::Error::kind(&e))
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        if let Some(kind) = self.flush_error {
            return Err(kind);
        }
        self.inner
            .flush()
            .await
            .map_err(|e| embedded_io_async::Error::kind(&e))
    }
}

/// A pass-through TLS connector whose first `connect()` (the FTPS control channel) yields a
/// working stream and every later one (a data channel) a [`FaultyStream`] that fails its writes
/// or flush with the configured kinds.
///
/// For asserting that a data-channel write failure keeps its error kind, e.g. that running out
/// of memory mid-upload reports `ResourceExhausted` rather than a dropped link (issue #389).
pub struct FaultyDataTlsConnector {
    control_channel_connected: std::sync::atomic::AtomicBool,
    write_error: Option<embedded_io_async::ErrorKind>,
    flush_error: Option<embedded_io_async::ErrorKind>,
}

impl FaultyDataTlsConnector {
    pub fn new(
        write_error: Option<embedded_io_async::ErrorKind>,
        flush_error: Option<embedded_io_async::ErrorKind>,
    ) -> Self {
        Self {
            control_channel_connected: std::sync::atomic::AtomicBool::new(false),
            write_error,
            flush_error,
        }
    }
}

impl<RawIO: AsyncIo> TlsConnector<RawIO> for FaultyDataTlsConnector {
    type Stream = FaultyStream<RawIO>;

    async fn connect(&self, _host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        let is_data_channel = !first_connect(&self.control_channel_connected);
        Ok(FaultyStream {
            inner: raw_stream,
            write_error: self.write_error.filter(|_| is_data_channel),
            flush_error: self.flush_error.filter(|_| is_data_channel),
        })
    }
}

/// A pass-through TLS connector that records the `host` string it was given, so tests can
/// assert *which* identity value (serial vs. IP) a connect call site actually sent — see
/// `.claude/rules/tls-identity-sni.md`.
pub struct HostCapturingTlsConnector {
    pub captured_host: Arc<Mutex<Option<String>>>,
}

impl HostCapturingTlsConnector {
    /// Returns the connector plus a cloned handle to its capture cell — grab the handle before
    /// handing the connector's ownership off to `connect()`, which consumes it.
    pub fn new() -> (Self, Arc<Mutex<Option<String>>>) {
        let captured_host = Arc::new(Mutex::new(None));
        (
            Self {
                captured_host: captured_host.clone(),
            },
            captured_host,
        )
    }
}

impl<RawIO: AsyncIo> TlsConnector<RawIO> for HostCapturingTlsConnector {
    type Stream = RawIO;

    async fn connect(&self, host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        *self.captured_host.lock().await = Some(host.to_string());
        Ok(raw_stream)
    }
}

/// A pass-through TLS connector that counts how many times `close()` was called on it.
///
/// Guards the teardown wiring from GitHub issue #293: `TlsConnector::close` defaults to a
/// no-op, so a teardown path that forgets to call it fails nothing and logs nothing — the
/// symptom only ever showed up as an `mbedtls-rs` warning on real hardware. Counting the calls
/// is the part a mock *can* verify; whether a `close_notify` actually reaches the peer is a
/// wire-level question (`.claude/rules/wire-framing-hardware-verification.md`) that belongs to
/// `embassy-hw-probe`.
pub struct CloseCountingTlsConnector {
    pub closes: Arc<std::sync::atomic::AtomicUsize>,
}

impl CloseCountingTlsConnector {
    /// Returns the connector plus a cloned handle to its counter — grab the handle before
    /// handing the connector's ownership off to `connect()`, which consumes it.
    pub fn new() -> (Self, Arc<std::sync::atomic::AtomicUsize>) {
        let closes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        (
            Self {
                closes: closes.clone(),
            },
            closes,
        )
    }
}

impl<RawIO: AsyncIo> TlsConnector<RawIO> for CloseCountingTlsConnector {
    type Stream = RawIO;

    async fn connect(&self, _host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        Ok(raw_stream)
    }

    async fn close(&self, _stream: &mut Self::Stream) -> Result<(), SocketError> {
        self.closes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

/// A real-clock timer that runs 100 times fast, so a 30 s bound takes 300 ms.
pub struct FastTimer;

impl TimerProvider for FastTimer {
    async fn sleep(&self, duration: std::time::Duration) -> Result<(), TimerError> {
        tokio::time::sleep(duration / 100).await;
        Ok(())
    }

    /// Stands still: each deadline is computed just before the sleep that enforces it.
    fn now_millis(&self) -> u64 {
        0
    }
}

/// A pass-through TLS connector whose `close()` never completes, like a `close_notify` flush to a
/// peer that stopped draining its socket.
pub struct StallingCloseTlsConnector;

impl<RawIO: AsyncIo> TlsConnector<RawIO> for StallingCloseTlsConnector {
    type Stream = RawIO;

    async fn connect(&self, _host: &str, raw_stream: RawIO) -> Result<Self::Stream, SocketError> {
        Ok(raw_stream)
    }

    async fn close(&self, _stream: &mut Self::Stream) -> Result<(), SocketError> {
        std::future::pending().await
    }
}

/// A dynamic, in-memory stream factory for passive FTP data channels.
///
/// **Why this is used:**
/// Under FTPS, passive transfers (`PASV`) require the client to establish a brand new
/// socket connection back to the server. Since we are testing in-memory using duplex
/// streams, we cannot bind to real TCP ports. This factory holds a pre-allocated
/// loopback stream and yields it when the FTPS client attempts to dial the passive port.
pub struct MockDataStreamFactory {
    /// Container holding the pre-allocated duplex stream representing the passive channel.
    pub active_stream: DataContainer,
    /// Every `(host, port)` pair `dial()` was asked for, in call order.
    ///
    /// `dial()` yields the same preloaded stream regardless of its arguments, so without this
    /// nothing observed them: a regression producing port `0`, a stale port, or the serial in
    /// place of the IP on the data dial passed every integration test (the *control* channel's
    /// serial-vs-IP choice is guarded separately by
    /// `test_ftps_control_channel_connects_with_serial_not_ip`).
    pub dialed: Arc<Mutex<Vec<(String, u16)>>>,
    /// How many times `abort_on_drop` was called: once per early-stopped download.
    pub aborted: Arc<std::sync::atomic::AtomicUsize>,
}

impl MockDataStreamFactory {
    /// Builds a factory over `active_stream` with an empty dial log.
    pub fn new(active_stream: DataContainer) -> Self {
        Self {
            active_stream,
            dialed: Arc::new(Mutex::new(Vec::new())),
            aborted: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    /// A factory with nothing to dial: every `dial()` is refused.
    pub fn empty() -> Self {
        Self::new(Arc::new(Mutex::new(None)))
    }

    /// A factory preloaded with `stream`, plus a handle to its slot for refilling it later.
    pub fn with_stream(stream: TokioIo<tokio::io::DuplexStream>) -> (Self, DataContainer) {
        let container: DataContainer = Arc::new(Mutex::new(Some(stream)));
        (Self::new(container.clone()), container)
    }
}

impl RawStreamFactory<TokioIo<tokio::io::DuplexStream>> for MockDataStreamFactory {
    async fn dial(
        &self,
        host: &str,
        port: u16,
    ) -> Result<TokioIo<tokio::io::DuplexStream>, SocketError> {
        self.dialed.lock().await.push((host.to_string(), port));
        let mut guard = self.active_stream.lock().await;
        // Yield the stream if available, otherwise simulate a standard TCP connection refusal
        guard.take().ok_or(SocketError::ConnectionRefused)
    }

    fn abort_on_drop(&self, _stream: &mut TokioIo<tokio::io::DuplexStream>) {
        self.aborted
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A real clock running a hundred times faster than wall time, so a test can wait out the
/// client's fixed deadlines (keepalive pings, homing) in under a second.
pub struct FastClock(std::time::Instant);

impl FastClock {
    const SPEEDUP: u32 = 100;

    pub fn new() -> Self {
        Self(std::time::Instant::now())
    }
}

impl bambino::io::TimerProvider for FastClock {
    async fn sleep(&self, duration: std::time::Duration) -> Result<(), bambino::io::TimerError> {
        tokio::time::sleep(duration / Self::SPEEDUP).await;
        Ok(())
    }

    fn now_millis(&self) -> u64 {
        (self.0.elapsed() * Self::SPEEDUP).as_millis() as u64
    }
}
