//! # Implicit FTPS Client Implementation
//!
//! Implements a secure, platform-agnostic, asynchronous FTPS client designed to execute
//! over our abstract `AsyncIo` boundaries. This client coordinates implicitly encrypted control channels
//! on Port 990, Passive port negotiation, TLS session wrapping (with A1-series plaintext bypass),
//! whitespace-insensitive UNIX listings parsing, and robust chunked uploads [REF-FTPS-CONN] [REF-FTPS-OPS].

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use core::marker::PhantomData;

use embedded_io_async::{Error as _, Write};

use crate::client::transfer_keepalive::{NoHook, TransferHook};
use crate::error::Error;
use crate::ftps::parser::{
    CurrentDateTime, FTP_MAX_LISTING_ENTRIES, FtpFile, FtpTimestamp, listing_line_name,
    parse_listing_line, parse_mdtm_timestamp,
};
use crate::ftps::project::{GcodeWalk, JobPrefix, Walk, walk_front, walk_gcode_plates};
use crate::identity::PrinterIdentity;
use crate::io::{
    AsyncIo, RawStreamFactory, TimerProvider, TlsConnector, TlsVersion, with_deadline,
};
use crate::models::PrinterModel;
use crate::upload::{UploadSource, read_next};

use super::protocol::*;

/// Unifies a data-channel socket that may or may not be TLS-wrapped behind one concrete type, so `list_directory`/`upload_file`/`download_file` can share a single transfer code path instead of duplicating it once per branch.
/// `RawIO` and `Tls::Stream` are different concrete types (one wrapped in TLS, one not), so
/// returning "either" from `open_data_channel` requires this enum wrapper rather than plain `impl
/// AsyncIo`.
///
/// `CLAUDE.md` calls out this exact shape of branch duplication as the root cause of the
/// `write_command` regression (commit `6385019`) — a fix applied to one branch and missed in
/// its sibling silently reintroduces that failure class, and mocks can't distinguish
/// branch-level duplication bugs from correct code. Both variants are always reachable
/// (selected by `model.quirks().uses_plaintext_ftps_data_channel()`), so neither is dead code.
enum DataChannel<RawIO, TlsStream> {
    Plain(RawIO),
    Secure(TlsStream),
}

impl<RawIO: AsyncIo, TlsStream: AsyncIo> embedded_io_async::ErrorType
    for DataChannel<RawIO, TlsStream>
{
    type Error = embedded_io_async::ErrorKind;
}

impl<RawIO: AsyncIo, TlsStream: AsyncIo> embedded_io_async::Read for DataChannel<RawIO, TlsStream> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        match self {
            DataChannel::Plain(io) => io.read(buf).await.map_err(|e| e.kind()),
            DataChannel::Secure(io) => io.read(buf).await.map_err(|e| e.kind()),
        }
    }
}

impl<RawIO: AsyncIo, TlsStream: AsyncIo> embedded_io_async::Write
    for DataChannel<RawIO, TlsStream>
{
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        match self {
            DataChannel::Plain(io) => io.write(buf).await.map_err(|e| e.kind()),
            DataChannel::Secure(io) => io.write(buf).await.map_err(|e| e.kind()),
        }
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        match self {
            DataChannel::Plain(io) => io.flush().await.map_err(|e| e.kind()),
            DataChannel::Secure(io) => io.flush().await.map_err(|e| e.kind()),
        }
    }
}

/// One implicit-FTPS control session: the TLS control stream plus the state that ends with it.
///
/// It holds no connector, factory or timer. [`Ftps`] lends those for each use, as
/// [`FileTunnel`](crate::file_tunnel::FileTunnel) does for the tunnel, so a `PrinterClient`
/// keeps one copy of its configuration and the session can be dropped and redialed without
/// handing anything back. Connect with [`connect`](Self::connect), run operations through
/// [`Ftps::new`], and end it with [`disconnect`](Self::disconnect).
///
/// **Poisoning invariant:** the control channel is a single ordered stream, and replies carry
/// nothing that says which command they answer. If an operation ends while the printer still
/// owes it a reply, a later, unrelated command would read that stale reply instead of its own.
/// So the session records that a reply is owed before each command is written, and clears it only
/// once the command's last reply is read (for a transfer, the one after the `150`). An operation
/// that ends in between leaves the session poisoned, however it ended: a failed read or write, a
/// failed data channel, a transfer [`download_prefix`](Ftps::download_prefix) or
/// [`download_file_each`](Ftps::download_file_each) stopped early (the printer then closes the
/// control connection), or **a future the caller dropped** (a timeout around the call, a losing
/// `select!` branch). Every operation checks first and returns [`Error::ProtocolViolation`] on a
/// poisoned session. It must be replaced: [`disconnect`](Self::disconnect) it and
/// [`connect`](Self::connect) a new one, which `PrinterClient::ftps()` does by itself.
pub struct FtpsClient<S: AsyncIo> {
    /// The secure control channel. [`disconnect()`](FtpsClient::disconnect) consumes the session,
    /// so it closes and then drops this stream (MbedTLS frees ~48 KB of record buffers in
    /// `Drop`, not in `close()`, GitHub issue #293) and nothing can use it afterwards.
    pub(crate) control_stream: S,
    pub(crate) model: PrinterModel,
    pub(crate) ip: String,
    /// The printer's serial number — carried separately from `ip` because it, not the IP, is
    /// what the printer's TLS server expects as SNI/identity (see
    /// `.claude/rules/tls-identity-sni.md`); used for the data-channel TLS connect in
    /// `open_data_channel`.
    pub(crate) serial: String,
    /// Whether the printer still owes a reply to a command already written (see struct doc comment).
    ///
    /// Set before a command's first byte is written and cleared when its last reply is read, so
    /// it is already right wherever an operation stops, a dropped future included. No operation
    /// starts while it is `true`, so once one has ended with it set the session must be
    /// discarded and reconnected.
    pub(crate) reply_owed: bool,
    /// Re-applied to every data channel, not just the control channel — see [`TlsVersionCheck`].
    pub(crate) tls_version_check: TlsVersionCheck,
    /// `read_line_raw`'s leftover-byte carry buffer, threaded through every `read_response` call made against `control_stream` for the life of this session — not reset per method call.
    /// This must live at least as long as `control_stream` itself: FTP servers may write two logically
    /// separate replies to one command (e.g. `150` immediately followed by `226`) without waiting for
    /// the client to finish reading the first, so a single socket read can contain bytes belonging to a
    /// reply a *later* method call is expecting. Scoping this buffer to a single `read_response` call
    /// instead (an earlier version of this fix did) silently dropped those bytes and desynced the next
    /// read — confirmed via `tests/ftps_test.rs::test_ftps_download_file` failing with a spurious
    /// `ConnectionReset` when scoped too narrowly.
    pub(crate) control_fill_buf: Vec<u8>,
    /// The printer's clock as `PrinterClient`'s listing probe (`with_printer_clock_probe`) read it on this session.
    ///
    /// Kept here so it ends with the session: the printer's clock restarts on a reboot, and a
    /// reboot ends the session.
    pub(crate) printer_clock: PrinterClockProbe,
}

/// What `PrinterClient`'s listing printer-clock probe (`with_printer_clock_probe`) has learned on one FTPS session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrinterClockProbe {
    /// Not run on this session.
    NotRun,
    /// The printer's clock read `at` when the timer read `read_at_ms`.
    Read { at: FtpTimestamp, read_at_ms: u64 },
    /// Run and failed; this session uses the default reference.
    Failed,
}

/// Sends `close_notify` on `stream`, bounded by `FTPS_WRITE_TIMEOUT_SECS` under a real clock.
///
/// Every other network await in an [`Ftps`] operation is bounded; an unbounded close could block
/// forever on a printer that stopped draining its receive buffer, and on the data channel
/// that happens before the `226` read, so the transfer call would never return (#323). A
/// failure or timeout is logged and the stream is dropped by the caller either way.
async fn close_bounded<RawIO: AsyncIo, Tls: TlsConnector<RawIO>, T: TimerProvider>(
    tls_connector: &Tls,
    timer: &T,
    stream: &mut Tls::Stream,
    channel: &str,
) {
    let result = if timer.has_real_clock() {
        let close_fut = tls_connector.close(stream);
        let sleep_fut = timer.sleep(core::time::Duration::from_secs(FTPS_WRITE_TIMEOUT_SECS));
        match crate::io::race(close_fut, sleep_fut).await {
            crate::io::Raced::Left(r) => r,
            crate::io::Raced::Right(r) => Err(crate::io::deadline_error(r)),
        }
    } else {
        tls_connector.close(stream).await
    };
    if let Err(e) = result {
        log::debug!("FTPS {channel} TLS close failed: {e:?}");
    }
}

/// Whether [`FtpsClient`] checks the negotiated TLS version on models that need TLS 1.2 for FTPS.
///
/// On P2S and X2D ([`ModelQuirks::requires_ftps_tls_1_2`](crate::quirks::ModelQuirks::requires_ftps_tls_1_2))
/// the client fails closed unless exactly TLS 1.2 was negotiated, on the control channel and on
/// every data channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TlsVersionCheck {
    /// Fail closed unless TLS 1.2 was negotiated, on models that require it. The default.
    #[default]
    Enforce,
    /// Skip the check and log a warning.
    ///
    /// For a backend that cannot cap the peer at TLS 1.2 (`esp-idf`, `embassy`) talking to a
    /// printer that offers 1.3. Safe despite failing open: `upload_file`'s and
    /// `download_file`'s `SIZE` rechecks catch a truncated transfer regardless; `list_directory`
    /// has only its line-framing check (see `src/ftps/CLAUDE.md`).
    Bypass,
}

/// Returns the reply text when `reply`'s code is one of `ok`, else [`Error::FtpReply`] carrying the code and text.
///
/// The reply was read in full either way, so the client is not poisoned.
fn expect_reply(verb: &'static str, reply: (u16, String), ok: &[u16]) -> Result<String, Error> {
    let (code, text) = reply;
    if ok.contains(&code) {
        Ok(text)
    } else {
        Err(Error::FtpReply {
            command: verb,
            code,
            text: text.into(),
        })
    }
}

/// Splits `path` into its parent directory and final component, or `None` for the root.
///
/// The client never sends `CWD`, so the session stays in `/` and a relative path resolves from there.
fn split_parent(path: &str) -> Option<(&str, &str)> {
    let trimmed = path.trim_end_matches('/');
    let (parent, name) = match trimmed.rfind('/') {
        Some(0) => ("/", &trimmed[1..]),
        Some(i) => (&trimmed[..i], &trimmed[i + 1..]),
        None => ("/", trimmed),
    };
    (!name.is_empty()).then_some((parent, name))
}

/// Bundles the args a login-step command shares across calls, so each call site only spells
/// out what varies: the command, its log label, the expected reply code, and the rejection.
struct LoginCtx<'a, IO, T> {
    stream: &'a mut IO,
    buf: &'a mut Vec<u8>,
    fill_buf: &'a mut Vec<u8>,
    timer: &'a T,
    deadline_ms: Option<u64>,
}

/// Sends `cmd`, reads the reply, and returns [`Error::FtpReply`] (labelled `verb`) unless its code is `expected_code`.
///
/// The caller maps a rejected `PASS` to [`Error::AccessDenied`] instead.
async fn send_and_expect<IO: AsyncIo, T: TimerProvider>(
    ctx: &mut LoginCtx<'_, IO, T>,
    cmd: &str,
    verb: &'static str,
    expected_code: u16,
) -> Result<(), Error> {
    write_command(ctx.stream, cmd, ctx.timer, ctx.deadline_ms).await?;
    let reply = read_response(
        ctx.stream,
        ctx.buf,
        ctx.fill_buf,
        ctx.timer,
        ctx.deadline_ms,
    )
    .await?;
    log::debug!("FTPS {verb} response: code={} text={:?}", reply.0, reply.1);
    expect_reply(verb, reply, &[expected_code]).map(drop)
}

/// Fail-closed TLS-1.2 guard, shared by the control-channel check in `connect()` and the
/// per-data-channel re-check in `list_directory`/`upload_file`/`download_file` (defense in
/// depth: session resumption is expected to carry the control channel's negotiated version
/// onto each data channel, but this isn't verified by this code, so the guard is re-run per
/// connection rather than assumed to hold transitively).
fn require_tls_1_2_if_enforced<RawIO: AsyncIo, Tls: TlsConnector<RawIO>>(
    tls_connector: &Tls,
    stream: &Tls::Stream,
    model: PrinterModel,
    check: TlsVersionCheck,
) -> Result<(), Error> {
    if check == TlsVersionCheck::Bypass {
        log::warn!(
            "FTPS TLS 1.2 enforcement bypassed by caller configuration \
             (TlsVersionCheck::Bypass) — see src/ftps/CLAUDE.md"
        );
        return Ok(());
    }
    if model.quirks().requires_ftps_tls_1_2()
        && tls_connector.negotiated_version(stream) != Some(TlsVersion::Tls12)
    {
        return Err(Error::ProtocolViolation(
            "This model requires TLS 1.2 for FTPS but either a different version was \
             negotiated or the handshake had not completed — on tokio, build the \
             TlsConnector with TlsVersions::Tls12Only; on esp-idf/embassy, which \
             cannot cap the maximum version, use with_ftps_allow_unverified_tls_1_2(true)"
                .into(),
        ));
    }
    Ok(())
}

impl<S: AsyncIo> FtpsClient<S> {
    /// Establishes the secure control channel, performs login handshakes, and configures security properties.
    ///
    /// **Implicit Security Handshake:**
    /// Prior to issuing or evaluating any standard text commands, the raw connection socket must be
    /// wrapped in a secure TLS session immediately upon establishment. Explicit handshakes (such as `AUTH TLS`)
    /// are not utilized.
    ///
    /// `raw_control` must already be dialed to the printer's [`FTPS_PORT`](crate::ftps::FTPS_PORT).
    /// `tls_connector` and `timer` are only borrowed for the handshake; keep them to
    /// [`disconnect`](Self::disconnect) through and to build an [`Ftps`] handle. `timer` bounds
    /// each login read and write (a real clock is needed for that; `DummyTimer` leaves them
    /// unbounded). It doesn't bound the TLS handshake, which a direct caller must race against
    /// its own timeout; `PrinterClient`'s connect timeout covers it.
    /// `tls_version_check` is normally [`TlsVersionCheck::Enforce`]; see that type before
    /// choosing `Bypass`.
    pub async fn connect<RawIO, Tls, T>(
        raw_control: RawIO,
        tls_connector: &Tls,
        identity: &PrinterIdentity,
        timer: &T,
        tls_version_check: TlsVersionCheck,
    ) -> Result<Self, Error>
    where
        RawIO: AsyncIo,
        Tls: TlsConnector<RawIO, Stream = S>,
        T: TimerProvider,
    {
        let serial = identity.serial.as_str();
        let access_code = identity.access_code.as_str();
        let mut control_stream = tls_connector.connect(serial, raw_control).await?;

        require_tls_1_2_if_enforced::<RawIO, Tls>(
            tls_connector,
            &control_stream,
            identity.model,
            tls_version_check,
        )?;

        let mut buf = Vec::new();
        // Persists across every read_response call in this login sequence, and is carried
        // forward into `Self` below — see `control_fill_buf`'s doc comment on the struct.
        let mut fill_buf = Vec::new();
        let deadline_ms = ftps_deadline_ms(timer, FTPS_READ_TIMEOUT_SECS);

        let mut ctx = LoginCtx {
            stream: &mut control_stream,
            buf: &mut buf,
            fill_buf: &mut fill_buf,
            timer,
            deadline_ms,
        };

        let greeting = read_response(
            ctx.stream,
            ctx.buf,
            ctx.fill_buf,
            ctx.timer,
            ctx.deadline_ms,
        )
        .await?;
        expect_reply("greeting", greeting, &[FTP_GREETING])?;

        let user_cmd = format!("USER {}", crate::identity::LAN_USERNAME);
        send_and_expect(&mut ctx, &user_cmd, "USER", FTP_PASSWORD_NEEDED).await?;

        let pass_cmd = format!("PASS {}", access_code);
        send_and_expect(&mut ctx, &pass_cmd, "PASS", FTP_LOGIN_OK)
            .await
            .map_err(|e| match e {
                Error::FtpReply { .. } => Error::AccessDenied,
                other => other,
            })?;

        send_and_expect(&mut ctx, FTP_CMD_PBSZ, "PBSZ", FTP_COMMAND_OK).await?;

        // Handle model-specific TLS Protection constraints [REF-FTPS-CONN]
        if !identity.model.quirks().uses_plaintext_ftps_data_channel() {
            send_and_expect(&mut ctx, FTP_CMD_PROT_PRIVATE, "PROT", FTP_COMMAND_OK).await?;
        }

        send_and_expect(&mut ctx, FTP_CMD_TYPE_BINARY, "TYPE", FTP_COMMAND_OK).await?;

        Ok(Self {
            control_stream,
            model: identity.model,
            ip: identity.ip.clone(),
            serial: identity.serial.clone(),
            reply_owed: false,
            tls_version_check,
            control_fill_buf: fill_buf,
            printer_clock: PrinterClockProbe::NotRun,
        })
    }

    /// Returns true once a control-channel desync is possible; every further operation on this session fails.
    ///
    /// Dropping an operation's future before its last reply is read counts, as a failure does.
    /// `PrinterClient::ftps()` checks this and redials instead of handing a poisoned session back.
    #[must_use]
    pub fn is_poisoned(&self) -> bool {
        self.reply_owed
    }

    /// Sends a QUIT command, terminates the FTP session, closes the TLS session and drops it.
    ///
    /// Best-effort: errors during QUIT are silently ignored since the connection is being torn
    /// down regardless. Consuming, so a disconnected session can't be used by mistake.
    /// `tls_connector` must be the one that opened the session; `timer` bounds the `QUIT`
    /// exchange and the close.
    ///
    /// After `QUIT` the TLS session is shut down properly and then dropped, in that order:
    /// [`TlsConnector::close`] sends `close_notify` so the peer
    /// sees an orderly teardown rather than a truncated stream, and dropping the stream is what
    /// actually returns its memory — MbedTLS frees a session's record buffers in `Drop`, not in
    /// `close()`. On an ESP32-C6 that is ~48 KB recovered here instead of whenever the session
    /// itself goes out of scope (GitHub issue #293).
    ///
    /// A poisoned session skips `QUIT` and the close — its stream may be desynced or dead — and
    /// only drops the control stream (#320).
    pub async fn disconnect<RawIO, Tls, T>(self, tls_connector: &Tls, timer: &T)
    where
        RawIO: AsyncIo,
        Tls: TlsConnector<RawIO, Stream = S>,
        T: TimerProvider,
    {
        let Self {
            mut control_stream,
            reply_owed,
            mut control_fill_buf,
            ..
        } = self;
        if !reply_owed {
            let write_deadline_ms = ftps_deadline_ms(timer, FTPS_WRITE_TIMEOUT_SECS);
            let _ = write_command(&mut control_stream, "QUIT", timer, write_deadline_ms).await;
            let deadline_ms = ftps_deadline_ms(timer, FTPS_READ_TIMEOUT_SECS);
            let mut buf = Vec::new();
            let _ = read_response(
                &mut control_stream,
                &mut buf,
                &mut control_fill_buf,
                timer,
                deadline_ms,
            )
            .await;
            close_bounded(tls_connector, timer, &mut control_stream, "control").await;
        }
        drop(control_stream);
    }
}

/// The FTPS operations: a [`FtpsClient`] session paired with the connector, data-channel factory and timer it runs against.
///
/// Borrowed from a `PrinterClient` by [`PrinterClient::ftps`](crate::client::PrinterClient::ftps)
/// for the length of one use, or built with [`new`](Self::new) by a consumer that drives a
/// [`FtpsClient`] itself. The connector opens each data channel's TLS session and closes it,
/// the factory dials the passive port, and the timer bounds every dial, handshake, read and
/// write against a per-call wall-clock deadline (see `FTPS_READ_TIMEOUT_SECS`,
/// `FTPS_DATA_CONNECT_TIMEOUT_SECS` and `FTPS_TRANSFER_CONFIRM_TIMEOUT_SECS` in `protocol.rs`).
/// Under `DummyTimer` nothing is bounded (this crate's `DummyTimer` convention). The session's
/// poisoning rules are on [`FtpsClient`].
///
/// **Dropping an operation's future ends the session**, unless it was dropped between commands
/// (`PASV` answered, data channel still being dialed): the printer still owes a reply, so the
/// session is left poisoned and `PrinterClient::ftps()` reconnects. The printer may carry out the
/// command anyway, and an upload dropped after `STOR` can leave a partial file at its path.
pub struct Ftps<'a, RawIO, Tls, Factory, T>
where
    RawIO: AsyncIo,
    Tls: TlsConnector<RawIO>,
{
    pub(crate) session: &'a mut FtpsClient<Tls::Stream>,
    pub(crate) tls: &'a Tls,
    pub(crate) factory: &'a Factory,
    pub(crate) timer: &'a T,
    pub(crate) _raw_io: PhantomData<RawIO>,
}

impl<'a, RawIO, Tls, Factory, T> Ftps<'a, RawIO, Tls, Factory, T>
where
    RawIO: AsyncIo,
    Tls: TlsConnector<RawIO>,
    Factory: RawStreamFactory<RawIO>,
    T: TimerProvider,
{
    /// Pairs `session` with the connector, data-channel factory and timer to run its operations against.
    ///
    /// `tls` must be the connector `session` was connected through.
    #[must_use]
    pub fn new(
        session: &'a mut FtpsClient<Tls::Stream>,
        tls: &'a Tls,
        factory: &'a Factory,
        timer: &'a T,
    ) -> Self {
        Self {
            session,
            tls,
            factory,
            timer,
            _raw_io: PhantomData,
        }
    }

    /// Returns true once a control-channel desync is possible; see [`FtpsClient::is_poisoned`].
    #[must_use]
    pub fn is_poisoned(&self) -> bool {
        self.session.is_poisoned()
    }

    /// The timer bounding this handle's reads.
    pub(crate) fn timer(&self) -> &T {
        self.timer
    }

    /// Returns an error if this client has been poisoned by a prior control-channel desync.
    ///
    /// See the struct-level doc comment for the invariant this enforces. Called first by every
    /// public method on this client.
    fn check_poisoned(&self) -> Result<(), Error> {
        if self.session.is_poisoned() {
            return Err(Error::ProtocolViolation(
                "FTPS client is poisoned after a control-channel desync, an early-stopped \
                 download, or an operation dropped before it finished — this instance must be \
                 discarded; reconnect with a new FtpsClient::connect() call instead of reusing it"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Computes a fresh absolute deadline `budget_secs` in the future against `self.timer`, or `None` under `DummyTimer` (unbounded) — see `ftps_deadline_ms`'s doc comment.
    /// Call this fresh immediately before each `read_response`/`read_to_eof` call rather than reusing a
    /// value computed earlier, so every call gets its own full budget.
    fn read_deadline_ms(&self, budget_secs: u64) -> Option<u64> {
        ftps_deadline_ms(self.timer, budget_secs)
    }

    /// Writes `cmd` to the control channel, recording first that the printer owes it a reply.
    ///
    /// The flag is set before the write so a failed write, or a future dropped with the command
    /// partly sent, leaves the session poisoned (see [`FtpsClient`]'s doc comment).
    async fn write_command_poisoning(&mut self, cmd: &str) -> Result<(), Error> {
        // Fresh write deadline per command, same shape as the per-call read deadline: a wedged
        // printer must not be able to block the control channel indefinitely before this
        // method gets the chance to poison the client.
        let deadline_ms = ftps_deadline_ms(self.timer, FTPS_WRITE_TIMEOUT_SECS);
        self.session.reply_owed = true;
        write_command(
            &mut self.session.control_stream,
            cmd,
            self.timer,
            deadline_ms,
        )
        .await
    }

    /// Reads one control-channel response, and records that nothing is owed any more if it was the command's last.
    ///
    /// A `1xx` reply is preliminary (RFC 959 §4.2.1): another follows it, so the session stays
    /// poisoned until that one is read. A failed or dropped read leaves it poisoned too. Owns its
    /// own scratch `line_buf`, safe since only `control_fill_buf` needs to persist across calls (see
    /// `read_response`'s doc comment).
    async fn read_response_poisoning(
        &mut self,
        deadline_ms: Option<u64>,
    ) -> Result<(u16, String), Error> {
        let mut buf = Vec::new();
        let reply = read_response(
            &mut self.session.control_stream,
            &mut buf,
            &mut self.session.control_fill_buf,
            self.timer,
            deadline_ms,
        )
        .await?;
        self.session.reply_owed = is_preliminary_reply(reply.0);
        Ok(reply)
    }

    /// Wraps a raw data-channel socket in TLS (or not, per `model.quirks().uses_plaintext_ftps_data_channel()`), re-checking TLS-1.2 enforcement on the resulting stream, and returns it behind the unified `DataChannel` type.
    /// The handshake is bounded by `FTPS_DATA_CONNECT_TIMEOUT_SECS`. It runs with the transfer's
    /// final reply still owed, so any failure here leaves the client poisoned.
    async fn open_data_channel(
        &mut self,
        raw_data_socket: RawIO,
    ) -> Result<DataChannel<RawIO, Tls::Stream>, Error> {
        if self
            .session
            .model
            .quirks()
            .uses_plaintext_ftps_data_channel()
        {
            return Ok(DataChannel::Plain(raw_data_socket));
        }
        let handshake = self.tls.connect(&self.session.serial, raw_data_socket);
        let secure = with_deadline(handshake, self.timer, FTPS_DATA_CONNECT_TIMEOUT_SECS * 1000)
            .await
            .and_then(|r| r)?;
        require_tls_1_2_if_enforced::<RawIO, Tls>(
            self.tls,
            &secure,
            self.session.model,
            self.session.tls_version_check,
        )?;
        Ok(DataChannel::Secure(secure))
    }

    /// Shuts the data channel's TLS session down and releases it, at the end of a completed
    /// transfer.
    ///
    /// The counterpart to `open_data_channel`: a data channel is per-transfer, so its memory
    /// already comes back when this consumes it, but without
    /// [`TlsConnector::close`] the printer would see every
    /// transfer end in a truncated TLS stream rather than a `close_notify` (GitHub issue #293).
    /// The `Plain` variant has nothing to close — those models run the data channel
    /// unencrypted (`uses_plaintext_ftps_data_channel`).
    ///
    /// Only the success paths route through here. A transfer that fails mid-stream has already
    /// poisoned the client and drops the channel where it errors — there is no orderly shutdown
    /// to send on a connection that just broke, and adding one would mean awaiting a peer that
    /// may be the reason the transfer failed.
    async fn close_data_channel(&self, channel: DataChannel<RawIO, Tls::Stream>) {
        if let DataChannel::Secure(mut secure) = channel {
            close_bounded(self.tls, self.timer, &mut secure, "data-channel").await;
        }
    }

    /// Ends a data channel whose transfer was stopped early: `close_notify`, then an RST.
    ///
    /// The TLS close comes first so the session itself ends in order
    /// (`.claude/rules/tls-session-teardown.md`); the RST is what stops the printer sending the
    /// rest of the file (see [`download_prefix`](Self::download_prefix)).
    async fn abort_data_channel(&self, channel: DataChannel<RawIO, Tls::Stream>) {
        match channel {
            DataChannel::Plain(mut raw) => self.factory.abort_on_drop(&mut raw),
            DataChannel::Secure(mut secure) => {
                close_bounded(self.tls, self.timer, &mut secure, "data-channel").await;
                if let Some(raw) = self.tls.raw_stream_mut(&mut secure) {
                    self.factory.abort_on_drop(raw);
                }
            }
        }
    }

    /// Sends one control-channel command and reads its reply, validating `arg` as a path first.
    ///
    /// [`command_checked`](Self::command_checked) with `validate_ftp_path`, which every path a
    /// caller names goes through.
    async fn command(
        &mut self,
        verb: &'static str,
        arg: Option<&str>,
    ) -> Result<(u16, String), Error> {
        self.command_checked(verb, arg, validate_ftp_path).await
    }

    /// Sends one control-channel command and reads its reply, running `check` on `arg` first.
    ///
    /// Every command goes through here, so no path can reach a command line unchecked
    /// (CR/LF injection, `src/ftps/CLAUDE.md`). Write and read failures
    /// poison the client; a reply with an unexpected code does not (`.claude/rules/ftps-poisoning.md`)
    /// — that is the caller's [`expect_reply`] check.
    async fn command_checked(
        &mut self,
        verb: &'static str,
        arg: Option<&str>,
        check: fn(&str) -> Result<(), Error>,
    ) -> Result<(u16, String), Error> {
        self.check_poisoned()?;
        let line = match arg {
            Some(arg) => {
                check(arg)?;
                format!("{verb} {arg}")
            }
            None => String::from(verb),
        };
        self.write_command_poisoning(&line).await?;
        let deadline_ms = self.read_deadline_ms(FTPS_READ_TIMEOUT_SECS);
        self.read_response_poisoning(deadline_ms).await
    }

    /// Opens a data transfer: `PASV`, dial, `verb path`, expect `150`/`125`, then wrap the data channel.
    ///
    /// The order on the wire is fixed and shared by `list_directory`, `upload_file` and
    /// `download_file` (`.claude/rules/wire-framing-hardware-verification.md`: changing it needs
    /// hardware verification).
    async fn open_transfer(
        &mut self,
        verb: &'static str,
        path: &str,
    ) -> Result<DataChannel<RawIO, Tls::Stream>, Error> {
        self.open_transfer_noting(verb, path, validate_ftp_path, &mut false)
            .await
    }

    /// [`open_transfer`](Self::open_transfer) that sets `accepted` once the server answered the command with `150`/`125`.
    async fn open_transfer_noting(
        &mut self,
        verb: &'static str,
        path: &str,
        check: fn(&str) -> Result<(), Error>,
        accepted: &mut bool,
    ) -> Result<DataChannel<RawIO, Tls::Stream>, Error> {
        self.check_poisoned()?;
        // Validated before PASV as well as inside `command_checked`, so a bad path never opens a
        // data connection.
        check(path)?;

        let port = self.negotiate_passive_port().await?;
        // Nothing is owed here, so a failed, timed-out or dropped dial leaves the session usable.
        let dial = self.factory.dial(&self.session.ip, port);
        let raw_data_socket =
            with_deadline(dial, self.timer, FTPS_DATA_CONNECT_TIMEOUT_SECS * 1000)
                .await
                .and_then(|r| r)?;
        let reply = self.command_checked(verb, Some(path), check).await?;
        expect_reply(verb, reply, &[FTP_TRANSFER_OPENING, FTP_TRANSFER_STARTING])?;
        *accepted = true;

        // The server now owes a final reply once the transfer concludes, so the session stays
        // poisoned until `finish_transfer` reads it (`.claude/rules/ftps-poisoning.md`).
        self.open_data_channel(raw_data_socket).await
    }

    /// Reads the data channel to EOF. A failure leaves the client poisoned (the final reply is still owed).
    async fn read_transfer(
        &mut self,
        channel: &mut DataChannel<RawIO, Tls::Stream>,
    ) -> Result<Vec<u8>, Error> {
        let mut payload = Vec::new();
        read_to_eof(
            channel,
            &mut payload,
            self.timer,
            FTPS_READ_TIMEOUT_SECS * 1000,
        )
        .await?;
        Ok(payload)
    }

    /// Closes the data channel and reads the transfer's final reply, accepting `226` or `426`.
    ///
    /// `426` is accepted because of the documented P2S/X2D close race [REF-FTPS-CONN]; each
    /// caller pairs it with its own integrity check (a `SIZE` recheck, or `list_directory`'s
    /// line framing). Returns the code so the caller can tell the two apart.
    async fn finish_transfer(
        &mut self,
        verb: &'static str,
        channel: DataChannel<RawIO, Tls::Stream>,
    ) -> Result<u16, Error> {
        self.close_data_channel(channel).await;
        let deadline_ms = self.read_deadline_ms(FTPS_TRANSFER_CONFIRM_TIMEOUT_SECS);
        let reply = self.read_response_poisoning(deadline_ms).await?;
        let code = reply.0;
        expect_reply(verb, reply, &[FTP_TRANSFER_COMPLETE, FTP_TRANSFER_ABORTED])?;
        Ok(code)
    }

    /// Queries the storage server for raw directory listings and parses their structures.
    ///
    /// `now` must carry the **printer's** wall-clock time, not the host's. A `LIST` line omits
    /// the year for recently-modified files, and the printer's clock is the reference vsFTPd used
    /// when deciding to omit it. Bambu printers in LAN mode routinely never sync time, so the two
    /// clocks can be years apart; see [`CurrentDateTime`] for how to recover the printer's and what
    /// passing host time instead costs. Entries whose year came from `now` are flagged with
    /// [`FtpFile::year_is_inferred`]. To have the reference handled for you, list through
    /// [`PrinterClient::list_folder`](crate::client::PrinterClient::list_folder), which can read the
    /// printer's clock itself
    /// ([`with_printer_clock_probe`](crate::client::PrinterClient::with_printer_clock_probe)).
    ///
    /// Returns at most [`FTP_MAX_LISTING_ENTRIES`] entries. To reuse a vector's capacity across
    /// listings, use [`list_directory_into`](Self::list_directory_into); to place a listing's
    /// memory yourself, use [`list_directory_each`](Self::list_directory_each).
    pub async fn list_directory(
        &mut self,
        remote_path: &str,
        now: impl Into<CurrentDateTime>,
    ) -> Result<Vec<FtpFile>, Error> {
        let mut files = Vec::new();
        self.list_directory_into(remote_path, now, &mut files)
            .await?;
        Ok(files)
    }

    /// Lists a directory like [`list_directory`](Self::list_directory), into `files`, which is cleared first.
    ///
    /// Keeps `files`' capacity, so polling a directory with one vector stops reallocating once it
    /// has grown to the listing's size. That saves allocations, not placement: the vector and each
    /// entry's `name` still come from the global allocator. Use
    /// [`list_directory_each`](Self::list_directory_each) to decide where entries live.
    ///
    /// # Errors
    ///
    /// As for `list_directory`. On error `files` is left empty, never holding part of a listing.
    pub async fn list_directory_into(
        &mut self,
        remote_path: &str,
        now: impl Into<CurrentDateTime>,
        files: &mut Vec<FtpFile>,
    ) -> Result<(), Error> {
        files.clear();
        let mut capped = false;
        let result = self
            .list_directory_each(remote_path, now, |file| {
                if files.len() < FTP_MAX_LISTING_ENTRIES {
                    files.push(file);
                } else if !capped {
                    capped = true;
                    log::warn!(
                        "LIST payload yielded more than {FTP_MAX_LISTING_ENTRIES} entries; truncating the parsed listing"
                    );
                }
            })
            .await;
        if result.is_err() {
            files.clear();
        }
        result
    }

    /// Lists a directory like [`list_directory`](Self::list_directory), handing each entry to `on_entry` as its line arrives.
    ///
    /// Nothing is collected, so the caller decides where entries live; bambino keeps one line
    /// buffer of at most 4 KiB. `now` is as for `list_directory`. The same per-line leniency
    /// applies: a malformed or non-UTF-8 line skips that entry only, and so does a line over the
    /// buffer, which no real entry reaches (a name is at most 255 bytes on ext4, 765 on FAT).
    /// No entry cap applies; every parsed entry is delivered.
    ///
    /// # Errors
    ///
    /// As for `list_directory`. **Entries delivered before an error are not a complete
    /// listing; discard them.** In particular a `426` final reply whose payload is empty or
    /// doesn't end on a line terminator is [`Error::ProtocolViolation`], after the complete
    /// lines before the cut were already delivered.
    pub async fn list_directory_each(
        &mut self,
        remote_path: &str,
        now: impl Into<CurrentDateTime>,
        mut on_entry: impl FnMut(FtpFile),
    ) -> Result<(), Error> {
        let now = now.into();
        self.list_lines(remote_path, validate_ftp_path, |line| {
            if let Some(file) = parse_listing_line(line, now) {
                on_entry(file);
            }
        })
        .await
    }

    /// Runs `LIST` on `remote_path`, checked by `check`, handing each line to `on_line` without its terminator.
    ///
    /// A line over the line buffer or not UTF-8 is skipped. The errors, and what they mean for
    /// lines already delivered, are [`list_directory_each`](Self::list_directory_each)'s.
    async fn list_lines(
        &mut self,
        remote_path: &str,
        check: fn(&str) -> Result<(), Error>,
        mut on_line: impl FnMut(&str),
    ) -> Result<(), Error> {
        // One undecodable filename (e.g. a Latin-1 name on a FAT microSD) must skip just that
        // entry, not fail the whole directory — the same per-line leniency as the parser's
        // drop-malformed-lines contract. Skipped here rather than loosening the parser to
        // lossy `&str` conversion, which would surface U+FFFD mojibake as a real name.
        let mut deliver = |line: &[u8]| {
            if let Ok(line) = core::str::from_utf8(line) {
                on_line(line);
            }
        };

        // A server may read a `LIST` argument that starts with `-` as options and list `/`, and
        // `check` only looks at the final segment's dash. The client never sends `CWD`, so the
        // session stays in `/` and the prefixed path names the same directory.
        let rooted;
        let remote_path = if remote_path.starts_with('-') {
            rooted = format!("/{remote_path}");
            rooted.as_str()
        } else {
            remote_path
        };

        let mut data_channel = self
            .open_transfer_noting("LIST", remote_path, check, &mut false)
            .await?;
        // An error leaves the client poisoned: the final reply is still owed.
        let read = read_lines_to_eof(
            &mut data_channel,
            self.timer,
            FTPS_READ_TIMEOUT_SECS * 1000,
            FTP_MAX_LISTING_LINE_BYTES,
            FTPS_MAX_TRANSFER_BYTES,
            // `str::lines` semantics: a `\r` before the `\n` is part of the terminator.
            |line| deliver(line.strip_suffix(b"\r").unwrap_or(line)),
        )
        .await?;
        let code = self.finish_transfer("LIST", data_channel).await?;

        // `upload_file`/`download_file` each pair their 426 tolerance with an independent SIZE
        // recheck — the compensating integrity check `src/ftps/CLAUDE.md` cites to justify the
        // fail-open `TlsVersionCheck::Bypass` opt-out. A listing has no SIZE to compare
        // against, so a 426 here was tolerated with nothing backing it: a data channel closing
        // early yields a listing truncated mid-line, `parse_unix_listing` drops the truncated
        // tail as just another malformed line, and the caller silently gets a short file list.
        // Line-framing is the one integrity signal a listing does carry — a complete transfer
        // ends on a line terminator. A truncation landing exactly on a line boundary still
        // passes; this narrows the window rather than closing it, which is why 426 is not
        // tolerated here as freely as on the byte-exact-verifiable transfer paths.
        if code == FTP_TRANSFER_ABORTED && (read.total_bytes == 0 || !read.ends_on_newline) {
            // Not poisoned: the final reply was read, so the control channel is in sync —
            // per `.claude/rules/ftps-poisoning.md`, only a transport-level failure desyncs it.
            // A 426 with zero bytes is not the close race (vsFTPd reports a genuinely empty
            // directory with `226` + zero bytes) — the data channel died before delivering
            // anything, and accepting it would silently map that failure to "empty directory".
            return Err(Error::ProtocolViolation(
                "LIST aborted (426) with an empty or truncated payload; the listing is incomplete"
                    .into(),
            ));
        }
        // A complete transfer's unterminated last line is a real line, as `str::lines` reads it.
        if !read.tail.is_empty() {
            deliver(&read.tail);
        }
        Ok(())
    }

    /// Queries the exact size of a file stored on the printer's MicroSD card.
    pub async fn get_file_size(&mut self, remote_path: &str) -> Result<u64, Error> {
        let reply = self.command("SIZE", Some(remote_path)).await?;
        let text = expect_reply("SIZE", reply, &[FTP_SIZE_OK])?;
        text.parse::<u64>()
            .map_err(|_| Error::ProtocolViolation("Invalid file size parameter returned".into()))
    }

    /// Queries a file's absolute modification time via `MDTM`, to one-second resolution.
    ///
    /// This is the only path to a file timestamp that doesn't go through a reference clock: the
    /// `213 YYYYMMDDHHMMSS` reply carries an explicit four-digit year, where a `LIST` line omits
    /// the year entirely for recently-modified files (see [`CurrentDateTime`]). It's still the
    /// printer's own notion of when the file was written; an unsynced printer answers
    /// confidently and wrongly rather than ambiguously.
    ///
    /// Confirmed working on a P1S (`reference/02_ftps.md` §2.2); unverified on other models, which
    /// is why the return is an `Option`. These firmware builds are trimmed (the same P1S answers
    /// `502` to `STAT` even though stock vsFTPd implements it), so `Ok(None)` is returned on
    /// `500`/`502` and callers should treat it as "fall back to the `LIST` heuristic", not as an
    /// error. A missing file still surfaces as `Err`, not `None`: unsupported and absent are
    /// different answers.
    ///
    /// This is a per-file query, not a listing strategy: it costs a round trip each, and a
    /// well-used printer's card holds thousands of files. Resolving a directory this way is not
    /// worth offering: use `list_directory` against a [`CurrentDateTime`] reference for that, and
    /// reach for `MDTM` when one file's timestamp needs to be exact.
    pub async fn modification_time(
        &mut self,
        remote_path: &str,
    ) -> Result<Option<FtpTimestamp>, Error> {
        let (code, text) = self.command("MDTM", Some(remote_path)).await?;

        // An unsupported-command reply is an ordinary, fully-read control-channel response. The
        // channel is still in sync, so this reports "unsupported" without poisoning the client.
        if code == FTP_SYNTAX_ERROR || code == FTP_NOT_IMPLEMENTED {
            log::debug!("MDTM not implemented by this firmware (reply {code})");
            return Ok(None);
        }
        let text = expect_reply("MDTM", (code, text), &[FTP_SIZE_OK])?;
        parse_mdtm_timestamp(&text)
            .map(Some)
            .ok_or_else(|| Error::ProtocolViolation("Malformed MDTM timestamp returned".into()))
    }

    /// Removes a targeted file from non-volatile storage.
    ///
    /// Idempotent: deleting a file that is already gone returns `Ok`; a target the printer refused
    /// to remove is [`Error::FtpReply`]. The printer answers both with a bare `550`, so on a `550`
    /// this lists the parent directory and succeeds only if the target is no longer there
    /// (GitHub issue #392).
    pub async fn delete_file(&mut self, remote_path: &str) -> Result<(), Error> {
        let reply = self.command("DELE", Some(remote_path)).await?;
        self.finish_removal("DELE", remote_path, reply).await
    }

    /// Uploads a source's bytes to MicroSD card storage, reading it a chunk at a time.
    ///
    /// **Flush and Close Race Mitigation:**
    /// 1. Send a TLS `close_notify` on the passive data channel once the payload is written,
    ///    bounded by `FTPS_WRITE_TIMEOUT_SECS`. The close does not wait for the printer's own
    ///    `close_notify` (vsFTPd doesn't send one), and a failure or timeout is logged and ignored
    ///    rather than failing the transfer. Plaintext data channels are simply dropped.
    /// 2. Wait up to 300 seconds for the `226` transfer confirmation to print. Issuing downstream
    ///    print commands prior to this confirmation halts the printer due to microSD write latency exceptions [REF-FTPS-FLUSH].
    /// 3. Unconditionally verify the uploaded size via the `SIZE` command on both a `226` and a
    ///    transient `426` reply — this guards against silent SD card write truncation on every
    ///    model, not only the P2S/X2D TLS 1.3 close race [REF-FTPS-CONN]. A size mismatch is
    ///    [`Error::DiskWriteFailure`]; a final reply other than `226`/`426` is [`Error::FtpReply`];
    ///    both arrive wrapped in [`Error::UploadIncomplete`] (below).
    ///
    /// A source larger than [`MAX_TRANSFER_BYTES`](crate::ftps::MAX_TRANSFER_BYTES) is refused
    /// with [`Error::InvalidArgument`] before anything is sent: `download_file` would refuse to
    /// read it back.
    ///
    /// **A source error ends this session.** One that fails, returns no bytes before its
    /// [`len`](UploadSource::len), or returns more than asked for fails the upload mid-transfer,
    /// with the data channel half written and the final reply still owed. The client is poisoned,
    /// and `PrinterClient::ftps()` reconnects.
    ///
    /// **Nothing is deleted after a failure.** Any error after the printer answered `STOR` with
    /// `150` is [`Error::UploadIncomplete`] wrapping the cause: a file may remain at
    /// `remote_path`, and an earlier file there is gone. An error before that (the size limit,
    /// `PASV`, a refused `STOR`) is returned as it is, and the card is unchanged.
    ///
    /// The source is read into one heap buffer of `FTPS_UPLOAD_CHUNK_SIZE` bytes (64 KiB).
    pub async fn upload_from(
        &mut self,
        remote_path: &str,
        source: impl UploadSource,
    ) -> Result<(), Error> {
        self.upload_from_with(remote_path, source, &mut NoHook)
            .await
    }

    /// [`upload_from`](Self::upload_from) that runs `hook` after every chunk is written.
    ///
    /// For `PrinterClient::upload_file`, which keeps its MQTT session alive between chunks
    /// (`.claude/rules/transfer-keepalive.md`). The hook runs after the last chunk too, before the
    /// final reply is awaited.
    pub(crate) async fn upload_from_with(
        &mut self,
        remote_path: &str,
        source: impl UploadSource,
        hook: &mut impl TransferHook,
    ) -> Result<(), Error> {
        let mut accepted = false;
        match self
            .upload_accepting(remote_path, source, hook, &mut accepted)
            .await
        {
            Err(cause) if accepted => Err(Error::upload_incomplete(remote_path, true, cause)),
            result => result,
        }
    }

    /// The upload behind [`upload_from_with`](Self::upload_from_with), setting `accepted` once the printer answered `STOR`.
    async fn upload_accepting(
        &mut self,
        remote_path: &str,
        mut source: impl UploadSource,
        hook: &mut impl TransferHook,
        accepted: &mut bool,
    ) -> Result<(), Error> {
        let total = source.len();
        if total > FTPS_MAX_TRANSFER_BYTES as u64 {
            return Err(Error::InvalidArgument(
                format!(
                    "upload of {total} bytes exceeds the {FTPS_MAX_TRANSFER_BYTES}-byte transfer limit"
                )
                .into(),
            ));
        }
        let mut data_channel = self
            .open_transfer_noting("STOR", remote_path, validate_ftp_path, accepted)
            .await?;

        // One `write_all` per chunk, each with its own fresh write deadline. Any error here
        // leaves the client poisoned: the final reply is still owed.
        let mut buf = vec![0u8; FTPS_UPLOAD_CHUNK_SIZE];
        let mut offset: u64 = 0;
        while offset < total {
            let n = read_next(&mut source, offset, &mut buf).await?;
            let deadline_ms = ftps_deadline_ms(self.timer, FTPS_WRITE_TIMEOUT_SECS);
            write_bounded(data_channel.write_all(&buf[..n]), self.timer, deadline_ms).await?;
            offset += n as u64;
            hook.between_chunks().await;
        }
        let deadline_ms = ftps_deadline_ms(self.timer, FTPS_WRITE_TIMEOUT_SECS);
        write_bounded(data_channel.flush(), self.timer, deadline_ms).await?;

        self.finish_transfer("STOR", data_channel).await?;
        let remote_size = self.get_file_size(remote_path).await?;
        if remote_size == total {
            Ok(())
        } else {
            Err(Error::DiskWriteFailure)
        }
    }

    /// Uploads a binary payload directly to MicroSD card storage.
    ///
    /// A thin wrapper over [`upload_from`](Self::upload_from) with the slice as the source; see
    /// it for the flush, close and `SIZE` behaviour and the transfer limit.
    pub async fn upload_file(&mut self, remote_path: &str, data: &[u8]) -> Result<(), Error> {
        self.upload_from(remote_path, data).await
    }

    /// Downloads the contents of a remote file from MicroSD storage via the RETR command.
    ///
    /// Negotiates a passive data channel, retrieves the binary payload, and returns the raw
    /// bytes. Unconditionally verifies the downloaded length against the `SIZE` command after
    /// transfer completes — a clean `226` reply alone doesn't prove the data channel didn't
    /// close early [REF-FTPS-CONN].
    pub async fn download_file(&mut self, remote_path: &str) -> Result<Vec<u8>, Error> {
        let mut data_channel = self.open_transfer("RETR", remote_path).await?;
        let file_payload = self.read_transfer(&mut data_channel).await?;
        // `426` (the documented P2S/X2D close race) is accepted alongside `226` and both go
        // through the SIZE recheck below, rather than discarding a fully received payload.
        self.finish_transfer("RETR", data_channel).await?;

        // Unconditionally verify the downloaded size via SIZE, mirroring upload_file's
        // symmetric recheck — a clean 226 alone doesn't prove the data channel didn't close
        // early (same failure class documented for P2S/X2D, or any other early-close
        // condition). The control channel was read cleanly here, so this is a plain error,
        // not a poisoning path.
        self.check_downloaded_size(remote_path, file_payload.len() as u64)
            .await?;
        Ok(file_payload)
    }

    /// Downloads a remote file like [`download_file`](Self::download_file), handing each read to `sink` as it arrives, and returns the byte count.
    ///
    /// Nothing is collected, so a file larger than the heap can be written out as it arrives.
    /// The same `SIZE` recheck runs once the transfer ends, so treat what `sink` received as
    /// provisional until this returns `Ok`.
    ///
    /// **An error from `sink` ends this session**, as a full buffer does for
    /// [`download_prefix`](Self::download_prefix): the printer can only be stopped mid-file with
    /// an RST, after which it closes the control connection. The client is left poisoned and
    /// `PrinterClient::ftps()` reconnects. The sink's error is returned. Reaching
    /// [`MAX_TRANSFER_BYTES`](crate::ftps::MAX_TRANSFER_BYTES) stops the transfer the same way.
    ///
    /// # Errors
    ///
    /// As for `download_file`, plus the sink's own error.
    pub async fn download_file_each(
        &mut self,
        remote_path: &str,
        sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        self.download_file_each_with(remote_path, sink, &mut NoHook)
            .await
    }

    /// [`download_file_each`](Self::download_file_each) that runs `hook` after every read `sink` accepted.
    ///
    /// For `PrinterClient::download_file`, which keeps its MQTT session alive between reads
    /// (`.claude/rules/transfer-keepalive.md`). Every full-file streaming read through this client
    /// should use it.
    pub(crate) async fn download_file_each_with(
        &mut self,
        remote_path: &str,
        sink: impl FnMut(&[u8]) -> Result<(), Error>,
        hook: &mut impl TransferHook,
    ) -> Result<u64, Error> {
        let mut data_channel = self.open_transfer("RETR", remote_path).await?;
        let read = read_each_to_eof(
            &mut data_channel,
            self.timer,
            FTPS_READ_TIMEOUT_SECS * 1000,
            FTPS_MAX_TRANSFER_BYTES as u64,
            sink,
            hook,
        )
        .await;
        let total = match read {
            Ok(total) => total,
            // Either way the final reply is still owed, so the client is left poisoned.
            Err(EachStop::Read(e)) => return Err(e),
            Err(EachStop::Stopped(e)) => {
                self.abort_data_channel(data_channel).await;
                return Err(e);
            }
        };
        self.finish_transfer("RETR", data_channel).await?;
        self.check_downloaded_size(remote_path, total).await?;
        Ok(total)
    }

    /// Compares a finished download's byte count with the printer's `SIZE` for the file.
    async fn check_downloaded_size(&mut self, remote_path: &str, read: u64) -> Result<(), Error> {
        let remote_size = self.get_file_size(remote_path).await?;
        if remote_size != read {
            return Err(Error::ProtocolViolation(
                "Downloaded file size does not match remote SIZE (possible truncated transfer)"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Reads the first `buf.len()` bytes of a remote file into `buf`, then stops the transfer.
    ///
    /// Returns the number of bytes read: `buf.len()`, or fewer when the file is shorter. Built for
    /// reading a job's `.3mf` from the front, where Bambu Studio and OrcaSlicer put the plate
    /// images, without transferring the rest of a file that can be tens of MB. The caller owns
    /// `buf`, so it decides where those bytes live.
    ///
    /// **A full `buf` ends this session.** The printer has no `REST` or `ABOR` (both `502` on a
    /// P1S) and answers a FIN on the data channel by sending the rest of the file; only an RST
    /// stops it, after which it closes the control connection too (GitHub issue #629). So once
    /// `buf` is full the data channel ends with an RST ([`RawStreamFactory::abort_on_drop`]), no
    /// further command is sent, and the client is left poisoned
    /// ([`is_poisoned`](Self::is_poisoned)): every later call fails, and `PrinterClient::ftps()`
    /// reconnects. This holds for a file of exactly `buf.len()` bytes too, since its end can't be
    /// seen without reading past it.
    ///
    /// When the file ends before `buf` is full, the transfer completes normally (`226`, or the
    /// `426` [`download_file`](Self::download_file) also accepts) and the session stays usable.
    /// There is no `SIZE` recheck: a partial read has nothing to compare against.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for an empty `buf`, before anything is sent.
    pub async fn download_prefix(
        &mut self,
        remote_path: &str,
        buf: &mut [u8],
    ) -> Result<usize, Error> {
        if buf.is_empty() {
            return Err(Error::InvalidArgument(
                "download_prefix needs a non-empty buffer".into(),
            ));
        }
        let (filled, _) = self
            .download_prefix_until(remote_path, buf, |_| false)
            .await?;
        Ok(filled)
    }

    /// Reads named members from the front of a remote `.3mf` into `buf`, stopping once they're found.
    ///
    /// For a job's plate and pick images: pass names from
    /// [`plate_image_member`](crate::ftps::project::plate_image_member) and
    /// [`pick_image_member`](crate::ftps::project::pick_image_member). Each result is a slice of
    /// `buf` holding that member's bytes, or `None` when the archive's front section has no such
    /// member; see [`front_members`](crate::ftps::project::front_members) for the layout this
    /// relies on. The caller owns `buf`, so it decides where the bytes live and caps how much is
    /// read; a member is never returned cut short.
    ///
    /// The read stops at the end of the last requested member, or the end of the front section,
    /// so `buf` needs room for everything up to there: about 36 KB for plate 1's images on a
    /// typical single-plate file, more for later plates (every plate's `plate_N.png` comes before
    /// any plate's `pick_N.png`).
    ///
    /// **This usually ends the session**, like [`download_prefix`](Self::download_prefix): the
    /// read stops before the end of the file, so the client is left poisoned and
    /// `PrinterClient::ftps()` reconnects.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidArgument`] for an empty `buf` (before anything is sent), or a `buf` too
    ///   small to reach the requested members.
    /// - [`Error::InvalidProjectFile`] when the file isn't the slicers' layout, or ends inside
    ///   its front section.
    /// - Anything [`download_prefix`](Self::download_prefix) returns.
    pub async fn read_front_members<'b, const N: usize>(
        &mut self,
        remote_path: &str,
        buf: &'b mut [u8],
        names: [&str; N],
    ) -> Result<[Option<&'b [u8]>; N], Error> {
        if buf.is_empty() {
            return Err(Error::InvalidArgument(
                "read_front_members needs a non-empty buffer".into(),
            ));
        }
        let capacity = buf.len();
        let (filled, eof) = self
            .download_prefix_until(remote_path, &mut *buf, |read| {
                !matches!(walk_front(read, &names), Ok(Walk::NeedMore))
            })
            .await?;
        let buf: &'b [u8] = buf;
        match walk_front(&buf[..filled], &names)? {
            Walk::Done(found) => Ok(found),
            Walk::NeedMore if eof => Err(Error::InvalidProjectFile(
                "the .3mf ends inside its front section".into(),
            )),
            Walk::NeedMore => Err(Error::InvalidArgument(
                format!(
                    "a {capacity}-byte buffer ends before the requested .3mf members do; pass a larger one"
                )
                .into(),
            )),
        }
    }

    /// Reads the start of a remote `.3mf` into `buf` until its list of plate G-code is complete, returning the bytes and the list.
    ///
    /// The list is [`gcode_plates`](crate::ftps::project::gcode_plates)': exactly one plate
    /// there is the plate being printed. Every plate image comes before the list, so
    /// [`front_members`](crate::ftps::project::front_members) over the returned bytes yields any
    /// plate's images with no second read. About 30–55 KB on the files measured.
    ///
    /// **This usually ends the session**, like [`download_prefix`](Self::download_prefix).
    ///
    /// # Errors
    ///
    /// As [`read_front_members`](Self::read_front_members): [`Error::InvalidArgument`] for an
    /// empty `buf` or one too small to reach the end of the list, and
    /// [`Error::InvalidProjectFile`] for a file the walk can't follow or one that ends inside it.
    pub async fn read_job_prefix<'b>(
        &mut self,
        remote_path: &str,
        buf: &'b mut [u8],
    ) -> Result<JobPrefix<'b>, Error> {
        if buf.is_empty() {
            return Err(Error::InvalidArgument(
                "read_job_prefix needs a non-empty buffer".into(),
            ));
        }
        let capacity = buf.len();
        let (filled, eof) = self
            .download_prefix_until(remote_path, &mut *buf, |read| {
                !matches!(walk_gcode_plates(read), Ok(GcodeWalk::NeedMore))
            })
            .await?;
        let buf: &'b [u8] = buf;
        let bytes = &buf[..filled];
        match walk_gcode_plates(bytes)? {
            GcodeWalk::Done(gcode_plates) => Ok(JobPrefix {
                bytes,
                gcode_plates,
            }),
            GcodeWalk::NeedMore if eof => Err(Error::InvalidProjectFile(
                "the .3mf ends before its list of plate G-code does".into(),
            )),
            GcodeWalk::NeedMore => Err(Error::InvalidArgument(
                format!(
                    "a {capacity}-byte buffer ends before the .3mf's list of plate G-code does; pass a larger one"
                )
                .into(),
            )),
        }
    }

    /// Reads a remote file into `buf` until it fills, the file ends, or `done` returns `true` for the bytes so far.
    ///
    /// Returns the bytes read and whether the file ended. A read that stops before the end
    /// aborts the data channel and poisons the client: see
    /// [`download_prefix`](Self::download_prefix).
    async fn download_prefix_until(
        &mut self,
        remote_path: &str,
        buf: &mut [u8],
        done: impl FnMut(&[u8]) -> bool,
    ) -> Result<(usize, bool), Error> {
        let mut data_channel = self.open_transfer("RETR", remote_path).await?;
        let (filled, eof) = read_prefix_until(
            &mut data_channel,
            buf,
            self.timer,
            FTPS_READ_TIMEOUT_SECS * 1000,
            done,
        )
        .await?;
        if eof {
            self.finish_transfer("RETR", data_channel).await?;
        } else {
            // The final reply is never read, which leaves the client poisoned.
            self.abort_data_channel(data_channel).await;
        }
        Ok((filled, eof))
    }

    /// Creates a directory on the printer's MicroSD storage.
    ///
    /// Accepts `257`, the RFC 959 reply, and `250`, which the printer's own server sends instead
    /// (P1S capture, GitHub issue #613). An existing directory is refused with `550`, as
    /// [`Error::FtpReply`].
    pub async fn create_directory(&mut self, path: &str) -> Result<(), Error> {
        let reply = self.command("MKD", Some(path)).await?;
        expect_reply("MKD", reply, &[FTP_PATHNAME_CREATED, FTP_FILE_ACTION_OK]).map(drop)
    }

    /// Removes an empty directory from the printer's MicroSD storage.
    ///
    /// Idempotent like [`delete_file`](Self::delete_file). A non-empty directory is refused with
    /// [`Error::FtpReply`]; remove its contents first.
    pub async fn remove_directory(&mut self, path: &str) -> Result<(), Error> {
        let reply = self.command("RMD", Some(path)).await?;
        self.finish_removal("RMD", path, reply).await
    }

    /// Resolves a `DELE`/`RMD` reply, accepting `550` only once a listing of the parent shows `path` is gone.
    ///
    /// The printer's server (`BBL-P003`, captured on a P1S, GitHub issue #392) answers `550` with
    /// no text both for a missing target and for one it refuses to remove, such as a non-empty
    /// directory, so the code alone can't say which. On a `550` this lists the parent directory:
    /// no entry named like the target means it is gone (`Ok`), an entry means the removal was
    /// refused, and a failed listing keeps the `550` as the error rather than guessing — unless
    /// the listing broke the connection, whose error is returned instead. Only the `550` path
    /// pays for the extra `LIST`.
    async fn finish_removal(
        &mut self,
        verb: &'static str,
        path: &str,
        reply: (u16, String),
    ) -> Result<(), Error> {
        if reply.0 != FTP_FILE_NOT_FOUND {
            return expect_reply(verb, reply, &[FTP_FILE_ACTION_OK]).map(drop);
        }
        let refused = Error::FtpReply {
            command: verb,
            code: reply.0,
            text: reply.1.into(),
        };
        let Some((parent, name)) = split_parent(path) else {
            return Err(refused);
        };
        // Each line's name column, not parsed entries: the parser drops a line whose date it
        // rejects (a year before 2000, #844), and `list_directory` stops at
        // `FTP_MAX_LISTING_ENTRIES`. Either would make a present entry read as absent, and a
        // refused removal as already done. The parent may start with `-`, which only a path's
        // final segment may not (#843).
        let mut listed = false;
        let result = self
            .list_lines(parent, validate_ftp_parent_path, |line| {
                listed |= listing_line_name(line) == Some(name);
            })
            .await;
        match result {
            Ok(()) if !listed => {
                log::debug!("FTPS {verb} got 550 and {path:?} is not listed: already absent");
                Ok(())
            }
            Ok(()) => Err(refused),
            // A transport failure poisoned the client: surface it, not a 550 that reads as a
            // still-usable session (`.claude/rules/ftps-poisoning.md`).
            Err(e) if self.session.is_poisoned() => Err(e),
            Err(e) => {
                log::debug!("FTPS {verb} got 550 and listing {parent:?} failed: {e:?}");
                Err(refused)
            }
        }
    }

    /// Renames a file or directory on the printer's MicroSD storage.
    ///
    /// Executes the standard FTP two-step rename sequence: `RNFR` (rename from)
    /// followed by `RNTO` (rename to).
    pub async fn rename_file(&mut self, from: &str, to: &str) -> Result<(), Error> {
        // Both paths validated before anything is sent, so an invalid `to` can't strand a
        // pending RNFR.
        validate_ftp_path(to)?;
        let reply = self.command("RNFR", Some(from)).await?;
        expect_reply("RNFR", reply, &[FTP_RENAME_PENDING])?;
        let reply = self.command("RNTO", Some(to)).await?;
        expect_reply("RNTO", reply, &[FTP_FILE_ACTION_OK]).map(drop)
    }

    /// Queries the available capacity of the MicroSD card, in bytes.
    pub async fn get_available_space(&mut self) -> Result<u64, Error> {
        let reply = self.command("AVBL", None).await?;
        let text = expect_reply("AVBL", reply, &[FTP_SIZE_OK])?;
        text.parse::<u64>()
            .map_err(|_| Error::ProtocolViolation("Malformed AVBL numeric response".into()))
    }

    /// Issues `PASV` over control channel and extracts passive connection port details.
    async fn negotiate_passive_port(&mut self) -> Result<u16, Error> {
        let reply = self.command("PASV", None).await?;
        let text = expect_reply("PASV", reply, &[FTP_PASSIVE_MODE])?;
        parse_pasv_port(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::split_parent;

    #[test]
    fn test_split_parent() {
        assert_eq!(split_parent("/model/job.3mf"), Some(("/model", "job.3mf")));
        assert_eq!(
            split_parent("/bambino-392-dir/"),
            Some(("/", "bambino-392-dir"))
        );
        assert_eq!(split_parent("/a/b/c"), Some(("/a/b", "c")));
        // The session never leaves `/`, so a bare name lives there.
        assert_eq!(split_parent("job.3mf"), Some(("/", "job.3mf")));
        assert_eq!(split_parent("/"), None);
        assert_eq!(split_parent(""), None);
    }
}
