//! # Tokio Host Runtime Implementation
//!
//! Provides the concrete bindings of the abstract IO, Secure TLS transport,
//! and Timer interfaces for standard operating systems using the Tokio runtime
//! and the Rustls TLS stack.

use crate::io::{
    AsyncUdpSocket, BindableUdpSocket, CertificateFailure, RawStreamFactory, SocketError,
    StdIoError, TimerError, TimerProvider, TlsConnector, TlsVersion, TlsVersions,
};
use core::net::SocketAddr;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use std::sync::Arc;

/// The `rustls` this crate builds against, so a consumer assembling a `ClientConfig` by hand uses
/// a version-matched copy instead of depending on `rustls` directly.
pub use tokio_rustls::rustls;

pub(crate) const UDP_RECV_TIMEOUT_MS: u64 = 100;

/// Timer implementation utilizing Tokio's non-blocking system clock registry.
pub struct TokioTimer {
    epoch: std::time::Instant,
}

impl TokioTimer {
    /// Creates a timer, capturing the current instant as its monotonic epoch.
    pub fn new() -> Self {
        Self {
            epoch: std::time::Instant::now(),
        }
    }
}

impl Default for TokioTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl TimerProvider for TokioTimer {
    async fn sleep(&self, duration: core::time::Duration) -> Result<(), TimerError> {
        ::tokio::time::sleep(duration).await;
        Ok(())
    }

    fn now_millis(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    fn unix_millis(&self) -> Option<u64> {
        crate::io::std_unix_millis()
    }
}

/// UDP socket interface wrapping a native Tokio UdpSocket.
pub struct TokioUdpSocket {
    inner: ::tokio::net::UdpSocket,
}

impl BindableUdpSocket for TokioUdpSocket {
    async fn bind(addr: SocketAddr) -> Result<Self, SocketError> {
        // We bind a standard library `std::net::UdpSocket` first and configure standard properties
        // before converting it cleanly into an asynchronous Tokio UdpSocket.
        let std_socket = std::net::UdpSocket::bind(addr)?;

        // Broadcast/multicast setup, then non-blocking mode — required before wrapping in the
        // Tokio asynchronous engine (recent Tokio versions, v1.40+, panic immediately on
        // thread-local registration otherwise). See `configure_std_udp_socket`'s doc comment.
        crate::io::configure_std_udp_socket(&std_socket)?;

        // Convert the configured standard socket into an asynchronous Tokio UdpSocket.
        let inner = ::tokio::net::UdpSocket::from_std(std_socket)?;

        Ok(Self { inner })
    }
}

impl AsyncUdpSocket for TokioUdpSocket {
    async fn send_to(&self, buf: &[u8], target: SocketAddr) -> Result<usize, SocketError> {
        Ok(self.inner.send_to(buf, target).await?)
    }

    /// Asynchronously reads an incoming datagram, bounding the wait block with a timeout.
    ///
    /// **Why this is critical:**
    /// By default, `tokio::net::UdpSocket::recv_from` blocks indefinitely if no packet is available.
    /// During sweeps where some network environments drop unicast discovery replies, this blocks
    /// execution threads forever. Wrapping the call in a 100ms timeout enables standard polling
    /// loops to proceed and exit gracefully.
    async fn recv_from(&self, buf: &mut [u8]) -> Result<(usize, SocketAddr), SocketError> {
        match ::tokio::time::timeout(
            core::time::Duration::from_millis(UDP_RECV_TIMEOUT_MS),
            self.inner.recv_from(buf),
        )
        .await
        {
            Ok(Ok((len, addr))) => Ok((len, addr)),
            Ok(Err(e)) if is_per_datagram_error(&e) => {
                log::debug!("UDP recv_from skipped a datagram: {e}");
                Err(SocketError::TimedOut)
            }
            Ok(Err(e)) => Err(e.into()),
            Err(_) => Err(SocketError::TimedOut),
        }
    }
}

/// Windows `WSAEMSGSIZE` (10040): the datagram was larger than the receive buffer.
#[cfg(windows)]
const WSAEMSGSIZE: i32 = 10040;

/// Reports whether a `recv_from` error concerns one datagram rather than the socket.
///
/// On Windows an ICMP port-unreachable for an earlier send surfaces as `ConnectionReset` on a
/// later `recv_from` of an unconnected UDP socket, and an oversized datagram as `WSAEMSGSIZE`.
/// Neither means the socket is broken, so discovery treats them as "no data yet" and retries.
/// std has no stable `ErrorKind` for message-too-large, hence the raw OS error. This has not
/// been run on Windows.
fn is_per_datagram_error(e: &std::io::Error) -> bool {
    if e.kind() == std::io::ErrorKind::ConnectionReset {
        return true;
    }
    #[cfg(windows)]
    if e.raw_os_error() == Some(WSAEMSGSIZE) {
        return true;
    }
    false
}

/// Maps a failed `tokio_rustls` handshake to a `SocketError`, keeping rustls's certificate
/// verdict instead of flattening it into an opaque IO error (GitHub issue #157).
///
/// `tokio_rustls` surfaces the handshake failure as a `std::io::Error` with the real
/// `rustls::Error` boxed inside it, so the typed verdict is there but only reachable by
/// downcast — without this, `CertificateError::UnknownIssuer` and
/// `CertificateError::NotValidForName` both arrived as `SocketError::Other`, distinguishable
/// only by matching on a display string. Anything that is not a certificate rejection falls
/// through to the existing `std::io::ErrorKind` mapping unchanged.
///
/// `NoCertificatesPresented` is matched alongside `InvalidCertificate` because rustls puts it
/// at the top level of `Error` rather than under `CertificateError` — an easy variant to miss,
/// and the one case where there is no certificate for a caller to capture at all.
fn map_tls_handshake_error(err: std::io::Error) -> SocketError {
    if let Some(rustls_err) = err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        match rustls_err {
            rustls::Error::InvalidCertificate(cert_err) => {
                log::debug!("rustls rejected the peer certificate: {cert_err:?}");
                return SocketError::CertificateInvalid(map_rustls_certificate_error(cert_err));
            }
            rustls::Error::NoCertificatesPresented => {
                log::debug!("rustls reports the peer sent no certificates");
                return SocketError::CertificateInvalid(CertificateFailure::Missing);
            }
            _ => {}
        }
    }

    SocketError::from(err)
}

/// Collapses rustls's certificate errors onto the portable [`CertificateFailure`] set.
///
/// `rustls::CertificateError` is `#[non_exhaustive]` and pairs several variants with a
/// `*Context` twin carrying extra detail; both members of each pair mean the same thing to a
/// caller, so they map together. The wildcard arm covers the rest as `Unspecified` — losing
/// detail, never softening the verdict.
// `UnsupportedSignatureAlgorithm` is deprecated in favor of its `*Context` twin but still
// constructible and still reachable, so it stays matched explicitly — dropping it would send it
// to the `Unspecified` wildcard, silently coarsening a verdict that is available.
#[allow(deprecated)]
fn map_rustls_certificate_error(err: &rustls::CertificateError) -> CertificateFailure {
    use rustls::CertificateError as E;

    match err {
        E::UnknownIssuer => CertificateFailure::UntrustedAnchor,
        E::NotValidForName | E::NotValidForNameContext { .. } => CertificateFailure::NameMismatch,
        E::Expired | E::ExpiredContext { .. } => CertificateFailure::Expired,
        E::NotValidYet | E::NotValidYetContext { .. } => CertificateFailure::NotYetValid,
        E::Revoked => CertificateFailure::Revoked,
        E::UnsupportedSignatureAlgorithm
        | E::UnsupportedSignatureAlgorithmContext { .. }
        | E::UnsupportedSignatureAlgorithmForPublicKeyContext { .. } => {
            CertificateFailure::UnsupportedAlgorithm
        }
        E::InvalidPurpose | E::InvalidPurposeContext { .. } => CertificateFailure::InvalidPurpose,
        E::BadEncoding => CertificateFailure::Malformed,
        E::Other(other) if other.0.downcast_ref::<PinMismatchError>().is_some() => {
            CertificateFailure::PinMismatch
        }
        _ => CertificateFailure::Unspecified,
    }
}

mod cert_verify;
/// Re-exported so a consumer assembling a `rustls::ClientConfig` by hand — rather than through
/// [`build_verified_client_config`] — can name these verifiers. `.claude/rules/
/// tls-identity-sni.md` documents `CnFallbackServerVerifier` at this path, which a private
/// `use` made unreachable.
pub use cert_verify::{
    CnFallbackServerVerifier, NoCertificateVerification, PinMismatchError, PinnedCertVerifier,
};

/// The crypto provider every config and verifier in this backend uses.
///
/// It is aws-lc-rs's provider with only the classical key-exchange groups, offered in the order
/// ring's provider offered them (#771). aws-lc-rs's default leads with `X25519MLKEM768`, which
/// adds a ~1.2 KB key share to the ClientHello. No printer firmware has been tested against
/// that, and Bambu printers aren't known to support post-quantum key exchange.
///
/// Build any `ClientConfig` you assemble by hand on this backend on it, through
/// `rustls::ClientConfig::builder_with_provider(crypto_provider())` with the [`rustls`]
/// re-export. Your connections then offer the printer the same ClientHello as bambino's own,
/// and keep doing so when this provider changes.
pub fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    use rustls::crypto::aws_lc_rs::{self, kx_group};
    Arc::new(rustls::crypto::CryptoProvider {
        kx_groups: vec![kx_group::SECP384R1, kx_group::X25519, kx_group::SECP256R1],
        ..aws_lc_rs::default_provider()
    })
}

/// The shared start of every config builder: [`crypto_provider`], `versions`, custom verifier.
fn dangerous_builder(
    versions: TlsVersions,
) -> rustls::client::danger::DangerousClientConfigBuilder {
    let versions: &[&rustls::SupportedProtocolVersion] = match versions {
        TlsVersions::Default => rustls::DEFAULT_VERSIONS,
        TlsVersions::Tls12Only => &[&rustls::version::TLS12],
    };
    rustls::ClientConfig::builder_with_provider(crypto_provider())
        .with_protocol_versions(versions)
        .expect("the aws-lc-rs provider supports every rustls protocol version")
        .dangerous()
}

/// Builds a `ClientConfig` that accepts any certificate — see [`NoCertificateVerification`].
///
/// [`TlsVersions::Tls12Only`] is required for FTPS on P2S and X2D
/// ([`ModelQuirks::requires_ftps_tls_1_2`](crate::quirks::ModelQuirks::requires_ftps_tls_1_2))
/// [REF-FTPS-CONN].
pub fn build_unsafe_client_config(versions: TlsVersions) -> Arc<rustls::ClientConfig> {
    let config = dangerous_builder(versions)
        .with_custom_certificate_verifier(Arc::new(NoCertificateVerification))
        .with_no_client_auth();
    Arc::new(config)
}

/// Builds a `ClientConfig` that verifies the printer's certificate against provided CA certs.
///
/// Use `rustls_pki_types::pem::PemObject` to load PEM files:
/// ```rust,ignore
/// use rustls_pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
/// let ca = CertificateDer::from_pem_file("ca.pem")?;
/// ```
///
/// `client_auth`: pass `Some((cert_chain, key))` for mutual TLS, `None` for server-only verification.
/// See [`build_unsafe_client_config`] for when `versions` must be [`TlsVersions::Tls12Only`].
pub fn build_verified_client_config(
    ca_certs: impl IntoIterator<Item = CertificateDer<'static>>,
    client_auth: Option<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)>,
    versions: TlsVersions,
) -> Result<Arc<rustls::ClientConfig>, rustls::Error> {
    let verifier = Arc::new(CnFallbackServerVerifier::new(ca_certs)?);
    let builder = dangerous_builder(versions).with_custom_certificate_verifier(verifier);

    let config = match client_auth {
        Some((cert_chain, key)) => builder.with_client_auth_cert(cert_chain, key)?,
        None => builder.with_no_client_auth(),
    };

    Ok(Arc::new(config))
}

/// Builds a `ClientConfig` that trusts exactly `pin`, the printer's DER leaf certificate — see [`PinnedCertVerifier`].
///
/// For a caller that captured the certificate with `TlsConnector::peer_chain_der` and now
/// trusts that certificate alone. No chain, name or date check: a mismatch fails the handshake
/// with `CertificateFailure::PinMismatch`. See [`build_unsafe_client_config`] for when
/// `versions` must be [`TlsVersions::Tls12Only`].
pub fn build_pinned_client_config(
    pin: CertificateDer<'static>,
    versions: TlsVersions,
) -> Arc<rustls::ClientConfig> {
    let config = dangerous_builder(versions)
        .with_custom_certificate_verifier(Arc::new(PinnedCertVerifier::new(pin)))
        .with_no_client_auth();
    Arc::new(config)
}

/// TLS Secure connector wrapping Tokio-Rustls.
///
/// `Clone` shares the underlying `ClientConfig`, so one connector can serve every
/// `PrinterClient` channel that needs the same settings.
#[derive(Clone)]
pub struct TokioTlsConnector {
    connector: tokio_rustls::TlsConnector,
}

impl TokioTlsConnector {
    /// Creates a connector given a pre-configured tokio-rustls connector instance.
    pub fn new(connector: tokio_rustls::TlsConnector) -> Self {
        Self { connector }
    }

    /// A connector that accepts any certificate — see [`build_unsafe_client_config`].
    pub fn unverified(versions: TlsVersions) -> Self {
        build_unsafe_client_config(versions).into()
    }

    /// A connector that verifies the printer against `ca_certs` — see [`build_verified_client_config`].
    pub fn verified(
        ca_certs: impl IntoIterator<Item = CertificateDer<'static>>,
        client_auth: Option<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)>,
        versions: TlsVersions,
    ) -> Result<Self, rustls::Error> {
        build_verified_client_config(ca_certs, client_auth, versions).map(Self::from)
    }

    /// A connector that trusts exactly one certificate — see [`build_pinned_client_config`].
    pub fn pinned(pin: CertificateDer<'static>, versions: TlsVersions) -> Self {
        build_pinned_client_config(pin, versions).into()
    }
}

impl From<Arc<rustls::ClientConfig>> for TokioTlsConnector {
    fn from(config: Arc<rustls::ClientConfig>) -> Self {
        Self::new(tokio_rustls::TlsConnector::from(config))
    }
}

impl TlsConnector<TokioIo<::tokio::net::TcpStream>> for TokioTlsConnector {
    type Stream = TokioIo<tokio_rustls::client::TlsStream<::tokio::net::TcpStream>>;

    async fn connect(
        &self,
        host: &str,
        raw_stream: TokioIo<::tokio::net::TcpStream>,
    ) -> Result<Self::Stream, SocketError> {
        let server_name = ServerName::try_from(host)
            .map_err(|_| SocketError::InvalidInput)?
            .to_owned();

        let tls_stream = self
            .connector
            .connect(server_name, raw_stream.into_inner())
            .await
            .map_err(map_tls_handshake_error)?;

        Ok(TokioIo(tls_stream))
    }

    /// Sends `close_notify` via `AsyncWriteExt::shutdown`, which `tokio-rustls` implements as a
    /// TLS-level shutdown (queue the alert, flush it) rather than a bare socket close.
    ///
    /// Idempotent: rustls only queues the alert once, so a second call just re-flushes an empty
    /// buffer.
    async fn close(&self, stream: &mut Self::Stream) -> Result<(), SocketError> {
        use ::tokio::io::AsyncWriteExt;
        stream.0.shutdown().await.map_err(|e| {
            log::debug!("TLS shutdown failed: {e:?}");
            SocketError::from(e)
        })
    }

    fn negotiated_version(&self, stream: &Self::Stream) -> Option<TlsVersion> {
        match stream.0.get_ref().1.protocol_version()? {
            rustls::ProtocolVersion::TLSv1_2 => Some(TlsVersion::Tls12),
            rustls::ProtocolVersion::TLSv1_3 => Some(TlsVersion::Tls13),
            _ => None,
        }
    }

    /// rustls retains the peer chain on the connection after the handshake, so this is a
    /// straight copy of what the server sent, in wire order (leaf first).
    fn peer_chain_der(&self, stream: &Self::Stream) -> Option<Vec<Vec<u8>>> {
        let chain = stream.0.get_ref().1.peer_certificates()?;
        Some(chain.iter().map(|cert| cert.as_ref().to_vec()).collect())
    }
}

/// An [`FtpsClient`](crate::ftps::FtpsClient) on the tokio backend, as `PrinterClient::ftps()` hands it out with `TokioTimer`.
pub type TokioFtpsClient = crate::ftps::FtpsClient<
    TokioIo<::tokio::net::TcpStream>,
    TokioTlsConnector,
    TokioRawStreamFactory,
    TokioTimer,
>;

/// Raw (pre-TLS) connection factory for the Tokio runtime.
///
/// Creates raw TCP connections wrapped in [`TokioIo`] — used for MQTT's lazy connect and
/// FTPS passive-mode data transfers alike (the Tokio counterpart to
/// [`DummyFactory`](crate::client::dummy::DummyFactory)).
pub struct TokioRawStreamFactory;

impl RawStreamFactory<TokioIo<::tokio::net::TcpStream>> for TokioRawStreamFactory {
    async fn dial(
        &self,
        host: &str,
        port: u16,
    ) -> Result<TokioIo<::tokio::net::TcpStream>, SocketError> {
        let stream = ::tokio::net::TcpStream::connect((host, port))
            .await
            .map_err(SocketError::from)?;

        // Nagle off, for the same reason and with the same non-fatal handling as
        // `EspIdfTcpStream::connect` and embassy's dial — see `EspIdfTcpStream::connect` for the
        // full rationale (GitHub issue #160). Kept in step across backends deliberately: a latency characteristic that
        // holds on the printer but not on the host, or the reverse, makes every cross-platform
        // timing comparison misleading, which is exactly what #160 spent its measurements on.
        if let Err(e) = stream.set_nodelay(true) {
            crate::io::warn_nodelay_failed(&e);
        }

        Ok(TokioIo(stream))
    }

    /// Sets a zero linger, so dropping the stream sends an RST whatever is left unread.
    ///
    /// Reaches only a stream this factory hands out directly (the plaintext data channel):
    /// `TokioTlsConnector` keeps the default `raw_stream_mut`, so under TLS the OS's own RST on a
    /// close with unread data does the job (see `RawStreamFactory::abort_on_drop`).
    fn abort_on_drop(&self, stream: &mut TokioIo<::tokio::net::TcpStream>) {
        if let Err(e) = stream.0.set_zero_linger() {
            log::warn!("TCP set_zero_linger failed; the connection may end with a FIN: {e}");
        }
    }
}

/// Adapter wrapping any Tokio `AsyncRead` and `AsyncWrite` implementation to satisfy `embedded-io-async` bounds.
pub struct TokioIo<T>(T);

impl<T> TokioIo<T> {
    /// Wraps a Tokio stream.
    pub fn new(inner: T) -> Self {
        Self(inner)
    }

    /// Returns the wrapped stream.
    pub fn into_inner(self) -> T {
        self.0
    }

    /// Borrows the wrapped stream.
    pub fn get_ref(&self) -> &T {
        &self.0
    }

    /// Mutably borrows the wrapped stream.
    pub fn get_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T> embedded_io_async::ErrorType for TokioIo<T> {
    type Error = StdIoError;
}

impl<T: ::tokio::io::AsyncRead + Unpin> embedded_io_async::Read for TokioIo<T> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        use ::tokio::io::AsyncReadExt;
        self.0.read(buf).await.map_err(StdIoError::from)
    }
}

impl<T: ::tokio::io::AsyncWrite + Unpin> embedded_io_async::Write for TokioIo<T> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        use ::tokio::io::AsyncWriteExt;
        let n = self.0.write(buf).await.map_err(StdIoError::from)?;
        // `embedded_io_async::Write::write_all` *panics* on `Ok(0)`
        // (`embedded-io-async-0.7.0/src/lib.rs:143`), and the trait forbids impls from
        // returning it for a non-empty buffer. `TokioIo<T>` is generic over any
        // `tokio::io::AsyncWrite`, so nothing here upholds that contract on the caller's
        // behalf — and `write_all` sits on live network paths (MQTT, FTPS, camera). Convert
        // it into the error the caller can actually handle instead of panicking the library.
        if n == 0 && !buf.is_empty() {
            return Err(StdIoError::from(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "underlying AsyncWrite returned Ok(0) for a non-empty buffer",
            )));
        }
        Ok(n)
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        use ::tokio::io::AsyncWriteExt;
        self.0.flush().await.map_err(StdIoError::from)
    }
}

#[cfg(test)]
mod tests;
