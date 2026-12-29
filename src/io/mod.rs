//! # Transport Abstraction Layer
//!
//! Defines the async I/O traits that let the rest of the crate work without knowing
//! which runtime it's running on. The key traits:
//!
//! - [`AsyncIo`] — Read + Write (blanket-implemented for anything satisfying `embedded-io-async`).
//! - [`TlsConnector`] — Wraps a raw stream in TLS (used by tokio/rustls and embassy/mbedtls-rs).
//! - [`RawStreamFactory`] — Dials a fresh raw (pre-TLS) stream to a host:port. Used for MQTT's
//!   lazy connect and FTPS's per-transfer data channel.
//! - [`AsyncUdpSocket`] — UDP send/recv for SSDP discovery.
//! - [`BindableUdpSocket`] — construct-and-bind a new UDP socket by address (std/tokio, ESP-IDF only).
//! - [`TimerProvider`] — Async sleep and monotonic clock for platform-agnostic timeouts.
//!
//! Platform implementations live in the `tokio`, `esp_idf`, and `embassy` submodules
//! (each gated behind its respective feature flag):
//!
//! | Trait | `tokio` | `esp-idf` | `embassy` |
//! |---|---|---|---|
//! | [`AsyncIo`] (raw stream) | `TokioIo<TcpStream>` | `EspIdfTcpStream` | `EmbassyTcpStream` |
//! | [`AsyncIo`] (TLS stream) | `TokioIo<TlsStream<TcpStream>>` | `EspIdfTlsStream` | `EmbassyTlsStream` |
//! | [`TlsConnector`] | `TokioTlsConnector` | `EspIdfTlsConnector` | `EmbassyTlsConnector` |
//! | [`RawStreamFactory`] | `TokioRawStreamFactory` | `EspIdfRawStreamFactory` | `EmbassyRawStreamFactory` (over an `EmbassySocketPool`) |
//! | [`AsyncUdpSocket`] | `TokioUdpSocket` | `EspIdfUdpSocket` | `EmbassyUdpSocket` |
//! | [`BindableUdpSocket`] | `TokioUdpSocket` | `EspIdfUdpSocket` | n/a (see [`BindableUdpSocket`]) |
//! | [`TimerProvider`] | `TokioTimer` | `EspIdfTimer` | `EmbassyTimer` |
//!
//! `TokioIo` bridges Tokio's `AsyncRead`/`AsyncWrite` to `embedded-io-async`.

#[cfg(feature = "tokio")]
pub mod tokio;
#[cfg(feature = "tokio")]
pub use tokio::TokioIo;

#[cfg(feature = "esp-idf")]
pub mod esp_idf;

#[cfg(feature = "embassy")]
pub mod embassy;

use core::future::{Future, poll_fn};
use core::net::SocketAddr;
use core::pin::pin;
use core::task::Poll;

#[cfg(feature = "std")]
use std::borrow::Cow;

#[cfg(all(not(feature = "std"), feature = "alloc"))]
use alloc::borrow::Cow;

#[cfg(all(not(feature = "std"), feature = "alloc"))]
use alloc::vec::Vec;

#[cfg(all(not(feature = "std"), feature = "alloc"))]
use alloc::format;

/// Unified transport-level Socket Errors, agnostic of runtime implementations.
///
/// `Other` carries `Cow<'static, str>` (not `Copy`, hence the enum overall isn't either)
/// rather than a fixed `&'static str` so platform backends can attach dynamic content —
/// e.g. ESP-IDF's error mapping (`src/io/esp_idf.rs::map_esp_tls_connect_error`) formats
/// the actual numeric `EspError` code into the message instead of a fixed compile-time
/// string. Mirrors `Error::ProtocolViolation`'s existing use of the same type for the
/// same reason (dynamic message content in a `no_std`+`alloc`-compatible way).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketError {
    /// Remote socket explicitly refused connection.
    ConnectionRefused,
    /// Connection was terminated by the local or remote software stack.
    ConnectionAborted,
    /// Connection was abruptly terminated by the remote host.
    ConnectionReset,
    /// Socket is in an un-established state.
    NotConnected,
    /// Handshake, read, or write boundaries timed out.
    TimedOut,
    /// Local port or address is already bound by another process.
    AddressInUse,
    /// Bound interface address is no longer valid or accessible.
    AddressNotAvailable,
    /// Supplied connection or routing parameters are malformed.
    InvalidInput,
    /// Peer's certificate was rejected during the TLS handshake, with the reason it failed.
    ///
    /// Separate from `Other` so a consumer can *act* on the distinction — offering
    /// trust-on-first-use certificate capture is only correct for
    /// [`CertificateFailure::UntrustedAnchor`], and prompting on any other cause would be a
    /// security-relevant misfire, not just poor UX. Every backend that can name the cause
    /// populates this; a backend that only knows "the handshake failed" still returns the
    /// error it always did rather than guessing a cause (GitHub issue #157).
    CertificateInvalid(CertificateFailure),
    /// The device ran out of memory, or of a fixed local resource, before the operation could finish.
    ///
    /// A local condition that says nothing about the peer, which may not have been reached: an
    /// ESP-IDF handshake that cannot allocate its trust store fails before sending anything over
    /// TLS. Retrying once memory has been freed may succeed; retrying before that fails the same
    /// way, since each TLS session needs tens of KB. Separate from `Other` so a caller can make
    /// that retry decision without parsing a message.
    ///
    /// Produced from an OS `ENOMEM` (`std::io::ErrorKind::OutOfMemory`) on every std platform,
    /// from an mbedTLS `*_ALLOC_FAILED` code on ESP-IDF and Embassy, and from `ESP_ERR_NO_MEM` on
    /// ESP-IDF, including a timer that `EspIdfTimer::sleep` has to allocate mid-operation
    /// ([`TimerError::ResourceExhausted`], GitHub issue #390). Not every out-of-memory failure
    /// arrives here: a failed Rust heap allocation aborts rather than returning, `ENOBUFS` and
    /// file-descriptor exhaustion are deliberately left as `Other`, and ESP-IDF's hardware-AES
    /// path reports its allocation failure as mbedTLS's generic error, which also stays `Other`
    /// (GitHub issue #385).
    ///
    /// Also produced on Embassy when a dial finds every socket of its `EmbassySocketPool` held by
    /// a live stream. That too is local, says nothing about the printer, and clears once a stream
    /// is dropped.
    ResourceExhausted,
    /// Catch-all variant for atypical OS-specific networking errors.
    Other(Cow<'static, str>),
}

/// Why a peer's certificate was rejected, in terms every backend can express.
///
/// Deliberately coarser than any one backend's native error type: rustls names ~20 distinct
/// certificate errors and mbedTLS reports a bitmask of ~14 flags, but a caller acts on far
/// fewer distinctions than that. What matters is that "the chain reached no trusted anchor"
/// and "the chain verified and the name did not match" never collapse into each other — they
/// are different problems with different remedies.
///
/// `Unspecified` means the backend rejected the certificate for a reason with no portable
/// counterpart here (rustls's `UnhandledCriticalExtension`, mbedTLS's `BADCERT_OTHER`, …). It
/// is a *lack of detail*, never "probably fine" — the handshake failed either way.
///
/// Revocation *status* has no variant: [`Revoked`](Self::Revoked) means a certificate was
/// positively revoked, and nothing here reports "revocation could not be checked". That is
/// deliberate — this crate performs no CRL or OCSP lookup and Bambu certificates carry no CRL
/// distribution points, so a variant for it could never be produced. Add one only alongside a
/// backend that can actually reach that state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateFailure {
    /// Chain terminated at no anchor the caller supplied. The one cause for which offering
    /// to capture and pin the presented certificate is a sensible remedy.
    ///
    /// Broader than "the peer is self-signed": the tokio backend's `CnFallbackServerVerifier`
    /// also reports a chain hop rejected for a *non-CA-capable* intermediate this way (see
    /// `check_ca_capable` in `io/tokio/cert_verify.rs`, which chooses `UnknownIssuer`
    /// deliberately). Trust-on-first-use is unauthenticated at first contact by construction,
    /// so this doesn't weaken it — but don't read this variant as "a benign self-signed
    /// printer certificate".
    UntrustedAnchor,
    /// Chain verified, but no name in the certificate matched the host that was dialed.
    NameMismatch,
    /// A certificate in the chain is past its `notAfter`.
    Expired,
    /// A certificate in the chain is before its `notBefore` — on an embedded target this is
    /// far more often an unset system clock than a genuinely premature certificate.
    NotYetValid,
    /// A certificate in the chain was revoked by its issuer.
    Revoked,
    /// The chain uses a signature algorithm, key type, or key size the backend refuses.
    UnsupportedAlgorithm,
    /// Chain and name are fine, but a certificate is not authorized for this use — key usage,
    /// extended key usage, or Netscape cert type forbids TLS server authentication.
    ///
    /// Explicitly *not* a trust-on-first-use candidate, unlike
    /// [`UntrustedAnchor`](Self::UntrustedAnchor): capturing and pinning the certificate
    /// changes nothing, because it will be rejected for the same reason on every later
    /// connection. Usually the wrong certificate installed, or one mis-issued by a proxy.
    InvalidPurpose,
    /// Peer presented no certificate at all — there is nothing to evaluate, and nothing a
    /// caller could capture or pin.
    Missing,
    /// A certificate could not be parsed at all.
    Malformed,
    /// No trusted anchor matched, but the handshake held fewer anchors than the connector was given.
    ///
    /// Reported *instead of* [`UntrustedAnchor`](Self::UntrustedAnchor), because the anchor that
    /// went missing may be the one this chain needed: the certificate may be one the caller
    /// already trusts. So, unlike `UntrustedAnchor`, this is **not** a trust-on-first-use
    /// candidate. Two causes: memory ran short while the handshake parsed its trust store
    /// (mbedTLS skips an anchor whose PEM decode cannot allocate and carries on), or an anchor
    /// never parses at all, which is also logged at error level when the connector is built.
    /// Retrying may help with the first; the second needs the anchor fixed.
    ///
    /// Only the ESP-IDF backend can see how many anchors a handshake actually held, so only it
    /// produces this (GitHub issue #384).
    IncompleteTrustStore,
    /// A pinned connector's peer presented a leaf certificate that differs from the pinned one.
    ///
    /// Produced only by the pinned connectors (`TokioTlsConnector::pinned`,
    /// `EspIdfTlsConnector::pinned`), which trust exactly one certificate by byte comparison
    /// and check no chain, name or dates (GitHub issue #642). **Not** a trust-on-first-use
    /// candidate, unlike [`UntrustedAnchor`](Self::UntrustedAnchor): the caller already holds a
    /// pin for this printer, so a different certificate means the printer's identity changed (a
    /// replaced certificate, a different device at that address, or an interception). Whether to
    /// re-pin is the caller's decision, and it should not look like first contact.
    PinMismatch,
    /// Rejected for a reason with no portable counterpart above.
    Unspecified,
}

/// mbedTLS `MBEDTLS_X509_BADCERT_*` verification flags, as returned by
/// `mbedtls_ssl_get_verify_result`.
///
/// Redeclared here rather than imported from `esp_idf_svc::sys` or `mbedtls_rs_sys` so one
/// mapping serves both mbedTLS-backed platforms (ESP-IDF and Embassy) and stays unit-testable
/// on the host, where neither `-sys` crate is even built. These are stable public mbedTLS API
/// constants (`x509.h`), not internal values.
#[cfg(any(feature = "esp-idf", feature = "embassy", test))]
pub(crate) mod mbedtls_badcert {
    pub(crate) const EXPIRED: u32 = 0x01;
    pub(crate) const REVOKED: u32 = 0x02;
    pub(crate) const CN_MISMATCH: u32 = 0x04;
    pub(crate) const NOT_TRUSTED: u32 = 0x08;
    pub(crate) const MISSING: u32 = 0x40;
    pub(crate) const SKIP_VERIFY: u32 = 0x80;
    pub(crate) const FUTURE: u32 = 0x200;
    pub(crate) const KEY_USAGE: u32 = 0x800;
    pub(crate) const EXT_KEY_USAGE: u32 = 0x1000;
    pub(crate) const NS_CERT_TYPE: u32 = 0x2000;
    pub(crate) const BAD_MD: u32 = 0x4000;
    pub(crate) const BAD_PK: u32 = 0x8000;
    pub(crate) const BAD_KEY: u32 = 0x10000;
}

/// Reduces an mbedTLS verification bitmask to a single [`CertificateFailure`].
///
/// Returns `None` when the mask carries no verdict, so the caller keeps whatever error it
/// already had rather than being handed an invented certificate cause. Three masks mean that:
/// `0` (verification passed, so the handshake failed for some other reason), `u32::MAX`
/// (mbedTLS's "verification was never performed"), and — less obviously — a mask whose only
/// bit is `BADCERT_SKIP_VERIFY`, which mbedTLS sets when it *deliberately skipped* the check.
/// Reporting that as a rejection would assert a verdict about a check that never ran, the same
/// false statement the other two guards exist to prevent. `SKIP_VERIFY` is masked off rather
/// than short-circuited, so if real flags accompany it those were still measured and are still
/// reported.
///
/// mbedTLS sets *every* flag that applies, so the order below is a precedence, not a match:
/// the most fundamental defect wins, where "fundamental" means how early it makes the
/// certificate unusable regardless of everything else.
///
/// - `Missing` first — nothing was presented, so no other flag can mean anything.
/// - Then the defects no remediation reaches: an unusable key or digest, then a certificate
///   not authorized for this use at all.
/// - Then lifecycle: revoked, expired, not yet valid.
/// - Then `NOT_TRUSTED` above `CN_MISMATCH`. A self-signed proxy presenting the wrong name
///   sets both, and reporting the anchor problem is what lets a caller route it to
///   certificate capture. An *expired* untrusted certificate reports `Expired` for the mirror
///   reason: capturing it would pin something already invalid.
///
/// The full mask is logged at debug so nothing is lost.
#[cfg(any(feature = "esp-idf", feature = "embassy", test))]
pub(crate) fn map_mbedtls_verify_flags(flags: u32) -> Option<CertificateFailure> {
    use mbedtls_badcert as f;

    if flags == 0 || flags == u32::MAX {
        return None;
    }

    log::debug!("mbedTLS certificate verification flags: {flags:#x}");

    let measured = flags & !f::SKIP_VERIFY;
    if measured == 0 {
        log::debug!("mbedTLS skipped certificate verification; reporting no certificate verdict");
        return None;
    }

    let failure = if measured & f::MISSING != 0 {
        CertificateFailure::Missing
    } else if measured & (f::BAD_MD | f::BAD_PK | f::BAD_KEY) != 0 {
        CertificateFailure::UnsupportedAlgorithm
    } else if measured & (f::KEY_USAGE | f::EXT_KEY_USAGE | f::NS_CERT_TYPE) != 0 {
        CertificateFailure::InvalidPurpose
    } else if measured & f::REVOKED != 0 {
        CertificateFailure::Revoked
    } else if measured & f::EXPIRED != 0 {
        CertificateFailure::Expired
    } else if measured & f::FUTURE != 0 {
        CertificateFailure::NotYetValid
    } else if measured & f::NOT_TRUSTED != 0 {
        CertificateFailure::UntrustedAnchor
    } else if measured & f::CN_MISMATCH != 0 {
        CertificateFailure::NameMismatch
    } else {
        CertificateFailure::Unspecified
    };

    Some(failure)
}

/// mbedTLS error codes the mbedTLS-backed platforms classify, in mbedTLS's own negative convention.
///
/// Redeclared for the same reason as [`mbedtls_badcert`]: one table serves ESP-IDF and Embassy
/// and stays testable on the host. Values are mbedTLS 3.6.6's public constants
/// (`net_sockets.h`, `ssl.h`, and each module's header for its `*_ALLOC_FAILED`); the `NET_*`
/// ones are not in esp-idf-sys's bindings at all.
#[cfg(any(feature = "esp-idf", feature = "embassy", test))]
pub(crate) mod mbedtls_err {
    pub(crate) const NET_RECV_FAILED: i32 = -0x004C;
    pub(crate) const NET_SEND_FAILED: i32 = -0x004E;
    pub(crate) const NET_CONN_RESET: i32 = -0x0050;
    pub(crate) const SSL_CONN_EOF: i32 = -0x7280;
    pub(crate) const SSL_PEER_CLOSE_NOTIFY: i32 = -0x7880;

    pub(crate) const MPI_ALLOC_FAILED: i32 = -0x0010;
    pub(crate) const ASN1_ALLOC_FAILED: i32 = -0x006A;
    pub(crate) const PEM_ALLOC_FAILED: i32 = -0x1180;
    pub(crate) const X509_ALLOC_FAILED: i32 = -0x2880;
    pub(crate) const DHM_ALLOC_FAILED: i32 = -0x3400;
    pub(crate) const PK_ALLOC_FAILED: i32 = -0x3F80;
    pub(crate) const ECP_ALLOC_FAILED: i32 = -0x4D80;
    pub(crate) const MD_ALLOC_FAILED: i32 = -0x5180;
    pub(crate) const CIPHER_ALLOC_FAILED: i32 = -0x6180;
    pub(crate) const SSL_ALLOC_FAILED: i32 = -0x7F00;

    /// The allocation-failure codes of the mbedTLS modules a TLS client uses.
    pub(crate) const ALLOC_FAILED: [i32; 10] = [
        MPI_ALLOC_FAILED,
        ASN1_ALLOC_FAILED,
        PEM_ALLOC_FAILED,
        X509_ALLOC_FAILED,
        DHM_ALLOC_FAILED,
        PK_ALLOC_FAILED,
        ECP_ALLOC_FAILED,
        MD_ALLOC_FAILED,
        CIPHER_ALLOC_FAILED,
        SSL_ALLOC_FAILED,
    ];

    /// Bits of an mbedTLS code's magnitude that hold its low-level part (`error.h`: low-level
    /// codes are `0x0001`-`0x007F`, high-level ones are multiples of `0x80` above that).
    pub(crate) const LOW_LEVEL_MASK: i32 = 0x7F;
}

/// Classifies an mbedTLS error code into the `ErrorKind` it describes, if any.
///
/// `code` must be in mbedTLS's own negative convention, as mbedTLS functions return it. A code
/// read from ESP-IDF's `esp_tls` error record is stored negated and must go through
/// [`mbedtls_code_from_esp_tls_record`] first; a positive value never matches (GitHub issue
/// #386).
///
/// A peer's `close_notify` and a bare EOF both mean the peer ended the session. An allocation
/// failure maps to `OutOfMemory`, which [`map_embedded_io_error_kind`] turns into
/// [`SocketError::ResourceExhausted`]. mbedTLS can add a high-level and a low-level code into
/// one (`MBEDTLS_ERROR_ADD`, e.g. an X.509 parse error carrying `ASN1_ALLOC_FAILED`), so the
/// allocation check tests both parts. The connection codes are matched as whole codes, the form
/// mbedTLS's network and SSL layers return them in.
#[cfg(any(feature = "esp-idf", feature = "embassy", test))]
pub(crate) fn mbedtls_error_kind(code: i32) -> Option<embedded_io_async::ErrorKind> {
    use mbedtls_err as e;

    match code {
        e::NET_CONN_RESET | e::SSL_CONN_EOF | e::SSL_PEER_CLOSE_NOTIFY => {
            Some(embedded_io_async::ErrorKind::ConnectionReset)
        }
        e::NET_RECV_FAILED | e::NET_SEND_FAILED => {
            Some(embedded_io_async::ErrorKind::ConnectionAborted)
        }
        _ if is_mbedtls_alloc_failure(code) => Some(embedded_io_async::ErrorKind::OutOfMemory),
        _ => None,
    }
}

/// True if either part of an mbedTLS code (see [`mbedtls_error_kind`]) is an allocation failure.
#[cfg(any(feature = "esp-idf", feature = "embassy", test))]
fn is_mbedtls_alloc_failure(code: i32) -> bool {
    use mbedtls_err as e;

    // `checked_neg` rejects `i32::MIN`, which has no positive counterpart and is no mbedTLS code.
    let Some(magnitude) = code.checked_neg().filter(|m| *m > 0) else {
        return false;
    };
    let low = -(magnitude & e::LOW_LEVEL_MASK);
    let high = -(magnitude & !e::LOW_LEVEL_MASK);
    e::ALLOC_FAILED.contains(&low) || e::ALLOC_FAILED.contains(&high)
}

/// Converts a code read from `esp_tls`'s mbedTLS error record back to mbedTLS's own negative convention.
///
/// ESP-IDF v5.5.5 records every mbedTLS failure negated: each capture in
/// `components/esp-tls/esp_tls_mbedtls.c` is
/// `ESP_INT_EVENT_TRACKER_CAPTURE(tls->error_handle, ESP_TLS_ERR_TYPE_MBEDTLS, -ret)`, so
/// `MBEDTLS_ERR_NET_CONN_RESET` (`-0x0050`) is stored as `0x50`. Only the record is negated:
/// `esp_tls_conn_read`/`write` return mbedTLS's value unchanged. `wrapping_neg` because the
/// record is an arbitrary `int` (GitHub issue #386).
#[cfg(any(feature = "esp-idf", test))]
pub(crate) fn mbedtls_code_from_esp_tls_record(recorded: i32) -> i32 {
    recorded.wrapping_neg()
}

/// Largest read `EspIdfTlsStream` asks `esp_tls` for when a read can return an error code as a byte count.
///
/// ESP-IDF v5.5.5 and v6.0.3's `esp_mbedtls_read` (`components/esp-tls/esp_tls_mbedtls.c`), built
/// with `CONFIG_MBEDTLS_SSL_PROTO_TLS1_3` and `CONFIG_ESP_TLS_CLIENT_SESSION_TICKETS`, returns
/// `ESP_ERR_NO_MEM` (257) or `ESP_ERR_MBEDTLS_SSL_HANDSHAKE_FAILED` (32794) when saving a TLS 1.3
/// session ticket fails. Both are positive, and esp-idf-svc 0.53.0's `EspTls::read` passes any
/// non-negative return through as a byte count. Asking for at most 256 bytes makes either code a
/// count above the request, which [`esp_tls_read_count`] rejects. ESP-IDF v5.5.6 and v6.1.1 are
/// the first releases that return `-1` instead; v6.0.3, the newest v6.0 release as of 2026-12-24,
/// and v6.1 don't. The cap can go once the oldest supported ESP-IDF release has the fix (GitHub
/// issue #387).
#[cfg(any(feature = "esp-idf", test))]
pub(crate) const ESP_TLS_READ_CAP: usize = 256;

/// `ESP_ERR_NO_MEM`, the smaller of the two codes [`ESP_TLS_READ_CAP`] exists for.
#[cfg(any(feature = "esp-idf", test))]
const ESP_ERR_NO_MEM_AS_COUNT: usize = 0x101;

#[cfg(any(feature = "esp-idf", test))]
const _: () = assert!(ESP_TLS_READ_CAP < ESP_ERR_NO_MEM_AS_COUNT);

/// Picks the read cap for an `esp_tls` session: [`ESP_TLS_READ_CAP`] where the ticket bug is reachable, otherwise none.
///
/// `reachable` is whether the build enables both Kconfig options the bug needs. The ticket code
/// only runs on a TLS 1.3 session, so a session known to be TLS 1.2 is left uncapped; an unknown
/// version is capped, since the cap costs read calls but a missed code costs data.
#[cfg(any(feature = "esp-idf", test))]
pub(crate) fn esp_tls_read_cap(reachable: bool, version: Option<TlsVersion>) -> usize {
    if reachable && version != Some(TlsVersion::Tls12) {
        ESP_TLS_READ_CAP
    } else {
        usize::MAX
    }
}

/// Checks a count `EspTls::read` reported against the `requested` length, rejecting one no read could return.
///
/// A count above the request is an `esp_tls` error code, not data (see [`ESP_TLS_READ_CAP`]):
/// `ESP_ERR_NO_MEM` maps to `OutOfMemory`, which [`map_embedded_io_error_kind`] turns into
/// [`SocketError::ResourceExhausted`], and anything else to `Other`.
#[cfg(any(feature = "esp-idf", test))]
pub(crate) fn esp_tls_read_count(
    n: usize,
    requested: usize,
) -> Result<usize, embedded_io_async::ErrorKind> {
    if n <= requested {
        return Ok(n);
    }
    log::warn!(
        "esp_tls read returned {n} for a {requested}-byte read; treating it as an error code"
    );
    if n == ESP_ERR_NO_MEM_AS_COUNT {
        Err(embedded_io_async::ErrorKind::OutOfMemory)
    } else {
        Err(embedded_io_async::ErrorKind::Other)
    }
}

/// Replaces an `UntrustedAnchor` verdict with `IncompleteTrustStore` when the handshake held fewer anchors than the connector was given.
///
/// `loaded` is how many anchors the failed handshake's trust store actually held; `expected`
/// is how many the caller supplied. Only `UntrustedAnchor` depends on which anchors were
/// present, so every other verdict passes through unchanged. The comparison is against what
/// the caller supplied, not against the construction-time parse: that parse can itself run
/// short, and matching it would still let a genuine certificate read as untrusted
/// (GitHub issue #384).
#[cfg(any(feature = "esp-idf", test))]
pub(crate) fn account_for_trust_store(
    failure: CertificateFailure,
    loaded: usize,
    expected: usize,
) -> CertificateFailure {
    if failure == CertificateFailure::UntrustedAnchor && loaded < expected {
        log::warn!(
            "TLS trust store held {loaded} of {expected} anchor(s) during this handshake; \
             reporting IncompleteTrustStore rather than UntrustedAnchor"
        );
        return CertificateFailure::IncompleteTrustStore;
    }
    failure
}

/// Checks a completed handshake's peer chain against a pinned leaf certificate, failing closed when the chain is unavailable.
///
/// `chain` is what `TlsConnector::peer_chain_der` returned, leaf first. `None` means the
/// platform could not report the chain (on ESP-IDF, `CONFIG_MBEDTLS_SSL_KEEP_PEER_CERTIFICATE`
/// is off), so the pin cannot be checked and the connection is refused rather than let through.
/// An empty chain is `Missing`. Only the leaf is compared: the pin is the identity, so the
/// rest of the chain carries no weight (GitHub issue #642).
#[cfg(any(feature = "esp-idf", test))]
pub(crate) fn check_pinned_leaf<C: AsRef<[u8]>>(
    chain: Option<&[C]>,
    pin: &[u8],
) -> Result<(), SocketError> {
    let Some(chain) = chain else {
        return Err(SocketError::Other(
            "pinned connector cannot read the peer certificate, so the pin cannot be checked \
             (is CONFIG_MBEDTLS_SSL_KEEP_PEER_CERTIFICATE enabled?)"
                .into(),
        ));
    };
    match chain.first() {
        None => Err(SocketError::CertificateInvalid(CertificateFailure::Missing)),
        Some(leaf) if leaf.as_ref() == pin => Ok(()),
        Some(_) => Err(SocketError::CertificateInvalid(
            CertificateFailure::PinMismatch,
        )),
    }
}

/// Maps a `std::io::Error` to a `SocketError` through the same two tables every backend shares.
///
/// [`map_io_error_kind`] then [`map_embedded_io_error_kind`], so a std backend and a no_std one
/// classify the same kind identically; there is no third table to keep in step (#298, #523).
// Gated on the backends that call these helpers, not bare `std`: `embassy,std` without either
// (`make test-embassy-host`) is a real build, and there they would be dead code.
#[cfg(any(feature = "tokio", feature = "esp-idf"))]
pub(crate) fn map_std_io_error(err: std::io::Error) -> SocketError {
    log::debug!("I/O error: {err}");
    map_embedded_io_error_kind(map_io_error_kind(err.kind()))
}

#[cfg(any(feature = "tokio", feature = "esp-idf"))]
impl From<std::io::Error> for SocketError {
    fn from(err: std::io::Error) -> Self {
        map_std_io_error(err)
    }
}

/// Milliseconds since the Unix epoch from `std::time::SystemTime`, for the std backends' `TimerProvider::unix_millis`.
#[cfg(any(feature = "tokio", feature = "esp-idf"))]
pub(crate) fn std_unix_millis() -> Option<u64> {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    u64::try_from(since_epoch.as_millis()).ok()
}

/// Logs that disabling Nagle on a fresh TCP socket failed; every backend's dial calls this so the message and level stay identical.
///
/// Non-fatal: the socket still works, only with higher latency (see `src/io/CLAUDE.md`, #160).
#[cfg(any(feature = "tokio", feature = "esp-idf"))]
pub(crate) fn warn_nodelay_failed(err: &std::io::Error) {
    log::warn!("could not disable Nagle on the TCP socket, latency may suffer: {err}");
}

/// A `std::io::Error` as an `embedded_io_async::Error`, for the std backends' streams (`TokioIo`, `EspIdfTcpStream`).
///
/// `embedded-io-async` has no impl for `std::io::Error` itself, only for types that opt in.
#[cfg(any(feature = "tokio", feature = "esp-idf"))]
#[derive(Debug)]
pub struct StdIoError(std::io::Error);

#[cfg(any(feature = "tokio", feature = "esp-idf"))]
impl StdIoError {
    /// Returns the wrapped error.
    pub fn into_inner(self) -> std::io::Error {
        self.0
    }

    /// Borrows the wrapped error.
    pub fn get_ref(&self) -> &std::io::Error {
        &self.0
    }
}

#[cfg(any(feature = "tokio", feature = "esp-idf"))]
impl From<std::io::Error> for StdIoError {
    fn from(err: std::io::Error) -> Self {
        Self(err)
    }
}

#[cfg(any(feature = "tokio", feature = "esp-idf"))]
impl core::fmt::Display for StdIoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(any(feature = "tokio", feature = "esp-idf"))]
impl core::error::Error for StdIoError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[cfg(any(feature = "tokio", feature = "esp-idf"))]
impl embedded_io_async::Error for StdIoError {
    fn kind(&self) -> embedded_io_async::ErrorKind {
        map_io_error_kind(self.0.kind())
    }
}

/// The error kind a failed `TimerProvider::sleep` surfaces as inside an I/O operation: `OutOfMemory` for an out-of-memory timer, else `Other`.
impl From<TimerError> for embedded_io_async::ErrorKind {
    fn from(err: TimerError) -> Self {
        match err {
            TimerError::ResourceExhausted => Self::OutOfMemory,
            TimerError::Other(_) => Self::Other,
        }
    }
}

/// Configures a `std::net::UdpSocket` for SSDP discovery: enables broadcast, joins the standard Bambu multicast group (239.255.255.250) — on macOS and Windows, local firewalls and kernel routing stacks frequently drop incoming UDP replies from SSDP targets on ephemeral ports unless the receiving socket has registered a multicast group membership first — and puts the socket into non-blocking mode.
/// Shared by every std-based platform backend that binds its own UDP socket
/// (`TokioUdpSocket::bind`, `EspIdfUdpSocket::bind`); `set_broadcast`/`join_multicast_v4` failures
/// are logged and otherwise ignored (best-effort, not fatal to discovery), while a
/// `set_nonblocking` failure is returned since every caller requires it (Tokio panics on
/// thread-local registration otherwise; ESP-IDF's recv pacing assumes it).
#[cfg(any(feature = "tokio", feature = "esp-idf"))]
pub(crate) fn configure_std_udp_socket(socket: &std::net::UdpSocket) -> Result<(), SocketError> {
    if let Err(e) = socket.set_broadcast(true) {
        log::debug!("configure_std_udp_socket: set_broadcast failed: {e}");
    }
    let multiaddr = std::net::Ipv4Addr::new(239, 255, 255, 250);
    let interface = std::net::Ipv4Addr::new(0, 0, 0, 0);
    if let Err(e) = socket.join_multicast_v4(&multiaddr, &interface) {
        log::debug!("configure_std_udp_socket: join_multicast_v4 failed: {e}");
    }
    socket.set_nonblocking(true).map_err(SocketError::from)
}

/// Maps a `std::io::ErrorKind` to the closest `embedded_io_async::ErrorKind`.
/// Used by [`StdIoError`]'s `embedded_io_async::Error::kind()` and by [`map_std_io_error`].
#[cfg(any(feature = "tokio", feature = "esp-idf"))]
pub(crate) fn map_io_error_kind(kind: std::io::ErrorKind) -> embedded_io_async::ErrorKind {
    match kind {
        std::io::ErrorKind::ConnectionRefused => embedded_io_async::ErrorKind::ConnectionRefused,
        std::io::ErrorKind::ConnectionAborted => embedded_io_async::ErrorKind::ConnectionAborted,
        std::io::ErrorKind::ConnectionReset => embedded_io_async::ErrorKind::ConnectionReset,
        std::io::ErrorKind::NotConnected => embedded_io_async::ErrorKind::NotConnected,
        std::io::ErrorKind::TimedOut => embedded_io_async::ErrorKind::TimedOut,
        std::io::ErrorKind::AddrInUse => embedded_io_async::ErrorKind::AddrInUse,
        std::io::ErrorKind::AddrNotAvailable => embedded_io_async::ErrorKind::AddrNotAvailable,
        std::io::ErrorKind::BrokenPipe => embedded_io_async::ErrorKind::BrokenPipe,
        std::io::ErrorKind::InvalidInput => embedded_io_async::ErrorKind::InvalidInput,
        std::io::ErrorKind::InvalidData => embedded_io_async::ErrorKind::InvalidData,
        std::io::ErrorKind::Interrupted => embedded_io_async::ErrorKind::Interrupted,
        std::io::ErrorKind::OutOfMemory => embedded_io_async::ErrorKind::OutOfMemory,
        std::io::ErrorKind::PermissionDenied => embedded_io_async::ErrorKind::PermissionDenied,
        std::io::ErrorKind::Unsupported => embedded_io_async::ErrorKind::Unsupported,
        std::io::ErrorKind::NotFound => embedded_io_async::ErrorKind::NotFound,
        std::io::ErrorKind::AlreadyExists => embedded_io_async::ErrorKind::AlreadyExists,
        std::io::ErrorKind::WriteZero => embedded_io_async::ErrorKind::WriteZero,
        // The peer closed without `close_notify` (rustls reports it this way): the most common
        // way a printer session ends, and connection-shaped, not "non-network" (#298).
        std::io::ErrorKind::UnexpectedEof => embedded_io_async::ErrorKind::ConnectionReset,
        _ => embedded_io_async::ErrorKind::Other,
    }
}

/// Unified timer/sleep errors, agnostic of runtime implementations.
///
/// Mirrors the subset of [`SocketError`] a timer can fail with. Tokio and Embassy sleeps are
/// infallible, so only ESP-IDF's `EspAsyncTimer` (which can fail on FreeRTOS timer/task
/// resource exhaustion) ever constructs this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimerError {
    /// The device ran out of memory allocating the timer.
    ///
    /// Every consumer reports it as [`SocketError::ResourceExhausted`] (or its `OutOfMemory`
    /// error-kind form), never as `Other` or `TimedOut` (GitHub issue #390).
    ResourceExhausted,
    /// Catch-all for platform-specific timer scheduling failures, carrying the platform's error code where it has one.
    Other(Cow<'static, str>),
}

impl core::fmt::Display for TimerError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ResourceExhausted => f.write_str("out of memory allocating a timer"),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl core::error::Error for TimerError {}

impl core::fmt::Display for SocketError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ConnectionRefused => f.write_str("connection refused"),
            Self::ConnectionAborted => f.write_str("connection aborted"),
            Self::ConnectionReset => f.write_str("connection reset by peer"),
            Self::NotConnected => f.write_str("not connected"),
            Self::TimedOut => f.write_str("timed out"),
            Self::AddressInUse => f.write_str("address in use"),
            Self::AddressNotAvailable => f.write_str("address not available"),
            Self::InvalidInput => f.write_str("invalid input"),
            Self::CertificateInvalid(reason) => write!(f, "certificate rejected: {reason}"),
            Self::ResourceExhausted => f.write_str("out of memory or local resources"),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl core::error::Error for SocketError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::CertificateInvalid(reason) => Some(reason),
            _ => None,
        }
    }
}

impl core::fmt::Display for CertificateFailure {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::UntrustedAnchor => "chain reaches no trusted anchor",
            Self::NameMismatch => "certificate name does not match the host",
            Self::Expired => "certificate expired",
            Self::NotYetValid => "certificate not yet valid (check the device clock)",
            Self::Revoked => "certificate revoked",
            Self::UnsupportedAlgorithm => "unsupported signature algorithm or key",
            Self::InvalidPurpose => "certificate not valid for TLS server authentication",
            Self::Missing => "peer presented no certificate",
            Self::Malformed => "certificate could not be parsed",
            Self::IncompleteTrustStore => "no anchor matched, but some anchors failed to load",
            Self::PinMismatch => "certificate differs from the pinned one",
            Self::Unspecified => "certificate rejected for an unspecified reason",
        })
    }
}

impl core::error::Error for CertificateFailure {}

/// TLS protocol version negotiated during a handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsVersion {
    /// TLS 1.2 negotiated.
    Tls12,
    /// TLS 1.3 negotiated.
    Tls13,
}

/// Which TLS versions a connector may offer the printer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TlsVersions {
    /// Every version the backend supports (TLS 1.2 and 1.3).
    #[default]
    Default,
    /// TLS 1.2 only — what
    /// [`ModelQuirks::ftps_tls_versions`](crate::quirks::ModelQuirks::ftps_tls_versions) returns
    /// for P2S and X2D [REF-FTPS-CONN].
    Tls12Only,
}

/// Consolidated Async Read + Write trait boundary.
///
/// Intermediates communication across all layers (MQTTS, FTPS, RTSPS, Port 6000).
/// Automatically implemented for any types satisfying the core `embedded-io-async` traits.
pub trait AsyncIo: embedded_io_async::Read + embedded_io_async::Write {}
impl<T: embedded_io_async::Read + embedded_io_async::Write> AsyncIo for T {}

/// Asynchronous UDP Socket trait for unicast and multicast printer discovery.
///
/// Interlaces with Port 2021 SSDP traffic defined in [REF-NET-DISC]. Implemented by every
/// platform on an already-existing socket. For constructing a *new* socket bound to an
/// address string, see [`BindableUdpSocket`] — kept separate because Embassy's network
/// stack cannot support it (see that trait's doc comment).
#[allow(async_fn_in_trait)]
pub trait AsyncUdpSocket {
    /// Dispatches a raw datagram payload to the given target address.
    async fn send_to(&self, buf: &[u8], target: SocketAddr) -> Result<usize, SocketError>;

    /// Listens for incoming datagrams, populating the buffer and returning the source address.
    ///
    /// Implementations must not busy-spin: on a "no data yet" outcome, either genuinely
    /// block/wait for data, or internally yield for a bounded duration (e.g. via
    /// [`TimerProvider::sleep`]) before reporting `Err`. A synchronous non-blocking read
    /// that returns instantly on every "would block" call defeats the caller's own pacing
    /// — `discover_devices` (`src/discovery/mod.rs`) polls this in a tight loop relying on
    /// each call to provide some wait/yield, and an implementation that returns immediately
    /// turns that loop into a genuine busy-spin, burning 100% CPU and potentially starving
    /// other tasks on single-core/cooperative-scheduler platforms.
    ///
    /// `Err(SocketError::TimedOut)` is the "no data yet" signal discovery retries on. Any
    /// other error reaches `DiscoveryEngine::poll_next_device`'s caller as a socket fault —
    /// on Embassy, which drives that engine directly, typically ending the pass — so an
    /// implementation must not report a recoverable per-datagram condition (e.g. one
    /// oversized packet) as an error.
    async fn recv_from(&self, buf: &mut [u8]) -> Result<(usize, SocketAddr), SocketError>;
}

/// Dynamically constructs a new UDP socket bound to a local address.
///
/// Only implementable on platforms with OS-level dynamic socket creation (std/tokio,
/// ESP-IDF's BSD sockets). Embassy-net sockets must be constructed from pre-allocated
/// buffer slices supplied by the caller and bound via a typed `IpListenEndpoint` on an
/// already-existing socket, not a `SocketAddr` — so `EmbassyUdpSocket` does not implement
/// this trait. Mirrors the existing `TlsConnector`/`RawStreamFactory` split, which draws the
/// same boundary for TLS connection setup.
#[allow(async_fn_in_trait)]
pub trait BindableUdpSocket: AsyncUdpSocket + Sized {
    /// Binds to the designated local address, constructing a new socket.
    async fn bind(addr: SocketAddr) -> Result<Self, SocketError>;
}

/// Abstract TLS secure stream connector trait.
///
/// Facilitates wrapping raw TCP transport interfaces inside secure SSL/TLS sessions
/// without enforcing a static library provider.
#[allow(async_fn_in_trait)]
pub trait TlsConnector<RawStream: AsyncIo> {
    /// The resulting encrypted socket stream type.
    type Stream: AsyncIo;

    /// Negotiates a secure TLS handshake with the targeted printer.
    async fn connect(&self, host: &str, raw_stream: RawStream)
    -> Result<Self::Stream, SocketError>;

    /// Sends the TLS `close_notify` alert, shutting the session down in an orderly way.
    ///
    /// Called by every teardown path in this crate (`PrinterClient::disconnect_mqtt`/
    /// `disconnect_ftps`/`disconnect_camera`, `FtpsClient::disconnect`, and the end of each
    /// FTPS data transfer) immediately before the stream is dropped. Without it the peer sees a
    /// truncated connection rather than a clean shutdown, which makes a real truncation attack
    /// indistinguishable from a normal teardown for anyone inspecting the wire.
    ///
    /// Defaults to a no-op so a backend whose TLS library exposes no shutdown seam stays
    /// honest rather than pretending — the ESP-IDF backend is exactly that case
    /// (`esp_idf_svc::tls::EspTls` only tears down in `Drop`). Takes `&mut Self::Stream` rather
    /// than consuming it so the caller keeps ownership and decides when the stream is released;
    /// closing does not necessarily free the session's buffers (on `mbedtls-rs` it does not —
    /// see `FtpsClient::disconnect`, which drops the stream for that reason).
    ///
    /// Best-effort by contract: the connection is going away regardless, so callers log and
    /// continue rather than propagating. Implementations must be idempotent — a second call
    /// on an already-closed stream is a no-op, not an error.
    async fn close(&self, _stream: &mut Self::Stream) -> Result<(), SocketError> {
        Ok(())
    }

    /// Returns the TLS protocol version negotiated on the given stream.
    ///
    /// Platforms that cannot inspect the negotiated version return `None`. This does **not**
    /// mean "skip validation" — a caller enforcing a specific version (e.g.
    /// `ftps::client::require_tls_1_2_if_enforced`, which P2S/X2D need) treats an
    /// undetermined `None` as a failure to confirm the required version and rejects the
    /// connection, the same as a confirmed wrong version. `None` only means "this platform
    /// has nothing useful to report" — whether that's fail-open or fail-closed is entirely
    /// up to the caller.
    fn negotiated_version(&self, _stream: &Self::Stream) -> Option<TlsVersion> {
        None
    }

    /// Returns the peer's certificate chain exactly as presented during the handshake,
    /// DER-encoded, leaf first.
    ///
    /// Exists so a consumer can pin a printer's certificate — this crate ships no CA material
    /// and deliberately treats certificates as runtime input, so trust-on-first-use has to be
    /// built on top of it. Storage and policy (where a pin lives, what happens on a mismatch)
    /// belong to the caller; all this provides is read access to what the peer actually sent.
    /// To enforce a captured leaf on later connections, use `TokioTlsConnector::pinned` or
    /// `EspIdfTlsConnector::pinned`, which compare it inside `connect` (GitHub issue #642).
    ///
    /// Returns `None` where the platform cannot report it — a *lack of information*, never
    /// "the peer sent nothing" and never "skip validation". A caller enforcing a pin must treat
    /// `None` as a failure to confirm, exactly as `negotiated_version` documents above.
    ///
    /// Whether the chain contains the issuing CA or only the leaf is up to the peer, and that
    /// decides what pinning is possible. Confirmed on a P1S: two certificates, the `CN=<serial>`
    /// leaf followed by the self-signed `CN=BBL CA` root (`CA:TRUE`) — so an anchor *can* be
    /// captured at first contact and fed back through `with_certs(..)` for genuine chain
    /// verification, as an alternative to pinning the leaf. Only the P1S has
    /// been checked; use `bambino-cli inspect-cert` to confirm any other model rather than
    /// assuming it generalizes.
    ///
    /// The returned DER is copied out of the live session: on ESP-IDF the chain is owned by the
    /// SSL context and is freed on drop or renegotiation, so borrowing it would dangle.
    fn peer_chain_der(&self, _stream: &Self::Stream) -> Option<Vec<Vec<u8>>> {
        None
    }

    /// Returns the raw stream under `stream`'s TLS session, for [`RawStreamFactory::abort_on_drop`] only.
    ///
    /// Never read or write through it: bytes that bypass the session corrupt it. `None` (the
    /// default) where the backend can't hand the raw stream out; an abort then relies on the
    /// stack's own close, as [`RawStreamFactory::abort_on_drop`] describes.
    fn raw_stream_mut<'s>(&self, _stream: &'s mut Self::Stream) -> Option<&'s mut RawStream> {
        None
    }
}

/// Dials a fresh, un-encrypted (pre-TLS) raw stream to a host:port.
///
/// Protocol-neutral by design: MQTT's lazy connect (`PrinterClient::ensure_mqtt`) and FTPS's
/// per-transfer passive data channel (`Ftps::list_directory`/`upload_file`/
/// `download_file`) both just need "give me a raw stream to host:port" with no
/// protocol-specific semantics in the trait itself — confirmed by every implementor
/// (`TokioRawStreamFactory`, `EspIdfRawStreamFactory`, `EmbassyRawStreamFactory`) having zero
/// FTP- or MQTT-specific logic. Non-consuming (`&self`) so a `PrinterClient` can hold one
/// persistently and call it on every lazy (re)connect, mirroring `TlsConnector::connect`.
#[allow(async_fn_in_trait)]
pub trait RawStreamFactory<RawIO: AsyncIo> {
    /// Connects a raw, un-encrypted socket to the designated host and port.
    ///
    /// A backend may accept only some address forms and reject the rest with
    /// [`SocketError::InvalidInput`]: embassy takes IPv4 literals only.
    async fn dial(&self, host: &str, port: u16) -> Result<RawIO, SocketError>;

    /// Arranges for `stream`'s connection to end with a TCP RST, not a FIN, when it is dropped.
    ///
    /// Only for a download stopped early (`Ftps::download_prefix`): a Bambu printer ignores
    /// a FIN on a data channel and sends the rest of the file, but stops at once on an RST (P1S,
    /// GitHub issue #629). Every other teardown keeps its FIN, which protects data the printer
    /// has not read yet.
    ///
    /// The default does nothing. That is enough where the stack already ends such a connection
    /// with an RST once it is closed with received data unread: lwIP (ESP-IDF) sends one from
    /// `tcp_close_shutdown` in that case, and answers data arriving after the close with another
    /// from `tcp_input`; Linux does the same on close (RFC 2525), and macOS was seen to on the
    /// P1S. The embassy pool closes with a FIN and then drains, so its factory overrides this;
    /// tokio's sets a zero linger so the RST doesn't depend on what was left unread. A factory
    /// that wraps another must forward this, or the default silently turns the RST back into
    /// the wrapped stack's normal close.
    fn abort_on_drop(&self, _stream: &mut RawIO) {}
}

/// Platform-neutral asynchronous sleep controller.
///
/// Required to resolve post-boot handshakes, retry throttling, and camera frame pacing
/// without burning processor cycles on embedded platforms.
#[allow(async_fn_in_trait)]
pub trait TimerProvider {
    /// Suspends execution of the calling task for the specified duration.
    ///
    /// Returns an error on platforms where sleep scheduling can genuinely fail
    /// (e.g. ESP-IDF's FreeRTOS timer/task resources). Infallible platforms
    /// (tokio, embassy) always return `Ok(())`.
    ///
    /// `duration` can be as long as `Duration::MAX`, from a caller's timeout meant as "wait
    /// forever", so an implementation must not overflow its clock. Ending so long a sleep early
    /// is fine, as long as it is still far beyond any real wait: the built-in embedded timers
    /// cap it at a year.
    async fn sleep(&self, duration: core::time::Duration) -> Result<(), TimerError>;

    /// Returns the current monotonic clock value in milliseconds.
    ///
    /// The epoch is platform-specific (process start, system boot, etc.) — only
    /// *differences* between two calls are meaningful.
    fn now_millis(&self) -> u64;

    /// Returns wall-clock milliseconds since the Unix epoch, or `None` when the platform has no calendar clock.
    ///
    /// Only used as a seed that differs between independent processes (command `sequence_id`s),
    /// never for timing, so an unsynchronised clock is acceptable. `None` (the default) makes
    /// callers fall back to [`now_millis`](Self::now_millis), whose epoch two processes started
    /// together can share.
    fn unix_millis(&self) -> Option<u64> {
        None
    }

    /// Whether this timer provides genuine wall-clock timing.
    /// `true` (the default) for every real platform implementation (`TokioTimer`, `EmbassyTimer`,
    /// `EspIdfTimer`). Only `PrinterClient`'s `DummyTimer` default overrides this to `false`.
    ///
    /// Exists so code that races an I/O operation against
    /// [`sleep()`](Self::sleep) — e.g. `src/mqtt/client/mod.rs`'s `poll_wire`/
    /// `src/mqtt/client/frame.rs`'s `read_exact_packet` per-read deadline — can tell whether
    /// doing so will actually bound anything. `DummyTimer::sleep()` intentionally completes
    /// instantly regardless of the requested duration (so it never blocks retry/backoff loops
    /// that happen to be generic over `TimerProvider`); racing against it would make
    /// such a race resolve to "timed out" on essentially every call that doesn't also
    /// complete synchronously, silently turning "no wall-clock timeout configured" into
    /// "everything times out immediately" instead of the intended "no wall-clock
    /// protection here, fall back to other safety valves" (the same tradeoff
    /// `PrinterClient::poll_until`'s elapsed-time check already documents for
    /// `DummyTimer`). Callers should check this before racing against `sleep()` and
    /// skip the race entirely (plain unbounded await) when it's `false`.
    fn has_real_clock(&self) -> bool {
        true
    }
}

/// Longest sleep the embassy and ESP-IDF timers schedule, one year.
///
/// Both clocks add the sleep to the current time: embassy-time panics when that overflows, and
/// `esp_timer` wraps and ends the sleep at once (GitHub issue #883). Callers treat the end of the
/// sleep as their deadline, so this has to stay far longer than any real wait. Embassy-time's
/// microsecond conversion overflows after about 814 days at its worst tick rate.
#[cfg(any(feature = "embassy", feature = "esp-idf"))]
const MAX_SLEEP: core::time::Duration = core::time::Duration::from_secs(365 * 24 * 60 * 60);

/// Converts a sleep to microseconds, capped at [`MAX_SLEEP`].
#[cfg(any(feature = "embassy", feature = "esp-idf"))]
pub(crate) fn capped_sleep_micros(duration: core::time::Duration) -> u64 {
    // Lossless: a year is about 2^45 microseconds.
    duration.min(MAX_SLEEP).as_micros() as u64
}

/// Outcome of [`race`] — which of the two raced futures completed first.
pub(crate) enum Raced<A, B> {
    Left(A),
    Right(B),
}

/// Polls two futures concurrently, resolving to whichever completes first.
///
/// Built entirely on `core::future`/`core::task` primitives (`poll_fn` + `pin!`) rather
/// than a runtime-specific macro (`tokio::select!`) or an external crate
/// (`embassy_futures::select`), so the exact same code compiles and behaves identically
/// on tokio (host), ESP-IDF (std), and bare-metal Embassy (no_std) — no per-platform
/// `#[cfg]` branching needed. If both futures happen to be ready on the same poll, `a`
/// wins arbitrarily (checked first).
///
/// `pub(crate)` — the one primitive behind every deadline in the crate (connect timeouts, and
/// per-read/per-write bounds in MQTT, FTPS and the camera). Classify a lost race against a
/// timer with [`deadline_error`], not a bare `TimedOut`. Search for `race(` for the callers.
pub(crate) async fn race<A, B>(a: A, b: B) -> Raced<A::Output, B::Output>
where
    A: Future,
    B: Future,
{
    let mut a = pin!(a);
    let mut b = pin!(b);
    poll_fn(move |cx| {
        if let Poll::Ready(v) = a.as_mut().poll(cx) {
            return Poll::Ready(Raced::Left(v));
        }
        if let Poll::Ready(v) = b.as_mut().poll(cx) {
            return Poll::Ready(Raced::Right(v));
        }
        Poll::Pending
    })
    .await
}

/// Runs `fut` to completion, bounded by `budget_ms` when `timer` has a real wall-clock.
///
/// Without one ([`TimerProvider::has_real_clock`] false, e.g. `DummyTimer`) `fut` runs
/// unbounded. A lost race is classified by [`deadline_error`], so a failing timer is not
/// reported as a timeout. For whole-operation bounds; a resumable read uses [`read_chunk`].
pub(crate) async fn with_deadline<F: Future, T: TimerProvider>(
    fut: F,
    timer: &T,
    budget_ms: u64,
) -> Result<F::Output, SocketError> {
    if !timer.has_real_clock() {
        return Ok(fut.await);
    }
    match race(
        fut,
        timer.sleep(core::time::Duration::from_millis(budget_ms)),
    )
    .await
    {
        Raced::Left(output) => Ok(output),
        Raced::Right(r) => Err(deadline_error(r)),
    }
}

/// Polls three futures concurrently, resolving once all three have completed.
///
/// The all-must-finish counterpart to [`race`], built on the same
/// `core::future`/`core::task` primitives (`poll_fn` + `pin!`) rather than
/// `tokio::join!` or `embassy_futures::join`, so one implementation serves tokio (host),
/// ESP-IDF (std), and bare-metal Embassy (no_std) with no `#[cfg]` branching. Each future
/// is polled at most once per wake after it completes — its slot is filled and skipped
/// thereafter, so a `Future` that would panic on being polled past completion never is.
///
/// Concurrency here is interleaving on one task, not parallelism: it overlaps time the
/// futures spend *waiting*, which is the whole point at the only call site
/// (`PrinterClient::connect_all`, `src/client/connect.rs`) — three TLS handshakes against
/// the same printer are dominated by a ~800ms peer wait that overlaps freely, while the
/// per-handshake compute still serialises on a single core.
///
/// This deliberately takes no error shortcut: it does not return early when one future
/// resolves to an `Err`. `connect_all` reports every channel's own outcome, so an early
/// return would discard results that had already been paid for.
pub(crate) async fn join3<A, B, C>(a: A, b: B, c: C) -> (A::Output, B::Output, C::Output)
where
    A: Future,
    B: Future,
    C: Future,
{
    let mut a = pin!(a);
    let mut b = pin!(b);
    let mut c = pin!(c);
    let mut out_a = None;
    let mut out_b = None;
    let mut out_c = None;
    poll_fn(move |cx| {
        if out_a.is_none()
            && let Poll::Ready(v) = a.as_mut().poll(cx)
        {
            out_a = Some(v);
        }
        if out_b.is_none()
            && let Poll::Ready(v) = b.as_mut().poll(cx)
        {
            out_b = Some(v);
        }
        if out_c.is_none()
            && let Poll::Ready(v) = c.as_mut().poll(cx)
        {
            out_c = Some(v);
        }
        if out_a.is_some() && out_b.is_some() && out_c.is_some() {
            Poll::Ready((
                out_a.take().unwrap(),
                out_b.take().unwrap(),
                out_c.take().unwrap(),
            ))
        } else {
            Poll::Pending
        }
    })
    .await
}

/// Maps an `embedded_io_async::ErrorKind` (the only info a generic `AsyncIo::read()` error
/// exposes across every platform, std or no_std) to the closest `SocketError` variant.
///
/// Unconditional (not `#[cfg(feature = "std")]`) — unlike `map_std_io_error`, this only needs
/// `embedded_io_async::ErrorKind`, which every `AsyncIo` implementor (tokio, ESP-IDF, Embassy)
/// already produces via `embedded_io_async::Error::kind()`. Used by `read_chunk` so a genuine
/// `ConnectionRefused`/`TimedOut`/etc. isn't collapsed to a generic `ConnectionReset` the way it
/// was before this mapping existed. `OutOfMemory` gets its own [`SocketError::ResourceExhausted`].
/// The other non-network kinds (`Interrupted`, `PermissionDenied`, and the rest below) map to
/// `Other` rather than `ConnectionReset`, so a caller's reconnect/retry loop is not driven by a
/// local failure that reconnecting cannot fix.
pub(crate) fn map_embedded_io_error_kind(kind: embedded_io_async::ErrorKind) -> SocketError {
    match kind {
        embedded_io_async::ErrorKind::ConnectionRefused => SocketError::ConnectionRefused,
        embedded_io_async::ErrorKind::ConnectionAborted => SocketError::ConnectionAborted,
        embedded_io_async::ErrorKind::ConnectionReset => SocketError::ConnectionReset,
        embedded_io_async::ErrorKind::NotConnected => SocketError::NotConnected,
        embedded_io_async::ErrorKind::TimedOut => SocketError::TimedOut,
        embedded_io_async::ErrorKind::AddrInUse => SocketError::AddressInUse,
        embedded_io_async::ErrorKind::AddrNotAvailable => SocketError::AddressNotAvailable,
        embedded_io_async::ErrorKind::InvalidInput => SocketError::InvalidInput,
        // Connection-shaped: the peer closed its end, the same "peer dropped — reconnect/retry"
        // outcome `ConnectionReset` describes.
        embedded_io_async::ErrorKind::BrokenPipe => SocketError::ConnectionReset,
        embedded_io_async::ErrorKind::OutOfMemory => SocketError::ResourceExhausted,
        // Not network failures: a permission error, an interrupted
        // operation, an unsupported call, malformed data, etc. Surfacing these as
        // `ConnectionReset` drives a reconnect/retry loop that can never succeed, or masks a
        // retryable local condition (`Interrupted`) as a dropped link. `Other` is the honest
        // catch-all (MQTT's write side uses this same function) — but the specific kind
        // is carried into the message rather than collapsed to one opaque string, since nothing
        // in the crate today matches on `SocketError` variants to decide whether to retry (so
        // `Interrupted` doesn't need its own variant; a caller that wants to retry on it can
        // still tell from the message).
        kind @ (embedded_io_async::ErrorKind::Interrupted
        | embedded_io_async::ErrorKind::PermissionDenied
        | embedded_io_async::ErrorKind::Unsupported
        | embedded_io_async::ErrorKind::InvalidData
        | embedded_io_async::ErrorKind::NotFound
        | embedded_io_async::ErrorKind::AlreadyExists
        | embedded_io_async::ErrorKind::WriteZero
        | embedded_io_async::ErrorKind::Other) => {
            SocketError::Other(format!("non-network I/O error: {kind:?}").into())
        }
        // Future kinds (`ErrorKind` is `non_exhaustive`) default to the connection-shaped
        // outcome, preserving the pre-existing catch-all.
        _ => SocketError::ConnectionReset,
    }
}

/// Reads up to `buf.len()` bytes via a single underlying `read()` call, optionally raced against a wall-clock deadline.
///
/// **Why a single `read()` step (not `read_exact`, and not the whole multi-byte target
/// in one shot):** `embedded_io_async::Read::read_exact`'s default implementation writes
/// directly into the caller's buffer across a loop of multiple internal `read()` calls.
/// If a future built on it is dropped mid-loop — exactly what happens when the timeout
/// side of a race wins — there is no way to learn how many of those internal calls had
/// already landed bytes, so the caller can't know how much of the buffer is valid.
/// Racing one `read()` step at a time instead means a "timeout wins" outcome only ever
/// discards *zero-progress* state: either this step's `read()` had not yet returned
/// (nothing written to `buf`, safe to retry) or it already returned and we recorded
/// exactly how many bytes landed via its `Ok(n)` before the timeout was even considered.
/// The residual risk of the underlying transport silently consuming bytes during a
/// cancelled `read()` without reporting them back is inherent to any cancellable I/O
/// primitive (platform-dependent, unavoidable at this layer) — a single small `read`
/// step minimizes that exposure relative to racing one large atomic multi-byte read.
///
/// `deadline_ms` is `None` when `timer` has no real wall-clock (see
/// [`TimerProvider::has_real_clock`] — notably the default `DummyTimer`), in which case
/// this degrades to a plain unbounded `read()`, identical to this crate's behavior
/// before per-read deadlines existed.
pub(crate) async fn read_chunk<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    buf: &mut [u8],
    timer: &T,
    deadline_ms: Option<u64>,
) -> Result<usize, SocketError> {
    let Some(deadline_ms) = deadline_ms else {
        return match stream.read(buf).await {
            Ok(0) => Err(SocketError::ConnectionReset), // peer closed the stream
            Ok(n) => Ok(n),
            Err(e) => {
                log::trace!("read failed: {:?}", e);
                Err(map_embedded_io_error_kind(embedded_io_async::Error::kind(
                    &e,
                )))
            }
        };
    };

    let remaining_ms = deadline_ms.saturating_sub(timer.now_millis());
    if remaining_ms == 0 {
        return Err(SocketError::TimedOut);
    }

    let read_fut = stream.read(buf);
    let sleep_fut = timer.sleep(core::time::Duration::from_millis(remaining_ms));

    match race(read_fut, sleep_fut).await {
        Raced::Left(Ok(0)) => Err(SocketError::ConnectionReset), // peer closed the stream
        Raced::Left(Ok(n)) => Ok(n),
        Raced::Left(Err(e)) => {
            log::trace!("read failed: {:?}", e);
            Err(map_embedded_io_error_kind(embedded_io_async::Error::kind(
                &e,
            )))
        }
        Raced::Right(r) => Err(deadline_error(r)),
    }
}

/// Adds the time it lives to a counter when dropped, so a cancelled read is counted too.
///
/// For a read whose limit has to hold across calls, because a caller may keep cancelling it:
/// hold one of these while the read waits, and take the counter off the next read's budget. It
/// counts waiting, not the time since the last data, since a caller that wasn't reading has
/// learned nothing about the link (`.claude/rules/wire-read-deadline.md`).
pub(crate) struct SilentWait<'a, T: TimerProvider> {
    timer: &'a T,
    total_ms: &'a mut u64,
    started_ms: u64,
}

impl<'a, T: TimerProvider> SilentWait<'a, T> {
    pub(crate) fn start(timer: &'a T, total_ms: &'a mut u64) -> Self {
        Self {
            timer,
            total_ms,
            started_ms: timer.now_millis(),
        }
    }
}

impl<T: TimerProvider> Drop for SilentWait<'_, T> {
    fn drop(&mut self) {
        let waited_ms = self.timer.now_millis().saturating_sub(self.started_ms);
        *self.total_ms = self.total_ms.saturating_add(waited_ms);
    }
}

/// Classifies the deadline side of a [`race`] against a `TimerProvider::sleep`.
///
/// A failing timer is not a timeout. `EspIdfTimer::sleep` returns `Err(TimerError)` *before
/// awaiting anything* when `new_async_timer()` fails (esp_timer slot exhaustion), so the sleep
/// is instantly ready and wins every race: reporting `TimedOut` there made every bounded
/// operation look like a zero-elapsed timeout and drove callers' retry loops at full speed —
/// the exact failure `has_real_clock()` exists to prevent, through a door it cannot detect.
/// Surfacing it as a distinct error lets callers stop retrying instead of spinning. Every
/// deadline race routes through here so no call site has to remember that (#81, #318).
pub(crate) fn deadline_error(timer_result: Result<(), TimerError>) -> SocketError {
    match timer_result {
        Ok(()) => SocketError::TimedOut,
        Err(e) => timer_failure_error(e, "deadline timer failed"),
    }
}

/// Maps a failed `TimerProvider::sleep` to `ResourceExhausted` for an out-of-memory timer, else to `Other(context)`.
///
/// Never `TimedOut`: see [`deadline_error`] (#81, #318, #390).
pub(crate) fn timer_failure_error(err: TimerError, context: &'static str) -> SocketError {
    log::warn!("{context}: {err}");
    match err {
        TimerError::ResourceExhausted => SocketError::ResourceExhausted,
        TimerError::Other(msg) => SocketError::Other(format!("{context}: {msg}").into()),
    }
}

/// PEM line width, in base64 characters, per RFC 7468 §2 ("generators MUST wrap at 64").
#[cfg(any(feature = "esp-idf", test))]
const PEM_LINE_WIDTH: usize = 64;

/// Standard base64 alphabet (RFC 4648 §4) — the encoding PEM bodies use.
#[cfg(any(feature = "esp-idf", test))]
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Appends `data` to `out` as padded standard base64, wrapped to `PEM_LINE_WIDTH` columns.
///
/// Hand-rolled rather than pulling in a base64 crate: this is the only base64 encoder the
/// crate needs, it runs once per connector construction (not per packet), and every candidate
/// dependency would be a new transitive edge on the `esp-idf` target for ~20 lines of code.
#[cfg(any(feature = "esp-idf", test))]
fn append_base64_wrapped(data: &[u8], out: &mut Vec<u8>) {
    let mut column = 0;
    for chunk in data.chunks(3) {
        // Zero-extend a short final chunk; the padding count below discards the invented bits.
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;

        // 3 input bytes -> 4 output chars, minus one char per missing input byte, replaced by '='.
        let significant = chunk.len() + 1;
        for i in 0..4 {
            let byte = if i < significant {
                BASE64_ALPHABET[((triple >> (18 - 6 * i)) & 0x3F) as usize]
            } else {
                b'='
            };
            out.push(byte);
            column += 1;
            if column == PEM_LINE_WIDTH {
                out.push(b'\n');
                column = 0;
            }
        }
    }
    if column != 0 {
        out.push(b'\n');
    }
}

/// Encodes DER certificates as one NUL-terminated PEM bundle, or `None` if `certs` is empty.
///
/// **Why this exists at all.** mbedTLS picks its parse strategy from the buffer itself:
/// `mbedtls_x509_crt_parse` only takes the multi-certificate PEM loop when the buffer is
/// NUL-terminated *and* contains a `BEGIN CERTIFICATE` header, and otherwise calls
/// `mbedtls_x509_crt_parse_der`, which parses exactly one certificate and returns
/// (`components/mbedtls/mbedtls/library/x509_crt.c`, ESP-IDF v5.5.4). So concatenated DER
/// silently loads only the first anchor — no error, just a confusing verification failure
/// later. PEM is the only encoding that carries more than one trust anchor through
/// `esp_tls`'s single `cacert_buf`. See GitHub issue #145.
///
/// The trailing NUL is part of the contract: `esp_idf_svc::tls::X509::pem_until_nul` panics
/// without one, and mbedTLS's own format sniff requires it.
#[cfg(any(feature = "esp-idf", test))]
pub(crate) fn der_certs_to_pem_bundle(certs: impl IntoIterator<Item = Vec<u8>>) -> Option<Vec<u8>> {
    const HEADER: &[u8] = b"-----BEGIN CERTIFICATE-----\n";
    const FOOTER: &[u8] = b"-----END CERTIFICATE-----\n";

    let mut out: Vec<u8> = Vec::new();
    for der in certs {
        out.extend_from_slice(HEADER);
        append_base64_wrapped(&der, &mut out);
        out.extend_from_slice(FOOTER);
    }

    if out.is_empty() {
        return None;
    }

    out.push(0);
    Some(out)
}

/// Wraps a TLS peer name so `Display` keeps its first three and last four characters and masks the rest.
///
/// The `host` handed to a `TlsConnector::connect` is the printer's **serial number**, not its
/// IP — MQTT connects by serial for SNI and FTPS follows. A serial is treated as a credential
/// in this crate (root `CLAUDE.md`: never write one into a file here), so a log line naming
/// the peer must not print it whole: consumer logs get pasted into bug reports, and on
/// ESP-IDF they also go straight out the UART to whoever is watching.
///
/// Each character between the kept ends becomes one `*`, so `03WABCDEFGHIJ` renders
/// `03W******GHIJ`. The first three characters are the model code
/// (`crate::models::resolve_model` keys off it), useful when triaging and not a secret. The
/// last four tell apart two printers of the same model, which a log has to do once more than
/// one is on the network. This is the mask boo uses for its own logs, adopted so the two
/// match (#628); it shows the serial's length, which an earlier fixed-width mask hid, by
/// decision. A name of seven characters or fewer renders all `*`, one per character, so a short
/// name never shows whole. An empty name renders `<empty>` rather than a bare mask, keeping
/// "nothing was passed" distinguishable from "it was hidden".
///
/// Lives here rather than in `io/esp_idf.rs` (its only caller today) for the same reason
/// `der_certs_to_pem_bundle` does: this module compiles on the host, so the boundary cases
/// below are actually covered by `cargo test`, while nothing inside `io/esp_idf.rs` can be.
#[cfg(any(feature = "esp-idf", test))]
pub(crate) struct RedactedHost<'a>(pub(crate) &'a str);

/// Characters `RedactedHost` keeps at the start of a name: the model code.
#[cfg(any(feature = "esp-idf", test))]
const REDACTED_HOST_KEPT_PREFIX: usize = 3;

/// Characters `RedactedHost` keeps at the end of a name: enough to tell two printers apart.
#[cfg(any(feature = "esp-idf", test))]
const REDACTED_HOST_KEPT_SUFFIX: usize = 4;

#[cfg(any(feature = "esp-idf", test))]
impl core::fmt::Display for RedactedHost<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.0.is_empty() {
            return f.write_str("<empty>");
        }
        let len = self.0.chars().count();
        let masked = len.saturating_sub(REDACTED_HOST_KEPT_PREFIX + REDACTED_HOST_KEPT_SUFFIX);
        if masked == 0 {
            for _ in 0..len {
                f.write_str("*")?;
            }
            return Ok(());
        }
        // `char_indices`, not byte slicing: a non-ASCII name would panic on a split landing
        // mid-codepoint, and one caller is a handshake-failure path where a panic is worst.
        let byte_at = |n| {
            self.0
                .char_indices()
                .nth(n)
                .map_or(self.0.len(), |(i, _)| i)
        };
        f.write_str(&self.0[..byte_at(REDACTED_HOST_KEPT_PREFIX)])?;
        for _ in 0..masked {
            f.write_str("*")?;
        }
        f.write_str(&self.0[byte_at(len - REDACTED_HOST_KEPT_SUFFIX)..])
    }
}

#[cfg(test)]
mod mbedtls_error_tests {
    use super::mbedtls_err as e;
    use super::*;
    use embedded_io_async::ErrorKind;

    #[test]
    fn classifies_codes_as_esp_tls_records_them() {
        // GitHub issue #386: ESP-IDF stores `-ret`, so a reset arrives as +0x50. Fed through
        // the conversion it classifies; fed raw it must not, or the sign bug is back.
        let reset = mbedtls_code_from_esp_tls_record(0x0050);
        assert_eq!(reset, e::NET_CONN_RESET);
        assert_eq!(mbedtls_error_kind(reset), Some(ErrorKind::ConnectionReset));
        assert_eq!(mbedtls_error_kind(0x0050), None);

        // The capture observed on an ESP32-P4: `mbedtls Some(10368)`, i.e. +0x2880.
        let observed = mbedtls_code_from_esp_tls_record(10368);
        assert_eq!(observed, e::X509_ALLOC_FAILED);
        assert_eq!(mbedtls_error_kind(observed), Some(ErrorKind::OutOfMemory));
    }

    #[test]
    fn connection_codes_keep_their_existing_kinds() {
        for code in [e::NET_CONN_RESET, e::SSL_CONN_EOF, e::SSL_PEER_CLOSE_NOTIFY] {
            assert_eq!(mbedtls_error_kind(code), Some(ErrorKind::ConnectionReset));
        }
        for code in [e::NET_RECV_FAILED, e::NET_SEND_FAILED] {
            assert_eq!(mbedtls_error_kind(code), Some(ErrorKind::ConnectionAborted));
        }
    }

    #[test]
    fn every_alloc_code_is_out_of_memory_and_reaches_resource_exhausted() {
        for code in e::ALLOC_FAILED {
            assert_eq!(
                mbedtls_error_kind(code),
                Some(ErrorKind::OutOfMemory),
                "{code:#x}"
            );
        }
        assert_eq!(
            map_embedded_io_error_kind(ErrorKind::OutOfMemory),
            SocketError::ResourceExhausted
        );
    }

    #[test]
    fn composite_codes_match_on_either_part() {
        // MBEDTLS_ERR_X509_INVALID_FORMAT (-0x2180) + ASN1_ALLOC_FAILED: low-level part.
        assert_eq!(
            mbedtls_error_kind(-0x2180 + e::ASN1_ALLOC_FAILED),
            Some(ErrorKind::OutOfMemory)
        );
        // PK_ALLOC_FAILED + ASN1_OUT_OF_DATA (-0x0060): high-level part.
        assert_eq!(
            mbedtls_error_kind(e::PK_ALLOC_FAILED + -0x0060),
            Some(ErrorKind::OutOfMemory)
        );
        // X509_INVALID_FORMAT + ASN1_OUT_OF_DATA: neither part is an allocation failure.
        assert_eq!(mbedtls_error_kind(-0x2180 + -0x0060), None);
    }

    #[test]
    fn unrelated_and_degenerate_codes_are_unclassified() {
        // MBEDTLS_ERR_X509_CERT_VERIFY_FAILED: a certificate verdict, routed elsewhere.
        assert_eq!(mbedtls_error_kind(-0x2700), None);
        assert_eq!(mbedtls_error_kind(0), None);
        assert_eq!(mbedtls_error_kind(i32::MIN), None);
        assert_eq!(mbedtls_error_kind(i32::MAX), None);
    }

    #[test]
    fn esp_tls_read_count_passes_counts_within_the_request() {
        assert_eq!(esp_tls_read_count(0, 0), Ok(0));
        assert_eq!(esp_tls_read_count(1, 1), Ok(1));
        assert_eq!(esp_tls_read_count(100, ESP_TLS_READ_CAP), Ok(100));
        assert_eq!(
            esp_tls_read_count(ESP_TLS_READ_CAP, ESP_TLS_READ_CAP),
            Ok(ESP_TLS_READ_CAP)
        );
    }

    #[test]
    fn esp_tls_read_count_rejects_both_codes_at_the_cap() {
        // GitHub issue #387: ESP_ERR_NO_MEM (257) and ESP_ERR_MBEDTLS_SSL_HANDSHAKE_FAILED
        // (0x801A) both exceed a capped request, so neither can pass as data.
        assert_eq!(
            esp_tls_read_count(257, ESP_TLS_READ_CAP),
            Err(ErrorKind::OutOfMemory)
        );
        assert_eq!(
            map_embedded_io_error_kind(ErrorKind::OutOfMemory),
            SocketError::ResourceExhausted
        );
        assert_eq!(
            esp_tls_read_count(0x801A, ESP_TLS_READ_CAP),
            Err(ErrorKind::Other)
        );
        // Any other impossible count is an error too, uncapped or not.
        assert_eq!(esp_tls_read_count(17, 16), Err(ErrorKind::Other));
    }

    #[test]
    fn esp_tls_read_cap_applies_only_where_the_ticket_bug_is_reachable() {
        assert_eq!(
            esp_tls_read_cap(true, Some(TlsVersion::Tls13)),
            ESP_TLS_READ_CAP
        );
        // Unknown version: capped, since the ticket code may run.
        assert_eq!(esp_tls_read_cap(true, None), ESP_TLS_READ_CAP);
        assert_eq!(esp_tls_read_cap(true, Some(TlsVersion::Tls12)), usize::MAX);
        for version in [None, Some(TlsVersion::Tls12), Some(TlsVersion::Tls13)] {
            assert_eq!(esp_tls_read_cap(false, version), usize::MAX);
        }
    }

    /// A short trust store never reports `UntrustedAnchor`, a full one keeps it, and verdicts
    /// that do not depend on anchors pass through.
    #[test]
    fn trust_store_accounting() {
        for (failure, loaded, total, expected) in [
            // GitHub issue #384: 4 of 5 anchors loaded, and the missing one may be the match.
            (
                CertificateFailure::UntrustedAnchor,
                4,
                5,
                CertificateFailure::IncompleteTrustStore,
            ),
            (
                CertificateFailure::UntrustedAnchor,
                0,
                5,
                CertificateFailure::IncompleteTrustStore,
            ),
            // Full trust store keeps the verdict.
            (
                CertificateFailure::UntrustedAnchor,
                5,
                5,
                CertificateFailure::UntrustedAnchor,
            ),
            (
                CertificateFailure::NameMismatch,
                1,
                5,
                CertificateFailure::NameMismatch,
            ),
            (
                CertificateFailure::Expired,
                1,
                5,
                CertificateFailure::Expired,
            ),
            (
                CertificateFailure::InvalidPurpose,
                1,
                5,
                CertificateFailure::InvalidPurpose,
            ),
            (
                CertificateFailure::Missing,
                1,
                5,
                CertificateFailure::Missing,
            ),
        ] {
            assert_eq!(
                account_for_trust_store(failure, loaded, total),
                expected,
                "{failure:?} with {loaded} of {total} anchors"
            );
        }
    }

    #[test]
    fn pinned_leaf_is_compared_by_bytes_and_fails_closed() {
        let pin: &[u8] = b"leaf";
        let other: &[u8] = b"other";
        assert_eq!(check_pinned_leaf(Some(&[pin, other][..]), pin), Ok(()));
        // Only the leaf counts: the pin appearing further up the chain is not a match.
        assert_eq!(
            check_pinned_leaf(Some(&[other, pin][..]), pin),
            Err(SocketError::CertificateInvalid(
                CertificateFailure::PinMismatch
            ))
        );
        assert_eq!(
            check_pinned_leaf::<&[u8]>(Some(&[]), pin),
            Err(SocketError::CertificateInvalid(CertificateFailure::Missing))
        );
        // No chain to read must refuse, never pass.
        assert!(matches!(
            check_pinned_leaf::<&[u8]>(None, pin),
            Err(SocketError::Other(_))
        ));
    }
}

#[cfg(all(test, any(feature = "tokio", feature = "esp-idf")))]
mod std_io_error_tests {
    use super::*;

    #[test]
    fn enomem_is_resource_exhausted() {
        let err = std::io::Error::from(std::io::ErrorKind::OutOfMemory);
        assert_eq!(map_std_io_error(err), SocketError::ResourceExhausted);
    }
}

#[cfg(test)]
mod deadline_error_tests {
    use super::*;

    // GitHub issue #390: an out-of-memory timer is `ResourceExhausted`; any other timer failure
    // stays `Other`, and neither is `TimedOut` (#81, #318).
    #[test]
    fn timer_failures_are_classified_and_never_timed_out() {
        assert_eq!(deadline_error(Ok(())), SocketError::TimedOut);
        assert_eq!(
            deadline_error(Err(TimerError::ResourceExhausted)),
            SocketError::ResourceExhausted
        );
        assert_eq!(
            deadline_error(Err(TimerError::Other("scheduling failed".into()))),
            SocketError::Other("deadline timer failed: scheduling failed".into())
        );
    }
}

#[cfg(test)]
mod redacted_host_tests {
    use super::RedactedHost;
    #[cfg(not(feature = "std"))]
    use alloc::string::ToString as _;

    /// `RedactedHost` keeps the model prefix and last four, masks each char between, wholly
    /// masks short names, and shows an empty name as distinguishable from a hidden one.
    #[test]
    fn redacts_each_name_shape() {
        for (name, expected) in [
            // Keeps the model prefix and last four. Shaped like a serial, not a real one.
            ("03WABCDEFGHIJ", "03W******GHIJ"),
            // Seven chars or fewer are wholly masked: keeping 3 + 4 of a 7-character name
            // would print it whole.
            ("03WABCD", "*******"),
            ("0", "*"),
            // An eight-char name masks one char.
            ("03WABCDE", "03W*BCDE"),
            // Empty is distinguishable from a hidden name.
            ("", "<empty>"),
            // Each 'e' here is 2 bytes, so a byte-indexed split at 3 or at len - 4 would panic.
            (
                "\u{e9}\u{e9}\u{e9}a\u{e9}\u{e9}\u{e9}\u{e9}",
                "\u{e9}\u{e9}\u{e9}*\u{e9}\u{e9}\u{e9}\u{e9}",
            ),
        ] {
            assert_eq!(RedactedHost(name).to_string(), expected, "{name:?}");
        }
    }
}

#[cfg(test)]
mod verify_flag_tests {
    use super::mbedtls_badcert as f;
    use super::*;

    /// Masks that carry no verdict map to `None`: none may be reported as a certificate
    /// failure, or the caller would be told a cause that wasn't measured.
    #[test]
    fn test_no_verdict_masks_return_none() {
        for (label, mask) in [
            // Verification passed (so the handshake failed for some other reason).
            ("0", 0),
            // mbedTLS never performed verification.
            ("u32::MAX", u32::MAX),
            // mbedTLS sets SKIP_VERIFY when it deliberately did not check. Reporting that as a
            // certificate rejection asserts a verdict about a check that never ran.
            ("SKIP_VERIFY", f::SKIP_VERIFY),
        ] {
            assert_eq!(map_mbedtls_verify_flags(mask), None, "{label}");
        }
    }

    #[test]
    fn test_skip_verify_does_not_suppress_real_flags() {
        // Masked off, not short-circuited: anything accompanying it was still measured.
        assert_eq!(
            map_mbedtls_verify_flags(f::SKIP_VERIFY | f::NOT_TRUSTED),
            Some(CertificateFailure::UntrustedAnchor)
        );
    }

    #[test]
    fn test_missing_outranks_every_other_flag() {
        // Nothing was presented, so no other flag can mean anything.
        assert_eq!(
            map_mbedtls_verify_flags(f::MISSING),
            Some(CertificateFailure::Missing)
        );
        assert_eq!(
            map_mbedtls_verify_flags(f::MISSING | f::BAD_KEY | f::NOT_TRUSTED),
            Some(CertificateFailure::Missing)
        );
    }

    #[test]
    fn test_purpose_flags_do_not_reach_untrusted_anchor() {
        // The distinction that matters here is against `UntrustedAnchor`: a certificate barred
        // from server auth is not a trust-on-first-use candidate, so it must never arrive as
        // the one verdict that opens a capture prompt.
        for purpose_flag in [f::KEY_USAGE, f::EXT_KEY_USAGE, f::NS_CERT_TYPE] {
            assert_eq!(
                map_mbedtls_verify_flags(purpose_flag),
                Some(CertificateFailure::InvalidPurpose)
            );
            assert_eq!(
                map_mbedtls_verify_flags(purpose_flag | f::NOT_TRUSTED),
                Some(CertificateFailure::InvalidPurpose)
            );
        }
    }

    /// Each single verdict-bearing mask maps to its own verdict, and an unrecognized one is
    /// `Unspecified`, never `None`: the certificate was still rejected.
    #[test]
    fn test_single_flag_verdicts() {
        // The BADCRL_* family means "revocation status could not be established", which is not
        // the same claim as BADCERT_REVOKED. This crate does no CRL lookup, so these are
        // unreachable today — the assertion is that if one ever does arrive it degrades to
        // `Unspecified` rather than asserting a certificate was positively revoked.
        const BADCRL_NOT_TRUSTED: u32 = 0x10;
        const BADCRL_EXPIRED: u32 = 0x20;
        for (label, mask, expected) in [
            // The distinction GitHub issue #157 exists for: trust and name never collapse.
            (
                "NOT_TRUSTED",
                f::NOT_TRUSTED,
                CertificateFailure::UntrustedAnchor,
            ),
            (
                "CN_MISMATCH",
                f::CN_MISMATCH,
                CertificateFailure::NameMismatch,
            ),
            ("EXPIRED", f::EXPIRED, CertificateFailure::Expired),
            ("FUTURE", f::FUTURE, CertificateFailure::NotYetValid),
            ("REVOKED", f::REVOKED, CertificateFailure::Revoked),
            (
                "BAD_MD",
                f::BAD_MD,
                CertificateFailure::UnsupportedAlgorithm,
            ),
            (
                "BAD_PK",
                f::BAD_PK,
                CertificateFailure::UnsupportedAlgorithm,
            ),
            (
                "BAD_KEY",
                f::BAD_KEY,
                CertificateFailure::UnsupportedAlgorithm,
            ),
            // MBEDTLS_X509_BADCERT_OTHER (0x100) has no portable counterpart, but the
            // certificate was still rejected — degrading it to `None` would let a caller read
            // the failure as something other than a certificate problem.
            ("BADCERT_OTHER", 0x100, CertificateFailure::Unspecified),
            (
                "BADCRL_NOT_TRUSTED | BADCRL_EXPIRED",
                BADCRL_NOT_TRUSTED | BADCRL_EXPIRED,
                CertificateFailure::Unspecified,
            ),
        ] {
            assert_eq!(map_mbedtls_verify_flags(mask), Some(expected), "{label}");
        }
    }

    #[test]
    fn test_combined_flags_follow_documented_precedence() {
        // A self-signed proxy with the wrong name sets both; the anchor problem is the one a
        // caller can act on with certificate capture, so it wins.
        assert_eq!(
            map_mbedtls_verify_flags(f::NOT_TRUSTED | f::CN_MISMATCH),
            Some(CertificateFailure::UntrustedAnchor)
        );
        // Expiry outranks the anchor problem: capturing an already-expired certificate would
        // pin something invalid.
        assert_eq!(
            map_mbedtls_verify_flags(f::NOT_TRUSTED | f::EXPIRED),
            Some(CertificateFailure::Expired)
        );
        // A bad key/digest outranks everything else.
        assert_eq!(
            map_mbedtls_verify_flags(f::BAD_KEY | f::EXPIRED | f::NOT_TRUSTED),
            Some(CertificateFailure::UnsupportedAlgorithm)
        );
    }
}

#[cfg(test)]
mod pem_bundle_tests {
    use super::*;

    /// Decodes a PEM bundle back to the DER payloads it carries, so round-trip tests don't
    /// have to hand-check base64.
    fn decode_bundle(pem: &[u8]) -> Vec<Vec<u8>> {
        let text = core::str::from_utf8(pem).expect("bundle is ASCII");
        let mut out = Vec::new();
        let mut body = String::new();
        let mut inside = false;
        for line in text.lines() {
            match line {
                "-----BEGIN CERTIFICATE-----" => {
                    inside = true;
                    body.clear();
                }
                "-----END CERTIFICATE-----" => {
                    inside = false;
                    out.push(decode_base64(&body));
                }
                _ if inside => {
                    assert!(
                        line.len() <= PEM_LINE_WIDTH,
                        "PEM body line exceeds {PEM_LINE_WIDTH} columns: {}",
                        line.len()
                    );
                    body.push_str(line);
                }
                _ => {}
            }
        }
        out
    }

    fn decode_base64(s: &str) -> Vec<u8> {
        let mut bits: u32 = 0;
        let mut nbits = 0;
        let mut out = Vec::new();
        for c in s.bytes() {
            if c == b'=' {
                break;
            }
            let v = BASE64_ALPHABET
                .iter()
                .position(|&a| a == c)
                .unwrap_or_else(|| panic!("non-base64 byte {c:#x} in PEM body"))
                as u32;
            bits = (bits << 6) | v;
            nbits += 6;
            if nbits >= 8 {
                nbits -= 8;
                out.push((bits >> nbits) as u8);
            }
        }
        out
    }

    #[test]
    fn empty_input_yields_no_bundle() {
        assert_eq!(der_certs_to_pem_bundle(Vec::<Vec<u8>>::new()), None);
    }

    #[test]
    fn bundle_is_nul_terminated_and_pem_framed() {
        let bundle = der_certs_to_pem_bundle([vec![1u8, 2, 3]]).expect("one cert");
        assert_eq!(
            bundle.last(),
            Some(&0),
            "X509::pem_until_nul requires a NUL"
        );
        let text = core::str::from_utf8(&bundle[..bundle.len() - 1]).unwrap();
        assert!(text.starts_with("-----BEGIN CERTIFICATE-----\n"));
        assert!(text.ends_with("-----END CERTIFICATE-----\n"));
    }

    /// The whole point of #145: every anchor must survive, not just the first.
    #[test]
    fn all_certs_round_trip_in_order() {
        // Lengths chosen to hit each base64 padding case (len % 3 == 0, 1, 2) and to exceed
        // one wrapped line, since mis-wrapping is the classic hand-rolled-PEM bug.
        let certs: Vec<Vec<u8>> = vec![
            (0u8..=200).collect(),
            (0u8..=100).collect(),
            (0u8..=101).collect(),
            vec![0xFF],
        ];
        let bundle = der_certs_to_pem_bundle(certs.clone()).expect("non-empty");
        assert_eq!(decode_bundle(&bundle[..bundle.len() - 1]), certs);
    }

    /// Matches a known-good vector so the encoder can't be self-consistently wrong.
    #[test]
    fn base64_matches_reference_vectors() {
        for (input, expected) in [
            (&b""[..], ""),
            (&b"f"[..], "Zg==\n"),
            (&b"fo"[..], "Zm8=\n"),
            (&b"foo"[..], "Zm9v\n"),
            (&b"foob"[..], "Zm9vYg==\n"),
            (&b"fooba"[..], "Zm9vYmE=\n"),
            (&b"foobar"[..], "Zm9vYmFy\n"),
        ] {
            let mut out = Vec::new();
            append_base64_wrapped(input, &mut out);
            assert_eq!(core::str::from_utf8(&out).unwrap(), expected);
        }
    }

    /// A 48-byte input encodes to exactly 64 base64 chars — the boundary where an off-by-one
    /// would emit either a 65-column line or a stray blank line.
    #[test]
    fn exact_line_width_boundary_wraps_once() {
        let mut out = Vec::new();
        append_base64_wrapped(&[0u8; 48], &mut out);
        assert_eq!(out.len(), PEM_LINE_WIDTH + 1);
        assert_eq!(out.last(), Some(&b'\n'));
        assert_eq!(out.iter().filter(|&&b| b == b'\n').count(), 1);
    }
}

#[cfg(test)]
mod error_kind_mapping_tests {
    use super::{SocketError, map_embedded_io_error_kind};
    use embedded_io_async::ErrorKind;

    #[test]
    fn non_network_kinds_map_to_other_not_connection_reset() {
        // These are not "the peer dropped" and must not surface as `ConnectionReset`, or a
        // caller's reconnect/retry loop churns forever against a local failure it cannot fix.
        for kind in [
            ErrorKind::Interrupted,
            ErrorKind::PermissionDenied,
            ErrorKind::Unsupported,
            ErrorKind::InvalidData,
            ErrorKind::NotFound,
            ErrorKind::AlreadyExists,
            ErrorKind::WriteZero,
            ErrorKind::Other,
        ] {
            let mapped = map_embedded_io_error_kind(kind);
            match &mapped {
                SocketError::Other(msg) => assert!(
                    msg.contains(&format!("{kind:?}")),
                    "{kind:?} mapped to message {msg:?}, which doesn't name the kind"
                ),
                other => panic!("{kind:?} mapped to {other:?}, expected SocketError::Other"),
            }
        }
    }

    #[test]
    fn connection_kinds_map_to_their_named_variants() {
        for (kind, expected) in [
            // The peer closed its end — the same "reconnect/retry" outcome `ConnectionReset`
            // names.
            (ErrorKind::BrokenPipe, SocketError::ConnectionReset),
            (ErrorKind::ConnectionRefused, SocketError::ConnectionRefused),
            (ErrorKind::TimedOut, SocketError::TimedOut),
            (ErrorKind::InvalidInput, SocketError::InvalidInput),
        ] {
            assert_eq!(map_embedded_io_error_kind(kind), expected, "{kind:?}");
        }
    }

    /// Regression (#298): the std backends collapsed BrokenPipe/UnexpectedEof to `Other` before
    /// this mapping ever saw them, so a peer drop read as "non-network I/O error".
    #[cfg(any(feature = "tokio", feature = "esp-idf"))]
    #[test]
    fn std_peer_drop_kinds_survive_the_backend_mapping() {
        for kind in [
            std::io::ErrorKind::BrokenPipe,
            std::io::ErrorKind::UnexpectedEof,
        ] {
            assert_eq!(
                map_embedded_io_error_kind(super::map_io_error_kind(kind)),
                SocketError::ConnectionReset,
                "{kind:?}"
            );
            assert_eq!(
                super::map_std_io_error(std::io::Error::from(kind)),
                SocketError::ConnectionReset,
                "{kind:?}"
            );
        }
        assert_eq!(
            map_embedded_io_error_kind(super::map_io_error_kind(std::io::ErrorKind::InvalidInput)),
            SocketError::InvalidInput
        );
    }
}
