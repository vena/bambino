//! # Bare-Metal Embassy Runtime Integration
//!
//! Provides the concrete bindings of the abstract IO, Secure TLS transport,
//! and Timer interfaces for bare-metal targets utilizing the Embassy network
//! stack and `mbedtls-rs`.

use crate::io::{
    AsyncIo, AsyncUdpSocket, RawStreamFactory, SocketError, TimerError, TimerProvider,
    TlsConnector, TlsVersion, capped_sleep_micros, map_mbedtls_verify_flags, mbedtls_error_kind,
};

#[cfg(all(feature = "embassy", not(feature = "std")))]
use alloc::{boxed::Box, vec::Vec};

/// Timer implementation designed for the hardware microsecond clock in Embassy.
pub struct EmbassyTimer;

impl TimerProvider for EmbassyTimer {
    async fn sleep(&self, duration: core::time::Duration) -> Result<(), TimerError> {
        let micros = capped_sleep_micros(duration);
        ::embassy_time::Timer::after(::embassy_time::Duration::from_micros(micros)).await;
        Ok(())
    }

    fn now_millis(&self) -> u64 {
        ::embassy_time::Instant::now().as_millis()
    }
}

/// UDP Socket implementation designed for the Embassy network stack.
///
/// Under Embassy, binding and state registration are coordinated via the stack's SocketSet
/// pool at boot time, so this type only implements [`AsyncUdpSocket`] (send/recv on an
/// already-existing socket) — it deliberately does not implement `BindableUdpSocket`,
/// since embassy-net's `UdpSocket::new()` requires pre-allocated buffer slices and its
/// `bind()` takes a typed `IpListenEndpoint`, not a `SocketAddr`. Construct one with
/// [`EmbassyUdpSocket::new()`] from an already-bound `embassy_net::udp::UdpSocket`.
pub struct EmbassyUdpSocket<'a> {
    inner: ::embassy_net::udp::UdpSocket<'a>,
}

impl<'a> EmbassyUdpSocket<'a> {
    /// Creates a wrapper using a pre-initialized Embassy UDP socket.
    pub fn new(inner: ::embassy_net::udp::UdpSocket<'a>) -> Self {
        Self { inner }
    }
}

impl<'a> AsyncUdpSocket for EmbassyUdpSocket<'a> {
    async fn send_to(
        &self,
        buf: &[u8],
        target: core::net::SocketAddr,
    ) -> Result<usize, SocketError> {
        // smoltcp's `From<SocketAddr> for IpEndpoint` requires both "proto-ipv4" and
        // "proto-ipv6"; this crate only enables "proto-ipv4" (SSDP is IPv4-only — multicast
        // 239.255.255.250 and broadcast 255.255.255.255 have no IPv6 equivalent), so convert
        // via `SocketAddrV4` explicitly and reject V6 targets.
        let endpoint: ::embassy_net::IpEndpoint = match target {
            core::net::SocketAddr::V4(v4) => v4.into(),
            core::net::SocketAddr::V6(_) => return Err(SocketError::InvalidInput),
        };
        // Embassy-net UDP socket utilizes standard slice transmission
        self.inner
            .send_to(buf, endpoint)
            .await
            // Preserve the specific embassy-net failure mode instead of collapsing
            // every `SendError` variant to `ConnectionReset` — `NoRoute` has no matching
            // `SocketError` variant (kept as `Other`, honest rather than a wrong-shaped
            // guess); `SocketNotBound`/`PacketTooLarge` map to existing variants that fit.
            .map_err(|e| match e {
                ::embassy_net::udp::SendError::NoRoute => {
                    SocketError::Other("embassy UDP send: no route to host".into())
                }
                ::embassy_net::udp::SendError::SocketNotBound => SocketError::NotConnected,
                ::embassy_net::udp::SendError::PacketTooLarge => SocketError::InvalidInput,
            })?;
        Ok(buf.len())
    }

    async fn recv_from(
        &self,
        buf: &mut [u8],
    ) -> Result<(usize, core::net::SocketAddr), SocketError> {
        loop {
            match self.inner.recv_from(buf).await {
                // Under embassy-net 0.9.1, UdpMetadata wraps its IpEndpoint target inside the
                // `endpoint` field. `smoltcp::wire::IpEndpoint` converts directly to
                // `core::net::SocketAddr` — no string round-trip needed.
                Ok((len, from_endpoint)) => return Ok((len, from_endpoint.endpoint.into())),
                // smoltcp has already dropped the oversized datagram, so nothing is lost by
                // waiting for the next one. Returning an error here ended a whole discovery
                // pass over one stray packet from any device on the LAN; tokio truncates
                // such a datagram and carries on.
                Err(::embassy_net::udp::RecvError::Truncated) => {
                    log::debug!(
                        "embassy UDP recv: dropped a datagram larger than the {}-byte buffer",
                        buf.len()
                    );
                }
            }
        }
    }
}

/// TLS Secure connector wrapping an `mbedtls-rs` async [`Session`](::mbedtls_rs::Session).
///
/// **One global `Tls` instance.** MbedTLS only permits one active library instance
/// program-wide (enforced by `mbedtls-rs` itself — a second `Tls::new()` call errors while one
/// is already live). The caller constructs that single `::mbedtls_rs::Tls` once at startup
/// (e.g. behind a `static_cell::StaticCell`, like [`EmbassySocketBuffers`] below — see the
/// README's Embassy setup example) and passes a
/// [`TlsReference`](::mbedtls_rs::TlsReference) — a cheap `Copy` handle, not the `Tls` itself —
/// into each `EmbassyTlsConnector::unverified()`/`verified()` call. This lets MQTT's connector and FTPS's
/// control/data connectors all share the one instance concurrently.
///
/// **No caller-supplied buffers.** `mbedtls-rs`
/// allocates its own SSL context/config/record buffers per `Session` (via `mbedtls_calloc`,
/// 16 KiB in/out by default — see `Cargo.toml`'s `mbedtls-rs` dependency comment to shrink
/// this via the `ssl-in-content-len-<N>`/`ssl-out-content-len-<N>` features), so `connect()`
/// can be called repeatedly on the same connector — there is no one-shot buffer-consumption
/// constraint to work around.
///
/// **`negotiated_version` reports the real negotiated version.** `mbedtls-rs` 0.3 added
/// `Session::tls_version()`, so `FtpsClient::connect()`'s TLS-1.2 enforcement check can be
/// satisfied for real on P2S/X2D rather than always failing closed — no need for
/// `PrinterClient::with_ftps_allow_unverified_tls_1_2(true)` when the printer genuinely
/// negotiates 1.2 (see `src/ftps/CLAUDE.md` and this module's `CLAUDE.md`). This connector
/// still sets only `min_version`, so it cannot *cap* the peer at 1.2; a printer that
/// insisted on 1.3 would fail the check rather than be downgraded.
///
/// **No built-in connect timeout**, same as before: `connect()` has no retry/poll loop of its
/// own to bound — the hang risk lives inside `mbedtls-rs`'s handshake await. Callers that need
/// a bounded connect must race `EmbassyTlsConnector::connect` against
/// `embassy_time::with_timeout` themselves.
///
/// **No `pinned()` constructor**, unlike `TokioTlsConnector::pinned` and
/// `EspIdfTlsConnector::pinned`. Both compare the peer's leaf byte for byte, and `mbedtls-rs` 0.3
/// gives this backend no way to see that leaf (see `peer_chain_der` below) or to install a verify
/// callback of its own. Passing the pin to [`Self::verified`] is not a substitute: mbedTLS
/// accepts an end-entity anchor only when it is self-issued, and still checks its name (GitHub
/// issue #642). Left out rather than made to fail on every connect, so the gap shows at compile
/// time.
///
/// `Clone` is cheap (`mbedtls-rs` reference-counts a parsed `Certificate`), so one connector can
/// serve every `PrinterClient` channel.
#[derive(Clone)]
pub struct EmbassyTlsConnector<'a> {
    tls: ::mbedtls_rs::TlsReference<'a>,
    ca_chain: Option<::mbedtls_rs::Certificate<'a>>,
    creds: Option<::mbedtls_rs::Credentials<'a>>,
}

impl<'a> EmbassyTlsConnector<'a> {
    /// A connector against the single active [`Tls`](::mbedtls_rs::Tls) instance that never checks the printer's certificate.
    ///
    /// The name matches `TokioTlsConnector::unverified` and `EspIdfTlsConnector::unverified`, so
    /// skipping verification is always spelled out. Bambu printer certs chain to a private BBL CA
    /// that no OS trust store carries, which is why this exists; prefer [`Self::verified`] when
    /// you hold that CA.
    pub fn unverified(tls: ::mbedtls_rs::TlsReference<'a>) -> Self {
        Self {
            tls,
            ca_chain: None,
            creds: None,
        }
    }

    /// A connector that verifies the printer's certificate against `ca_chain`.
    pub fn verified(
        tls: ::mbedtls_rs::TlsReference<'a>,
        ca_chain: ::mbedtls_rs::Certificate<'a>,
    ) -> Self {
        Self {
            tls,
            ca_chain: Some(ca_chain),
            creds: None,
        }
    }

    /// Supplies client credentials for mutual TLS (mTLS).
    #[must_use]
    pub fn with_client_credentials(mut self, creds: ::mbedtls_rs::Credentials<'a>) -> Self {
        self.creds = Some(creds);
        self
    }
}

/// TLS stream returned by [`EmbassyTlsConnector::connect`], wrapping an `mbedtls-rs` [`Session`](::mbedtls_rs::Session) so a failed read or write keeps its cause.
///
/// `Session` implements `embedded_io_async` itself, but its error reports every mbedTLS failure
/// as `ErrorKind::Other` (`mbedtls-rs` 0.3.0, `impl embedded_io::Error for SessionError`), so
/// running out of memory, a peer reset, and a send failure all looked the same to a caller.
/// This stream reclassifies the mbedTLS code with the table the ESP-IDF backend uses, so an
/// allocation failure surfaces as `OutOfMemory` and from there as
/// [`SocketError::ResourceExhausted`] (GitHub issue #385). Errors from the underlying stream
/// keep their own kind. Reads and writes forward to `Session` unchanged otherwise, including
/// its lack of cancel safety.
///
/// [`session`](Self::session) and [`session_mut`](Self::session_mut) reach the `Session` for
/// anything else it offers.
pub struct EmbassyTlsStream<'a, T: AsyncIo>(::mbedtls_rs::Session<'a, T>);

impl<'a, T: AsyncIo> EmbassyTlsStream<'a, T> {
    /// Returns the underlying `mbedtls-rs` session.
    pub fn session(&self) -> &::mbedtls_rs::Session<'a, T> {
        &self.0
    }

    /// Returns the underlying `mbedtls-rs` session mutably.
    ///
    /// Reading or writing through it directly bypasses this stream's error classification.
    pub fn session_mut(&mut self) -> &mut ::mbedtls_rs::Session<'a, T> {
        &mut self.0
    }
}

/// Classifies an `mbedtls-rs` session failure: an underlying stream error keeps its kind, and an mbedTLS code goes through [`mbedtls_error_kind`].
fn session_error_kind(err: &::mbedtls_rs::SessionError) -> embedded_io_async::ErrorKind {
    match err {
        ::mbedtls_rs::SessionError::Io(kind) => *kind,
        ::mbedtls_rs::SessionError::MbedTls(e) => {
            mbedtls_error_kind(e.code()).unwrap_or_else(|| {
                log::debug!("mbedtls-rs session failed: {e:?}");
                embedded_io_async::ErrorKind::Other
            })
        }
    }
}

/// Maps a failed session setup, handshake, or close to a `SocketError`.
///
/// A classified failure keeps its class, so a peer reset during the handshake is
/// `ConnectionReset` here as on ESP-IDF, and an allocation failure is `ResourceExhausted` (GitHub
/// issue #385). Only an unclassified one (`ErrorKind::Other`) stays the `ConnectionAborted` these
/// steps always reported, rather than becoming a non-network `Other` a retry loop would give up on.
fn session_error(err: &::mbedtls_rs::SessionError) -> SocketError {
    match session_error_kind(err) {
        embedded_io_async::ErrorKind::Other => SocketError::ConnectionAborted,
        kind => crate::io::map_embedded_io_error_kind(kind),
    }
}

impl<T: AsyncIo> embedded_io_async::ErrorType for EmbassyTlsStream<'_, T> {
    type Error = embedded_io_async::ErrorKind;
}

impl<T: AsyncIo> embedded_io_async::Read for EmbassyTlsStream<'_, T> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        self.0.read(buf).await.map_err(|e| session_error_kind(&e))
    }
}

impl<T: AsyncIo> embedded_io_async::Write for EmbassyTlsStream<'_, T> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        self.0.write(buf).await.map_err(|e| session_error_kind(&e))
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        self.0.flush().await.map_err(|e| session_error_kind(&e))
    }
}

impl<'a, RawStream> TlsConnector<RawStream> for EmbassyTlsConnector<'a>
where
    RawStream: AsyncIo,
{
    type Stream = EmbassyTlsStream<'a, RawStream>;

    async fn connect(
        &self,
        host: &str,
        raw_stream: RawStream,
    ) -> Result<Self::Stream, SocketError> {
        let mut config = ::mbedtls_rs::ClientSessionConfig::new();
        config.ca_chain = self.ca_chain.clone();
        config.creds = self.creds.clone();
        config.auth_mode = if self.ca_chain.is_some() {
            ::mbedtls_rs::AuthMode::Required
        } else {
            ::mbedtls_rs::AuthMode::None
        };
        config.min_version = ::mbedtls_rs::TlsVersion::Tls1_2;

        let mut session = ::mbedtls_rs::Session::new(
            self.tls,
            raw_stream,
            &::mbedtls_rs::SessionConfig::Client(config),
        )
        .map_err(|e| {
            log::debug!("mbedtls-rs Session::new failed: {e:?}");
            session_error(&e)
        })?;

        // `ClientSessionConfig.server_name` can't hold `host` directly: its lifetime is
        // pinned to this connector's `'a` (the same `'a` as the returned `Self::Stream`), but
        // `host` only lives for this call. `set_server_name` takes an independent, shorter-lived
        // `&CStr` for exactly this reason — MbedTLS copies it internally via
        // `mbedtls_ssl_set_hostname` before `set_server_name` returns, so the `CString` below
        // doesn't need to outlive this function.
        let host_cstring = alloc::ffi::CString::new(host).map_err(|_| SocketError::InvalidInput)?;
        session.set_server_name(&host_cstring).map_err(|e| {
            log::debug!("mbedtls-rs set_server_name failed: {e:?}");
            session_error(&e)
        })?;

        // `tls_verification_details()` is the one post-handshake inspector `mbedtls-rs` does
        // expose (unlike a peer-cert accessor or the raw `mbedtls_ssl_context` pointer, whose
        // absence is why `peer_chain_der` returns `None` below) — it wraps
        // `mbedtls_ssl_get_verify_result`, so this backend can name *why* a certificate was
        // rejected even though it cannot hand the certificate itself back (GitHub issue #157).
        // A mask with no verdict falls back to the error's own mapping.
        if let Err(e) = session.connect().await {
            log::debug!("mbedtls-rs Session::connect failed: {e:?}");
            return Err(map_mbedtls_verify_flags(session.tls_verification_details())
                .map_or_else(|| session_error(&e), SocketError::CertificateInvalid));
        }

        Ok(EmbassyTlsStream(session))
    }

    /// Sends `close_notify` via `mbedtls-rs` 0.3's `Session::close()`.
    ///
    /// Idempotent for free: `Session::close` returns `Ok(())` immediately when its own
    /// `connected` flag is already clear, and clears that flag on success — which is also what
    /// silences the `Session dropped without being closed properly` warning `mbedtls-rs` emits
    /// from `Drop`.
    ///
    /// Closing does **not** release the session's record buffers; `mbedtls-rs` frees those in
    /// `Drop`, which on an ESP32-C6 is ~48 KB per session (GitHub issue #293). Callers that
    /// need the memory back must drop the stream, not merely close it.
    async fn close(&self, stream: &mut Self::Stream) -> Result<(), SocketError> {
        stream.0.close().await.map_err(|e| {
            log::debug!("mbedtls-rs Session::close failed: {e:?}");
            session_error(&e)
        })
    }

    /// Reports the TLS version actually negotiated, via `mbedtls-rs` 0.3's
    /// `Session::tls_version()`.
    ///
    /// `None` means the handshake has not completed (or the session was closed), never "this
    /// backend cannot tell": `mbedtls-rs` gates the accessor on its own `connected` flag
    /// because MbedTLS seeds the underlying field with the *configured maximum* version at
    /// setup and on every reset, which is not a version the peers have agreed on.
    fn negotiated_version(&self, stream: &Self::Stream) -> Option<TlsVersion> {
        match stream.0.tls_version()? {
            ::mbedtls_rs::TlsVersion::Tls1_2 => Some(TlsVersion::Tls12),
            ::mbedtls_rs::TlsVersion::Tls1_3 => Some(TlsVersion::Tls13),
        }
    }

    /// `mbedtls-rs` exposes neither a peer-certificate accessor nor the raw
    /// `mbedtls_ssl_context` pointer that would let this crate call
    /// `mbedtls_ssl_get_peer_cert` itself (confirmed by reading its 0.3.0 source: none of
    /// `Session`'s public methods gives access to the peer certificate). The ESP-IDF backend
    /// can do this only because `esp_tls_get_ssl_context` hands out that pointer. Return `None` honestly — a consumer pinning certificates cannot do so on this
    /// backend today, and must fail closed rather than be handed a fabricated empty chain.
    fn peer_chain_der(&self, _stream: &Self::Stream) -> Option<Vec<Vec<u8>>> {
        None
    }

    /// The stream under the session, via `mbedtls-rs` 0.3's `Session::stream()`.
    fn raw_stream_mut<'s>(&self, stream: &'s mut Self::Stream) -> Option<&'s mut RawStream> {
        Some(stream.0.stream())
    }
}

/// How often the pool task, and a dial waiting for a socket, recheck a connection that is still closing.
const SETTLE_POLL_MS: u64 = 10;
/// Bound on waiting for a forced RST to leave the stack.
const RST_FLUSH_BOUND_MS: u64 = 1_000;

/// Buffer storage for an [`EmbassySocketPool`] of `N` sockets.
///
/// Each socket gets a `TX_SZ`-byte send buffer and an `RX_SZ`-byte receive buffer. Plain byte
/// arrays, so it can be built in a `const` context and held in a `static_cell::StaticCell`;
/// [`EmbassySocketPool::new`] borrows it for the rest of the program.
pub struct EmbassySocketBuffers<
    const N: usize,
    const TX_SZ: usize = 2048,
    const RX_SZ: usize = 2048,
> {
    bufs: [([u8; TX_SZ], [u8; RX_SZ]); N],
}

impl<const N: usize, const TX_SZ: usize, const RX_SZ: usize> EmbassySocketBuffers<N, TX_SZ, RX_SZ> {
    /// Creates zeroed buffers.
    pub const fn new() -> Self {
        Self {
            bufs: [([0; TX_SZ], [0; RX_SZ]); N],
        }
    }
}

impl<const N: usize, const TX_SZ: usize, const RX_SZ: usize> Default
    for EmbassySocketBuffers<N, TX_SZ, RX_SZ>
{
    fn default() -> Self {
        Self::new()
    }
}

/// A fixed set of TCP sockets that every connection bambino makes over embassy-net is dialed on.
///
/// **Why bambino owns the sockets.** embassy-net removes a `TcpSocket` from the stack when it is
/// dropped, and removing it sends nothing: a FIN that `close()` queued a moment earlier is lost,
/// and the peer is never told the connection ended. embassy-net's own `TcpClient` pool drops its
/// sockets exactly that way, so it cannot close a connection cleanly. This pool creates its `N`
/// sockets once and never removes them. A dropped [`EmbassyTcpStream`] calls `close()` and hands
/// its socket back, the stack runner sends the FIN, and the socket is dialed again once the
/// connection has fully closed (`connect()` accepts a socket in `Closed` or `TimeWait`). Reusing
/// the same sockets for the program's life is also what lets their `&'static mut` buffers be
/// borrowed without `unsafe`.
///
/// **How a connection ends.** Always with a FIN, never an RST up front: an RST makes the printer
/// discard data it has acked but not yet read, such as the end of an uploaded file. The socket
/// counts as free only once the printer has sent its own FIN. Until then the pool reads and
/// discards whatever the printer still sends, so a transfer cancelled midway can finish and close
/// instead of stalling on a full receive window. A connection still closing 10 s after the drop
/// gets an RST. The pool enforces that bound itself rather than with `TcpSocket::set_timeout`: on
/// smoltcp 0.13.1, `close()` doesn't restart the timeout clock, so an idle connection would get
/// an RST in place of its FIN.
///
/// The one exception is a stream marked by [`EmbassyRawStreamFactory`]'s `abort_on_drop`, for a
/// download stopped early: its socket gets an RST at once, with no drain, because the printer
/// answers a FIN on a data channel by sending the rest of the file (GitHub issue #629).
///
/// **Waiting its turn.** A dial waits while any connection of this pool is still closing, so the
/// printer, which caps concurrent connections, never holds an old bambino connection alongside a
/// new one. A dial fails at once with [`SocketError::ResourceExhausted`] when every socket is held
/// by a live stream. Size `N` as the most connections held at once: FTPS alone holds control and
/// data together. `N` also caps how many of the printer's connection slots bambino can take, so a
/// smaller `N` leaves more room for other tools. The `N` sockets stay registered for the
/// program's life, so the stack's `StackResources` must count them.
///
/// **The pool task.** [`run`](Self::run) settles closing connections as soon as the printer
/// allows; spawn it once. Without it a dial settles them itself, but a connection dropped
/// mid-transfer then stays half-open, holding a printer slot, until the next dial.
///
/// One pool serves every channel: hand copies of the same [`EmbassyRawStreamFactory`] to MQTT,
/// FTPS and the camera.
///
/// ```ignore
/// static SOCKET_BUFS: StaticCell<EmbassySocketBuffers<3>> = StaticCell::new();
///
/// #[embassy_executor::task]
/// async fn socket_pool_task(pool: &'static EmbassySocketPool) -> ! {
///     pool.run().await
/// }
///
/// let pool = EmbassySocketPool::new(stack, SOCKET_BUFS.init(EmbassySocketBuffers::new()));
/// spawner.spawn(socket_pool_task(pool).unwrap());
/// let factory = EmbassyRawStreamFactory::new(pool);
/// ```
///
/// Like embassy-net's `Stack`, the pool is neither `Send` nor `Sync`: use it from the executor
/// that runs the network stack.
pub struct EmbassySocketPool {
    slots: core::cell::RefCell<Vec<Slot>>,
    /// Signalled whenever a stream is dropped, so an idle pool task wakes to settle it.
    dropped: ::embassy_sync::signal::Signal<::embassy_sync::blocking_mutex::raw::NoopRawMutex, ()>,
}

/// One pool socket and what it is being used for.
struct Slot {
    /// `None` while leased, or while a settle pass has it out to drain or reset it.
    socket: Option<::embassy_net::tcp::TcpSocket<'static>>,
    usage: SlotUsage,
}

#[derive(Clone, Copy)]
enum SlotUsage {
    Idle,
    Leased,
    /// The stream was dropped at `since_ms` and the connection hasn't finished closing.
    Closing {
        since_ms: u64,
    },
    /// The stream was dropped with `abort_on_drop` set; its RST hasn't been confirmed sent.
    Aborting,
}

/// A socket out of its slot for a settle step, put back if the future holding it is dropped.
///
/// Dropping a `TcpSocket` removes it from the stack, which the pool exists to prevent, and a
/// dial can be cancelled at any await inside `lease`. Without this, a cancel inside `drain` or
/// `send_rst` would drop the socket and leave its slot closing with no socket for good.
struct TakenSocket<'a> {
    pool: &'a EmbassySocketPool,
    index: usize,
    socket: Option<::embassy_net::tcp::TcpSocket<'static>>,
    /// The slot's usage when the guard restores the socket on drop; `None` leaves it as it is.
    usage_on_drop: Option<SlotUsage>,
}

impl<'a> TakenSocket<'a> {
    /// Takes slot `index`'s socket, or returns `None` if the slot has none.
    fn take(
        pool: &'a EmbassySocketPool,
        index: usize,
        usage_on_drop: Option<SlotUsage>,
    ) -> Option<Self> {
        let socket = pool.slots.borrow_mut()[index].socket.take()?;
        Some(Self {
            pool,
            index,
            socket: Some(socket),
            usage_on_drop,
        })
    }

    /// The held socket.
    fn socket(&mut self) -> &mut ::embassy_net::tcp::TcpSocket<'static> {
        // `socket` is `Some` from `take` until `put_back` consumes `self` or `drop` runs.
        self.socket.as_mut().expect("socket held until put back")
    }

    /// Returns the socket to its slot, setting `usage` if given, and defuses the guard.
    fn put_back(mut self, usage: Option<SlotUsage>) {
        self.restore(usage);
    }

    fn restore(&mut self, usage: Option<SlotUsage>) {
        if let Some(socket) = self.socket.take() {
            let mut slots = self.pool.slots.borrow_mut();
            slots[self.index].socket = Some(socket);
            if let Some(usage) = usage {
                slots[self.index].usage = usage;
            }
        }
    }
}

impl Drop for TakenSocket<'_> {
    fn drop(&mut self) {
        self.restore(self.usage_on_drop);
    }
}

impl Slot {
    fn view(&self) -> SlotView {
        match (self.usage, self.socket.is_some()) {
            (SlotUsage::Idle, true) => SlotView::Idle,
            (SlotUsage::Closing { .. } | SlotUsage::Aborting, _) => SlotView::Closing,
            _ => SlotView::Leased,
        }
    }
}

impl EmbassySocketPool {
    /// Creates one socket per buffer pair in `bufs`, registered on `stack` for good.
    ///
    /// The pool is leaked: dropping a socket would lose any FIN it still has to send, and
    /// `bufs` could never be borrowed again.
    pub fn new<const N: usize, const TX_SZ: usize, const RX_SZ: usize>(
        stack: ::embassy_net::Stack<'static>,
        bufs: &'static mut EmbassySocketBuffers<N, TX_SZ, RX_SZ>,
    ) -> &'static Self {
        let slots = bufs
            .bufs
            .iter_mut()
            .map(|(tx, rx)| Slot {
                socket: Some(::embassy_net::tcp::TcpSocket::new(stack, rx, tx)),
                usage: SlotUsage::Idle,
            })
            .collect();
        Box::leak(Box::new(Self {
            slots: core::cell::RefCell::new(slots),
            dropped: ::embassy_sync::signal::Signal::new(),
        }))
    }

    /// Settles closing connections for as long as the program runs; spawn it as a task.
    ///
    /// Sleeps while nothing is closing, and wakes when a stream is dropped.
    pub async fn run(&self) -> ! {
        loop {
            if self.settle_pass().await {
                ::embassy_time::Timer::after_millis(SETTLE_POLL_MS).await;
            } else {
                self.dropped.wait().await;
            }
        }
    }

    /// Applies [`settle`] to every closing socket and returns whether any is still closing.
    async fn settle_pass(&self) -> bool {
        let now_ms = ::embassy_time::Instant::now().as_millis();
        let mut still_closing = false;
        let count = self.slots.borrow().len();
        for i in 0..count {
            let action = {
                let slots = self.slots.borrow();
                match (slots[i].usage, slots[i].socket.as_ref()) {
                    (SlotUsage::Closing { since_ms }, Some(socket)) => {
                        Some((settle(socket.state(), since_ms, now_ms), since_ms))
                    }
                    (SlotUsage::Aborting, Some(_)) => None,
                    // Out of its slot for the other settler (the task or a dial) to drain or reset.
                    (SlotUsage::Closing { .. } | SlotUsage::Aborting, None) => {
                        still_closing = true;
                        continue;
                    }
                    _ => continue,
                }
            };
            let Some(action) = action else {
                // Asked for by `abort_on_drop`: no drain, and no waiting on the printer.
                self.send_rst(i).await;
                log::trace!("embassy socket {i} aborted with an RST");
                continue;
            };
            match action {
                (SettleAction::Idle, since_ms) => {
                    self.slots.borrow_mut()[i].usage = SlotUsage::Idle;
                    log::trace!(
                        "embassy socket {i} closed {} ms after its stream was dropped",
                        now_ms.saturating_sub(since_ms)
                    );
                }
                (SettleAction::Drain, _) => {
                    self.drain(i).await;
                    still_closing = true;
                }
                (SettleAction::Reset, _) => self.reset(i).await,
            }
        }
        still_closing
    }

    /// Discards whatever socket `i` has received, without waiting for more.
    async fn drain(&self, i: usize) {
        let Some(mut taken) = TakenSocket::take(self, i, None) else {
            return;
        };
        // `read_with` resolves at once while `can_recv` holds, so this never waits on the peer.
        // The socket is out of its slot all the same, so no `RefCell` borrow spans the `.await`.
        // If the dial running this is cancelled at the await, `taken` puts the socket back with
        // its usage untouched, so the next settle pass picks it up again.
        let mut drained = 0usize;
        while taken.socket().can_recv() {
            match taken.socket().read_with(|buf| (buf.len(), buf.len())).await {
                Ok(n) if n > 0 => drained += n,
                _ => break,
            }
        }
        taken.put_back(None);
        if drained > 0 {
            log::trace!("embassy socket {i} discarded {drained} B received while closing");
        }
    }

    /// Ends socket `i`'s connection with an RST, once it has outlived [`DRAIN_BOUND_MS`].
    async fn reset(&self, i: usize) {
        if let Some(socket) = self.slots.borrow()[i].socket.as_ref() {
            log::warn!(
                "embassy socket {i} still {:?} {DRAIN_BOUND_MS} ms after its stream was dropped; sending RST",
                socket.state()
            );
        }
        self.send_rst(i).await;
    }

    /// Sends socket `i` an RST, waits a bounded time for it to leave, and marks the slot idle.
    async fn send_rst(&self, i: usize) {
        // A dial cancelled at the flush leaves the RST queued but unconfirmed, so `taken` puts
        // the socket back as `Aborting` and the next settle pass flushes it before reuse.
        let Some(mut taken) = TakenSocket::take(self, i, Some(SlotUsage::Aborting)) else {
            return;
        };
        taken.socket().abort();
        // `abort()` only queues the RST; `flush()` waits for the stack to send it.
        let flushed = ::embassy_time::with_timeout(
            ::embassy_time::Duration::from_millis(RST_FLUSH_BOUND_MS),
            taken.socket().flush(),
        )
        .await;
        if flushed.is_err() {
            log::warn!("embassy socket {i}: RST not confirmed sent within {RST_FLUSH_BOUND_MS} ms");
        }
        taken.put_back(Some(SlotUsage::Idle));
    }

    /// Takes a free socket, first waiting for every closing connection of the pool to settle.
    async fn lease(&self) -> Result<(usize, ::embassy_net::tcp::TcpSocket<'static>), SocketError> {
        let started = ::embassy_time::Instant::now();
        loop {
            self.settle_pass().await;
            {
                let mut slots = self.slots.borrow_mut();
                let views: Vec<SlotView> = slots.iter().map(Slot::view).collect();
                match choose_slot(&views) {
                    Choice::Reuse(i) => {
                        if let Some(socket) = slots[i].socket.take() {
                            slots[i].usage = SlotUsage::Leased;
                            log::trace!(
                                "embassy socket {i} leased after {} ms",
                                started.elapsed().as_millis()
                            );
                            return Ok((i, socket));
                        }
                    }
                    Choice::Exhausted => return Err(SocketError::ResourceExhausted),
                    Choice::Wait => {}
                }
            }
            ::embassy_time::Timer::after_millis(SETTLE_POLL_MS).await;
        }
    }

    /// Ends a dropped stream's connection with a FIN and puts its socket back as closing.
    fn give_back(&self, i: usize, mut socket: ::embassy_net::tcp::TcpSocket<'static>) {
        socket.close();
        let since_ms = ::embassy_time::Instant::now().as_millis();
        {
            let mut slots = self.slots.borrow_mut();
            slots[i].socket = Some(socket);
            slots[i].usage = SlotUsage::Closing { since_ms };
        }
        self.dropped.signal(());
    }

    /// Ends a dropped stream's connection with an RST and puts its socket back as aborting.
    ///
    /// `abort()` only queues the RST; the settle pass flushes it before the socket is reused,
    /// as embassy-net's `TcpSocket::abort` asks.
    fn give_back_aborted(&self, i: usize, mut socket: ::embassy_net::tcp::TcpSocket<'static>) {
        socket.abort();
        {
            let mut slots = self.slots.borrow_mut();
            slots[i].socket = Some(socket);
            slots[i].usage = SlotUsage::Aborting;
        }
        self.dropped.signal(());
    }
}

/// A raw TCP connection from [`EmbassyRawStreamFactory`], on a socket borrowed from an [`EmbassySocketPool`].
///
/// Dropping it ends the connection with a FIN and returns the socket to the pool, which keeps it
/// registered until the printer has closed its side too (see [`EmbassySocketPool`]). After
/// [`EmbassyRawStreamFactory`]'s `abort_on_drop`, dropping it sends an RST instead.
pub struct EmbassyTcpStream {
    pool: &'static EmbassySocketPool,
    slot: usize,
    /// `Some` until `Drop` hands it back.
    socket: Option<::embassy_net::tcp::TcpSocket<'static>>,
    /// Set by `abort_on_drop`: end with an RST rather than a FIN.
    abort: bool,
}

impl EmbassyTcpStream {
    fn socket(
        &mut self,
    ) -> Result<&mut ::embassy_net::tcp::TcpSocket<'static>, ::embassy_net::tcp::Error> {
        // Unreachable: only `Drop` takes the socket.
        self.socket
            .as_mut()
            .ok_or(::embassy_net::tcp::Error::ConnectionReset)
    }
}

impl Drop for EmbassyTcpStream {
    fn drop(&mut self) {
        if let Some(socket) = self.socket.take() {
            if self.abort {
                self.pool.give_back_aborted(self.slot, socket);
            } else {
                self.pool.give_back(self.slot, socket);
            }
        }
    }
}

impl embedded_io_async::ErrorType for EmbassyTcpStream {
    type Error = ::embassy_net::tcp::Error;
}

impl embedded_io_async::Read for EmbassyTcpStream {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        self.socket()?.read(buf).await
    }
}

impl embedded_io_async::Write for EmbassyTcpStream {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        self.socket()?.write(buf).await
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        self.socket()?.flush().await
    }
}

/// Raw (pre-TLS) connection factory for the Embassy network stack, dialing on an [`EmbassySocketPool`].
///
/// `Copy`, so one pool can back the factories for every channel. See [`EmbassySocketPool`] for
/// setup, sizing, and how a dropped connection is ended.
///
/// **IPv4 literals only.** `dial` rejects a hostname or an IPv6 address with
/// [`SocketError::InvalidInput`]: this crate doesn't enable embassy-net's IPv6 stack or a DNS
/// resolver, and Bambu printers are addressed by IPv4 in practice.
#[derive(Clone, Copy)]
pub struct EmbassyRawStreamFactory {
    pool: &'static EmbassySocketPool,
}

impl EmbassyRawStreamFactory {
    /// Creates a factory that dials on `pool`'s sockets.
    pub fn new(pool: &'static EmbassySocketPool) -> Self {
        Self { pool }
    }
}

impl RawStreamFactory<EmbassyTcpStream> for EmbassyRawStreamFactory {
    async fn dial(&self, host: &str, port: u16) -> Result<EmbassyTcpStream, SocketError> {
        use ::embassy_net::tcp::ConnectError;

        // IPv4-only is deliberate, not a missing case: `host` here is always
        // `FtpsClient`'s printer IP, which traces back to either a caller-supplied
        // literal IP or SSDP discovery (`discovery/parser.rs::parse_location`), which only
        // ever extracts a dotted-decimal IPv4 address from the LOCATION header — Bambu
        // printers don't advertise IPv6 or hostnames. `embassy-net`'s IPv6 stack
        // (`proto-ipv6`) also isn't enabled in this crate's `Cargo.toml`, so a hostname or
        // IPv6 literal here is a genuine caller error, not an unsupported-but-valid input.
        let ip: core::net::Ipv4Addr = host.parse().map_err(|_| SocketError::InvalidInput)?;

        let (slot, mut socket) = self.pool.lease().await?;
        // Every socket-creating backend disables Nagle; see `src/io/CLAUDE.md`.
        socket.set_nagle_enabled(false);
        // Wrapped before connecting, so a cancelled dial still hands the socket back.
        let mut stream = EmbassyTcpStream {
            pool: self.pool,
            slot,
            socket: Some(socket),
            abort: false,
        };
        let connected = match stream.socket.as_mut() {
            Some(socket) => socket.connect(core::net::SocketAddrV4::new(ip, port)).await,
            None => Err(ConnectError::InvalidState),
        };
        connected.map_err(|e| match e {
            // An RST in answer to our SYN.
            ConnectError::ConnectionReset => SocketError::ConnectionRefused,
            ConnectError::TimedOut => SocketError::TimedOut,
            ConnectError::NoRoute => {
                SocketError::Other("embassy TCP connect: no route to host".into())
            }
            // Unreachable: the pool leases only sockets in `Closed` or `TimeWait`.
            ConnectError::InvalidState => {
                log::warn!("embassy socket {slot} leased while still open");
                SocketError::Other("embassy TCP connect: socket not closed".into())
            }
        })?;
        Ok(stream)
    }

    fn abort_on_drop(&self, stream: &mut EmbassyTcpStream) {
        stream.abort = true;
    }
}
/// How long a dropped connection may take to close before its socket is reset.
///
/// A socket counts as closed once the printer has sent its own FIN, which on a P1S took
/// 2–609 ms after ours on every port bambino uses, and 1610 ms once. Until then the printer's
/// application may still be reading what we sent, and an RST would make its TCP stack discard
/// that data (the end of an uploaded file, say). Past this bound the printer is not reading, so
/// an RST has nothing left to destroy. Not enforced with `TcpSocket::set_timeout`: on smoltcp
/// 0.13.1, `close()` doesn't restart the timeout clock, so an idle connection would get an RST
/// in place of its FIN.
pub(crate) const DRAIN_BOUND_MS: u64 = 10_000;

/// What the socket pool does next with a socket whose connection is closing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettleAction {
    /// The printer has closed its side too, so the socket can be dialed again.
    Idle,
    /// Still closing: read and discard whatever the printer sends, so a printer that was
    /// mid-transfer can finish and close instead of stalling on a full receive window.
    Drain,
    /// Still closing at [`DRAIN_BOUND_MS`]: end it with an RST.
    Reset,
}

/// Decides what to do with a closing socket in `state` whose stream was dropped at `since_ms`.
///
/// Only `Closed` and `TimeWait` are settled. `FinWait2` is not: the printer's TCP stack has
/// acked our FIN, but until the printer sends its own, its application may not have read
/// everything we sent. `TimeWait` is local only; the printer has already closed, so `connect()`
/// may reuse the socket (smoltcp rejects only `is_open()`, which is false there). A socket that
/// settles exactly at the bound is `Idle`, not reset.
pub(crate) fn settle(state: ::embassy_net::tcp::State, since_ms: u64, now_ms: u64) -> SettleAction {
    use ::embassy_net::tcp::State;
    if matches!(state, State::Closed | State::TimeWait) {
        SettleAction::Idle
    } else if now_ms.saturating_sub(since_ms) >= DRAIN_BOUND_MS {
        SettleAction::Reset
    } else {
        SettleAction::Drain
    }
}

/// What the socket pool knows about one slot when `dial` picks a socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotView {
    /// Held by a live stream.
    Leased,
    /// Free: never used, or its last connection has fully closed.
    Idle,
    /// Its stream was dropped and the connection hasn't finished closing (see [`settle`]).
    Closing,
}

/// The slot `dial` takes, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Dial on this slot's socket.
    Reuse(usize),
    /// A previous connection is still closing; settle it and check again.
    Wait,
    /// Every slot is held by a live stream.
    Exhausted,
}

/// Picks the slot for a new connection, after closing slots have been settled.
///
/// Any closing slot means [`Choice::Wait`], even with an idle one free, so the printer never
/// holds an old connection of ours alongside a new one. [`settle`] resets a closing socket at
/// [`DRAIN_BOUND_MS`], so the wait ends. Only when every slot is held by a live stream does
/// the dial fail at once: freeing one is the consumer's call, not the pool's.
pub(crate) fn choose_slot(slots: &[SlotView]) -> Choice {
    if slots.contains(&SlotView::Closing) {
        Choice::Wait
    } else {
        slots
            .iter()
            .position(|s| *s == SlotView::Idle)
            .map_or(Choice::Exhausted, Choice::Reuse)
    }
}

#[cfg(test)]
mod timer_tests {
    use super::{EmbassyTimer, TimerProvider};
    use core::future::Future;
    use core::task::{Context, Waker};

    /// A "wait forever" sleep is scheduled rather than overflowing the clock, which panicked (#883).
    #[test]
    fn longest_sleep_is_pending() {
        let mut sleep = core::pin::pin!(EmbassyTimer.sleep(core::time::Duration::MAX));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
    }
}

#[cfg(all(test, feature = "embassy"))]
mod pool_policy_tests {
    use super::{Choice, DRAIN_BOUND_MS, SettleAction, SlotView, choose_slot, settle};
    use ::embassy_net::tcp::State;

    const SINCE: u64 = 1_000;

    /// Every state a socket can be in after `close()`, other than the two settled ones.
    const STILL_CLOSING: [State; 9] = [
        State::Listen,
        State::SynSent,
        State::SynReceived,
        State::Established,
        State::FinWait1,
        State::FinWait2,
        State::CloseWait,
        State::Closing,
        State::LastAck,
    ];

    /// `Closed` and `TimeWait` are idle at any age; every other state drains before
    /// `DRAIN_BOUND_MS` and resets from it; a clock reading before the drop time drains.
    #[test]
    fn settle_by_state_and_age() {
        let rows: [(&str, &[State], &[u64], SettleAction); 4] = [
            (
                "closed and time-wait are idle at any age",
                &[State::Closed, State::TimeWait],
                &[
                    SINCE,
                    SINCE + 1,
                    SINCE + DRAIN_BOUND_MS,
                    SINCE + 10 * DRAIN_BOUND_MS,
                ],
                SettleAction::Idle,
            ),
            (
                "every other state drains before the bound",
                &STILL_CLOSING,
                &[SINCE, SINCE + DRAIN_BOUND_MS - 1],
                SettleAction::Drain,
            ),
            (
                "every other state resets from the bound",
                &STILL_CLOSING,
                &[SINCE + DRAIN_BOUND_MS, SINCE + DRAIN_BOUND_MS + 1],
                SettleAction::Reset,
            ),
            (
                "clock before drop time drains",
                &[State::FinWait1],
                &[SINCE - 1],
                SettleAction::Drain,
            ),
        ];
        for (label, states, nows, expected) in rows {
            for &state in states {
                for &now in nows {
                    assert_eq!(
                        settle(state, SINCE, now),
                        expected,
                        "{label}: {state:?} at {now}"
                    );
                }
            }
        }
    }

    #[test]
    fn choose_slot_by_pool_state() {
        let rows: [(&str, &[SlotView], Choice); 5] = [
            (
                "reuses first idle slot",
                &[SlotView::Leased, SlotView::Idle, SlotView::Idle],
                Choice::Reuse(1),
            ),
            (
                "waits behind a closing slot even with one idle",
                &[SlotView::Idle, SlotView::Closing, SlotView::Leased],
                Choice::Wait,
            ),
            (
                "waits when the only free slot is closing",
                &[SlotView::Leased, SlotView::Closing],
                Choice::Wait,
            ),
            (
                "exhausted when every slot is leased",
                &[SlotView::Leased, SlotView::Leased],
                Choice::Exhausted,
            ),
            ("empty pool is exhausted", &[], Choice::Exhausted),
        ];
        for (label, slots, expected) in rows {
            assert_eq!(choose_slot(slots), expected, "{label}");
        }
    }
}
