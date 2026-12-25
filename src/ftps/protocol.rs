#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use crate::client::transfer_keepalive::TransferHook;
use crate::error::Error;
use crate::io::{
    AsyncIo, Raced, SocketError, TimerProvider, map_embedded_io_error_kind, race, read_chunk,
};

// FTP response codes (RFC 959)
pub(crate) const FTP_GREETING: u16 = 220;
pub(crate) const FTP_TRANSFER_STARTING: u16 = 125;
pub(crate) const FTP_TRANSFER_OPENING: u16 = 150;
pub(crate) const FTP_SIZE_OK: u16 = 213;
pub(crate) const FTP_TRANSFER_COMPLETE: u16 = 226;
pub(crate) const FTP_PASSIVE_MODE: u16 = 227;
pub(crate) const FTP_LOGIN_OK: u16 = 230;
pub(crate) const FTP_FILE_ACTION_OK: u16 = 250;
pub(crate) const FTP_PATHNAME_CREATED: u16 = 257;
pub(crate) const FTP_PASSWORD_NEEDED: u16 = 331;
pub(crate) const FTP_RENAME_PENDING: u16 = 350;
pub(crate) const FTP_TRANSFER_ABORTED: u16 = 426;
pub(crate) const FTP_FILE_NOT_FOUND: u16 = 550;
pub(crate) const FTP_COMMAND_OK: u16 = 200;
/// `500 Syntax error, command unrecognized`: how a trimmed firmware build reports a command
/// it doesn't implement at all. Paired with [`FTP_NOT_IMPLEMENTED`] wherever an optional command
/// (`MDTM`) needs "unsupported" distinguished from "failed".
pub(crate) const FTP_SYNTAX_ERROR: u16 = 500;
/// `502 Command not implemented`: the other reply a trimmed firmware build uses for an
/// unimplemented command. Confirmed on a P1S for `STAT` (see `reference/02_ftps.md` §2.4).
pub(crate) const FTP_NOT_IMPLEMENTED: u16 = 502;

pub(crate) const FTPS_UPLOAD_CHUNK_SIZE: usize = 65536;
pub(crate) const FTPS_DATA_READ_BUF_SIZE: usize = 4096;
pub(crate) const FTPS_PASV_PORT_MULTIPLIER: u16 = 256;
pub(crate) const FTP_MAX_RESPONSE_LINE_BYTES: usize = 4096;
pub(crate) const FTP_MAX_RESPONSE_LINES: usize = 100;
/// Reply-code prefix width in an FTP response line (e.g. `"200"`, `"550"`) — RFC 959 §4.2.
pub(crate) const FTP_REPLY_CODE_LEN: usize = 3;
/// Byte offset immediately after the reply code, where the separator (`' '` or `'-'`) sits.
pub(crate) const FTP_REPLY_SEPARATOR_OFFSET: usize = FTP_REPLY_CODE_LEN;
/// Byte offset where the reply text begins, after the code and its separator.
pub(crate) const FTP_REPLY_TEXT_OFFSET: usize = FTP_REPLY_CODE_LEN + 1;
/// Exclusive upper bound of the ASCII control-character range (space, `0x20`) rejected by
/// `validate_ftp_path` — anything below this is a control character.
pub(crate) const FTP_PATH_CONTROL_CHAR_MAX: u8 = 0x20;
/// The DEL control character (`0x7F`), rejected by `validate_ftp_path` alongside the
/// low control-character range above it.
pub(crate) const FTP_PATH_DEL_CHAR: u8 = 0x7F;
/// Size of each buffered socket read `read_line_raw` issues while scanning for `\n`.
/// Control responses are short ASCII text, so this comfortably holds several lines per read while
/// staying well under `FTP_MAX_RESPONSE_LINE_BYTES`.
pub(crate) const FTP_LINE_READ_CHUNK_SIZE: usize = 512;

/// Login step: no protection buffer (RFC 4217; TLS has no buffer size).
pub(crate) const FTP_CMD_PBSZ: &str = "PBSZ 0";
/// Login step: protect the data channel with TLS (skipped on plaintext-data-channel models).
pub(crate) const FTP_CMD_PROT_PRIVATE: &str = "PROT P";
/// Login step: binary transfers — RFC 959's ASCII default corrupts binary payloads.
pub(crate) const FTP_CMD_TYPE_BINARY: &str = "TYPE I";

/// Maximum bytes of a single FTPS transfer, in either direction; re-exported as [`crate::ftps::MAX_TRANSFER_BYTES`].
///
/// A download (`list_directory`'s listing, `download_file`'s payload) past it aborts with
/// `ProtocolViolation` rather than growing `out` without bound, and `upload_file` refuses a
/// payload past it, so nothing this crate uploads is too large for it to download again.
/// Mirrors `CAMERA_FRAME_MAX_SIZE`'s rationale (`src/camera/binary.rs`) — unbounded allocation on a
/// no_std/Embassy target hits the uncatchable `alloc_error_handler` abort, not a recoverable
/// `Result`. Chosen generously for legitimate large downloads (multi-hundred-MB timelapse videos)
/// while still bounding worst case. Fixed, not yet caller-configurable — unlike camera's
/// `with_max_frame_size`, there is currently no `Ftps` builder to lower this for
/// embedded targets with tighter memory budgets.
pub(crate) const FTPS_MAX_TRANSFER_BYTES: usize = 512 * 1024 * 1024;

/// Per-call wall-clock budget for ordinary control-channel reads (`read_response`/ `read_line_raw`, and each individual read step inside `read_to_eof`) — matches `MQTT_READ_TIMEOUT_SECS`/`CAMERA_READ_TIMEOUT_SECS` for consistency.
/// Ordinary FTP command replies (USER/PASS/PBSZ/PROT/TYPE/SIZE/DELE/MKD/RMD/RNFR/RNTO/AVBL/PASV,
/// and the initial `150`/`125` "opening data connection" replies) are short single/few-line
/// responses that complete quickly under healthy conditions, so a flat per-call budget is
/// appropriate here — unlike the post-transfer confirmation wait below, which needs a much longer
/// allowance for entirely different reasons.
pub(crate) const FTPS_READ_TIMEOUT_SECS: u64 = 30;

/// Per-chunk wall-clock budget for `upload_file`'s data-write loop — the write-side
/// counterpart to `FTPS_READ_TIMEOUT_SECS`. The write loop and final `flush()` had no deadline
/// at all, unlike the STOR negotiation and post-transfer confirmation reads immediately around
/// them; a stalled write would hang forever.
pub(crate) const FTPS_WRITE_TIMEOUT_SECS: u64 = 30;

/// Wall-clock budget for each step of opening a data channel: the dial, then the TLS handshake.
///
/// Each step gets the whole budget. It matches `FTPS_READ_TIMEOUT_SECS`, so a printer slow to
/// handshake is given as long as one slow to reply.
pub(crate) const FTPS_DATA_CONNECT_TIMEOUT_SECS: u64 = 30;

/// Wall-clock budget specifically for the post-transfer confirmation `read_response` call in `list_directory`/`upload_file`/`download_file` (the one waiting for `226`/`426` after the data channel closes).
/// `upload_file`'s own doc comment already documents waiting "up to 300 seconds for the `226`
/// transfer confirmation to print" due to microSD flush latency — that wait is a genuine, entirely
/// silent gap (zero bytes at all, not slow-trickling data), so it needs a long flat deadline rather
/// than benefiting from `read_to_eof`'s per-chunk reset.
pub(crate) const FTPS_TRANSFER_CONFIRM_TIMEOUT_SECS: u64 = 300;

/// Whether `code` is a preliminary (`1xx`) reply, after which the server owes the same command another (RFC 959 §4.2.1).
pub(crate) fn is_preliminary_reply(code: u16) -> bool {
    (100..200).contains(&code)
}

/// Computes an absolute deadline (epoch-ms) `budget_secs` in the future, or `None` if `timer` has no real wall-clock (see `TimerProvider::has_real_clock`) — the same `has_real_clock()`-gated pattern used throughout this crate (`read_exact_packet`, `read_next_frame_with_timer`) so a `DummyTimer`-backed client sees zero behavior change (unbounded reads, exactly as before per-read deadlines existed).
pub(crate) fn ftps_deadline_ms<T: TimerProvider>(timer: &T, budget_secs: u64) -> Option<u64> {
    ftps_deadline_from_ms(timer, budget_secs.saturating_mul(1000))
}

/// Millisecond-budget sibling of [`ftps_deadline_ms`], for the data-channel reads whose budget is already expressed in milliseconds (`read_to_eof`).
/// The `has_real_clock()` gating decision lives here and in nothing else — `read_to_eof` used to
/// re-derive it inline, so a policy change applied to one copy silently left the other behind.
pub(crate) fn ftps_deadline_from_ms<T: TimerProvider>(timer: &T, budget_ms: u64) -> Option<u64> {
    if timer.has_real_clock() {
        Some(timer.now_millis().saturating_add(budget_ms))
    } else {
        None
    }
}

/// Like `crate::io::read_chunk`, but treats a `0`-byte read as legitimate EOF (`Ok(0)`) rather than mapping it to `SocketError::ConnectionReset`.
/// Required for `read_to_eof`: its data transfers signal "transfer complete" via the data-channel
/// socket closing normally (the standard passive-mode end-of-transfer signal) — unlike
/// `read_chunk`'s other callers (MQTT frames, camera frames, and this same module's
/// `read_line_raw`/control-channel replies), none of which expect a legitimate stream closure
/// mid-read, `read_to_eof` must not treat a clean EOF as an error or every successful download
/// would fail.
async fn read_transfer_chunk<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    buf: &mut [u8],
    timer: &T,
    deadline_ms: Option<u64>,
) -> Result<usize, SocketError> {
    let Some(deadline_ms) = deadline_ms else {
        return stream
            .read(buf)
            .await
            .map_err(|e| map_embedded_io_error_kind(embedded_io_async::Error::kind(&e)));
    };

    let remaining_ms = deadline_ms.saturating_sub(timer.now_millis());
    if remaining_ms == 0 {
        return Err(SocketError::TimedOut);
    }

    let read_fut = stream.read(buf);
    let sleep_fut = timer.sleep(core::time::Duration::from_millis(remaining_ms));

    match race(read_fut, sleep_fut).await {
        Raced::Left(Ok(n)) => Ok(n),
        Raced::Left(Err(e)) => Err(map_embedded_io_error_kind(embedded_io_async::Error::kind(
            &e,
        ))),
        Raced::Right(r) => Err(crate::io::deadline_error(r)),
    }
}

/// Sends a formatted ASCII FTP command string cleanly terminated with CRLF boundaries.
///
/// `deadline_ms` bounds the write the same way `read_response` bounds the reply: an absolute
/// epoch-ms deadline from [`ftps_deadline_ms`], or `None` under a `DummyTimer` (unbounded,
/// unchanged behavior). Without it, a printer whose firmware wedges with a full receive window
/// blocked `write_all`/`flush` forever, hanging SIZE/DELE/MKD/RMD/RNFR/AVBL/PASV/QUIT with no
/// upper bound and never reaching the caller's poisoning path.
pub(crate) async fn write_command<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    cmd: &str,
    timer: &T,
    deadline_ms: Option<u64>,
) -> Result<(), Error> {
    // Single write_all call for "cmd\r\n" together — some embedded FTP servers (confirmed live
    // against a P1S) don't correctly reassemble a command line split across two separate writes.
    let mut payload = String::from(cmd);
    payload.push_str("\r\n");

    write_bounded(stream.write_all(payload.as_bytes()), timer, deadline_ms).await?;
    write_bounded(stream.flush(), timer, deadline_ms).await?;

    Ok(())
}

/// Races one control-channel write future against `deadline_ms`, mapping the timeout branch to
/// `SocketError::TimedOut` and a write failure through [`map_embedded_io_error_kind`].
pub(crate) async fn write_bounded<T: TimerProvider, E: embedded_io_async::Error>(
    write_fut: impl core::future::Future<Output = Result<(), E>>,
    timer: &T,
    deadline_ms: Option<u64>,
) -> Result<(), Error> {
    let Some(deadline_ms) = deadline_ms else {
        return write_fut.await.map_err(|e| {
            Error::Network(map_embedded_io_error_kind(embedded_io_async::Error::kind(
                &e,
            )))
        });
    };

    let remaining_ms = deadline_ms.saturating_sub(timer.now_millis());
    if remaining_ms == 0 {
        return Err(Error::Network(SocketError::TimedOut));
    }

    let sleep_fut = timer.sleep(core::time::Duration::from_millis(remaining_ms));
    match race(write_fut, sleep_fut).await {
        Raced::Left(Ok(())) => Ok(()),
        Raced::Left(Err(e)) => Err(Error::Network(map_embedded_io_error_kind(
            embedded_io_async::Error::kind(&e),
        ))),
        Raced::Right(r) => Err(Error::Network(crate::io::deadline_error(r))),
    }
}

/// Reads a line-by-line buffer stream incrementally up to the terminating LF character.
///
/// Buffers socket reads into `fill_buf` and scans in memory for `\n`, only issuing another
/// socket read once the buffered bytes are exhausted (replaces a previous byte-at-a-time
/// `read_exact` loop, which cost one `AsyncIo::read_exact` call, and for TLS-wrapped streams
/// one record-layer round trip, per byte).
///
/// **Leftover-byte carry-over (the correctness hinge for this function):** `fill_buf` holds
/// bytes already pulled off the socket but not yet consumed into a returned line. FTP servers
/// routinely flush multiple lines back-to-back without waiting for the client — both within
/// one multi-line reply (e.g. `LIST`, `STAT`) and across logically separate replies to the
/// same command (e.g. `150` immediately followed by `226`, since nothing requires the server
/// to wait for the client to finish reading `150` first) — so a single socket read can
/// legitimately contain more than one line's worth of bytes, from more than one reply. Any
/// bytes past the first `\n` found in a given fill are left in `fill_buf` untouched rather
/// than discarded — the *next* call to `read_line_raw` consumes them first, before issuing
/// any further socket read. **Callers must pass the same `fill_buf` across every call against
/// a given stream for the life of that stream, not just within one `read_response` call** —
/// see `read_response`'s doc comment for a concrete failure this caused when that scoping was
/// too narrow, and `FtpsClient`'s `control_fill_buf` for how the sole caller now satisfies
/// this (a struct field threaded through every method, not a local per-response variable).
///
/// **Partial-progress persistence on error:** bytes pulled off the socket are never moved into
/// the per-call `line_buf` until a complete line is present in `fill_buf`. A failed read
/// (`.claude/rules/wire-read-deadline.md`'s stall deadline firing mid-line, most importantly)
/// therefore leaves the partial line intact in `fill_buf` for the next call, the same property
/// `FrameReadState` gives MQTT — it does not rely on `.claude/rules/ftps-poisoning.md`'s
/// no-un-poisoning convention to keep the parser in sync.
///
/// Enforces a maximum line length to prevent OOM from malformed server output.
async fn read_line_raw<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    line_buf: &mut Vec<u8>,
    fill_buf: &mut Vec<u8>,
    timer: &T,
    deadline_ms: Option<u64>,
) -> Result<(), Error> {
    line_buf.clear();
    // Bytes at the front of `fill_buf` already scanned for `\n` and known not to contain one.
    // Only an offset is tracked, never a move: the bytes themselves stay in the caller's
    // persistent `fill_buf` until a complete line is available, so an error return (timeout in
    // particular) leaves every byte read so far exactly where the next call will find it.
    let mut scanned = 0usize;
    loop {
        if let Some(pos) = fill_buf[scanned..].iter().position(|&b| b == b'\n') {
            // Found a full line sitting in the leftover buffer — consume only up through the
            // newline; anything after stays in `fill_buf` for the next call.
            line_buf.extend(fill_buf.drain(..=scanned + pos));
            return Ok(());
        }

        // No newline anywhere in `fill_buf`, so all of it belongs to the line being read.
        scanned = fill_buf.len();

        if scanned >= FTP_MAX_RESPONSE_LINE_BYTES {
            return Err(Error::ProtocolViolation(
                "FTP response line exceeds maximum length".into(),
            ));
        }

        let mut chunk = [0u8; FTP_LINE_READ_CHUNK_SIZE];
        let n = read_chunk(stream, &mut chunk, timer, deadline_ms)
            .await
            .map_err(Error::Network)?;
        fill_buf.extend_from_slice(&chunk[..n]);
    }
}

/// Parses multi-line and single-line command channel response arrays returned by FTP servers.
///
/// Under RFC-959, standard command responses take the shape:
/// * Single-Line: `XYZ Response text\r\n`
/// * Multi-Line:
///   ```text
///   XYZ-Header description line\r\n
///    Intermediate content lines\r\n
///   XYZ Termination line\r\n
///   ```
/// Accumulates all response text across lines so multi-line body content (e.g., from STAT)
/// is preserved in the returned string.
///
/// `fill_buf` is `read_line_raw`'s leftover-byte carry buffer (see that function's doc
/// comment). **Callers must pass the same `fill_buf` across every `read_response` call made
/// against a given control-channel stream, for the life of that stream** — not just within
/// one call. A single socket read can pull in bytes belonging to a *later*, logically
/// separate response: FTP servers are not required to wait for the client to finish reading
/// one reply before writing the next (e.g. a server may write `150 ...` and then, without any
/// further input from the client, go on to write the eventual `226 ...` for the same command
/// soon after) — confirmed via `tests/ftps_test.rs::test_ftps_download_file` failing when an
/// earlier version of this function scoped `fill_buf` to a single call: the `150`/`226` pair
/// for one `RETR` arrived in one control-channel read, and scoping the leftover buffer to one
/// `read_response` call silently dropped the buffered `226` bytes, desyncing the next read.
/// `FtpsClient` (`src/ftps/client.rs`) holds its `fill_buf` as a field for exactly this
/// reason, threading it through every method's `read_response` call.
pub(crate) async fn read_response<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    line_buf: &mut Vec<u8>,
    fill_buf: &mut Vec<u8>,
    timer: &T,
    deadline_ms: Option<u64>,
) -> Result<(u16, String), Error> {
    let mut accumulated = String::new();
    let mut lines_read: usize = 0;
    // RFC 959 §4.2 requires tracking the reply's opening code and only treating a
    // later line as the terminator if *both* its separator is ' ' and its code matches this —
    // an intermediate multi-line body line can itself start with a 3-digit-number-plus-space
    // sequence that must not be mistaken for the terminator. `None` until the header line
    // (first line of the reply) has been read.
    let mut header_code: Option<u16> = None;

    loop {
        read_line_raw(stream, line_buf, fill_buf, timer, deadline_ms).await?;
        lines_read += 1;
        if lines_read > FTP_MAX_RESPONSE_LINES {
            return Err(Error::ProtocolViolation(
                "FTP response exceeded maximum line count".into(),
            ));
        }

        let Some(code) = header_code else {
            // No header established yet — this line must establish one (single-line reply,
            // or the opening line of a multi-line reply). A line that can't be parsed as
            // such is skipped rather than treated as body text, matching the prior behavior.
            if line_buf.len() < FTP_REPLY_TEXT_OFFSET {
                log::debug!(
                    "skipping malformed FTP response line ({} bytes)",
                    line_buf.len()
                );
                continue;
            }
            let code_str = match core::str::from_utf8(&line_buf[0..FTP_REPLY_CODE_LEN]) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let code = match code_str.parse::<u16>() {
                Ok(c) => c,
                Err(_) => continue,
            };
            let separator = line_buf[FTP_REPLY_SEPARATOR_OFFSET];

            if separator == b' ' {
                let text = core::str::from_utf8(&line_buf[FTP_REPLY_TEXT_OFFSET..])
                    .unwrap_or("")
                    .trim();
                return Ok((code, text.to_string()));
            } else if separator == b'-' {
                header_code = Some(code);
                let line_text = core::str::from_utf8(&line_buf[FTP_REPLY_TEXT_OFFSET..])
                    .unwrap_or("")
                    .trim();
                accumulated.push_str(line_text);
            } else {
                // A header line whose 4th byte is neither ' ' nor '-' (e.g. "200\r\n",
                // code immediately followed by CRLF with no separator) previously fell through
                // to `continue` and was silently discarded, burning a line out of
                // FTP_MAX_RESPONSE_LINES and eventually surfacing as a generic "exceeded maximum
                // line count" error that obscures the real reply. Treat it as a terminal
                // single-line reply with empty text instead.
                return Ok((code, String::new()));
            }
            continue;
        };

        // Inside a multi-line reply body: only a line starting with the *same* code followed
        // by a space terminates it. A line starting with the same code followed by a hyphen is
        // a continuation line in this parser's supported padded format — its prefix is
        // stripped like the header line's. Anything else (wrong code, or plain free text with
        // no code prefix at all) is body content appended verbatim, per RFC 959 §4.2's warning
        // that intermediate lines aren't required to carry any code prefix.
        let prefix_code = if line_buf.len() >= FTP_REPLY_TEXT_OFFSET {
            core::str::from_utf8(&line_buf[0..FTP_REPLY_CODE_LEN])
                .ok()
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|c| *c == code)
        } else {
            None
        };

        match (prefix_code, line_buf.get(FTP_REPLY_SEPARATOR_OFFSET)) {
            (Some(_), Some(b' ')) => {
                let text = core::str::from_utf8(&line_buf[FTP_REPLY_TEXT_OFFSET..])
                    .unwrap_or("")
                    .trim();
                if !text.is_empty() {
                    accumulated.push('\n');
                    accumulated.push_str(text);
                }
                return Ok((code, accumulated));
            }
            (Some(_), Some(b'-')) => {
                let text = core::str::from_utf8(&line_buf[FTP_REPLY_TEXT_OFFSET..])
                    .unwrap_or("")
                    .trim();
                accumulated.push('\n');
                accumulated.push_str(text);
            }
            _ => {
                let line_text = core::str::from_utf8(line_buf).unwrap_or("").trim_end();
                accumulated.push('\n');
                accumulated.push_str(line_text);
            }
        }
    }
}

/// Extracts the passive port number from a PASV response text.
///
/// Parses the `(IP_1,IP_2,IP_3,IP_4,PORT_1,PORT_2)` tuple and computes
/// the port as `PORT_1 * 256 + PORT_2`.
pub(crate) fn parse_pasv_port(text: &str) -> Result<u16, Error> {
    let start = text
        .find('(')
        .ok_or(Error::ProtocolViolation("Invalid PASV format".into()))?;
    let end = text[start + 1..]
        .find(')')
        .map(|e| e + start + 1)
        .ok_or(Error::ProtocolViolation("Invalid PASV format".into()))?;
    let inner = &text[start + 1..end];
    // Trim each component: a server emitting `(127, 0, 0, 1, 192, 168)` yields `" 192"`, which
    // Rust's integer parser rejects outright (it does not skip leading whitespace). RFC 959
    // doesn't permit the spaces, but the rest of this parser is deliberately lenient, and a
    // hard connection failure is a poor trade for cosmetic strictness.
    let parts = inner.split(',').map(str::trim);

    let mut parts = parts.skip(4);

    let p1 = parts
        .next()
        .and_then(|p| p.parse::<u8>().ok())
        .ok_or(Error::ProtocolViolation(
            "Failed to parse PORT_1 in PASV".into(),
        ))?;
    let p2 = parts
        .next()
        .and_then(|p| p.parse::<u8>().ok())
        .ok_or(Error::ProtocolViolation(
            "Failed to parse PORT_2 in PASV".into(),
        ))?;

    // Each component is one byte (RFC 959), so the product fits `u16` without overflow.
    let port = u16::from(p1) * FTPS_PASV_PORT_MULTIPLIER + u16::from(p2);
    if port == 0 {
        return Err(Error::ProtocolViolation("PASV port value is zero".into()));
    }
    Ok(port)
}

/// Rejects control characters in a path or filename, whichever direction it came from.
///
/// Covers CR/LF/NUL (the command-injection hazard `validate_ftp_path` guards against) plus every
/// other C0 control byte and DEL — non-CR/LF control characters can smuggle ANSI escapes into a
/// filename a caller later prints or logs.
///
/// Split out from [`validate_ftp_path`] because this is the only half that describes an unsafe
/// *name*. The `..` and leading-dash rules describe an unsafe *command argument*, and applying
/// them to server-supplied names in `parse_unix_listing` silently deleted legitimately named
/// files (e.g. `-timelapse.mp4`) from every listing.
pub(crate) fn validate_ftp_path_bytes(path: &str) -> Result<(), Error> {
    if path
        .bytes()
        .any(|b| b < FTP_PATH_CONTROL_CHAR_MAX || b == FTP_PATH_DEL_CHAR)
    {
        return Err(Error::ProtocolViolation(
            "FTP path contains an illegal control character".into(),
        ));
    }
    Ok(())
}

/// [`validate_ftp_path`] without the leading-dash rule, for the parent of a path that passed it.
///
/// A directory starting with `-` is allowed inside a path, so listing it as that path's parent
/// (the existence check after a refused removal, #843) must be allowed too.
pub(crate) fn validate_ftp_parent_path(path: &str) -> Result<(), Error> {
    validate_ftp_path_bytes(path)?;
    if path.split(['/', '\\']).any(|segment| segment == "..") {
        return Err(Error::ProtocolViolation(
            "FTP path contains a '..' path traversal segment".into(),
        ));
    }
    Ok(())
}

/// Validates a caller-supplied FTP path argument before it is interpolated into a command line.
///
/// Every path-taking method on `Ftps` sends `format!("CMD {}", path)` followed by a
/// single trailing CRLF (`write_command`). If `path` itself contains `\r` or `\n`, the bytes
/// written to the control channel contain an embedded line break that the FTP server parses as
/// a *second*, caller/attacker-controlled command — invisible to whoever called the original
/// method. Also rejects NUL (`\0`), which some FTP daemons treat as a string terminator, for
/// the same class of confusion.
pub(crate) fn validate_ftp_path(path: &str) -> Result<(), Error> {
    validate_ftp_parent_path(path)?;
    // Some FTP daemons interpret a leading-dash filename as a flag argument. Only the final
    // segment matters here — a leading-dash directory component earlier in the path is not
    // the same hazard. `.next_back()` alone returns `""` for a trailing-slash path
    // (e.g. "/cache/-dir/"), silently skipping the check on that dash-prefixed final directory
    // component — filter out empty trailing segments first so the real final segment is checked.
    if path
        .split(['/', '\\'])
        .rev()
        .find(|segment| !segment.is_empty())
        .is_some_and(|segment| segment.starts_with('-'))
    {
        return Err(Error::ProtocolViolation(
            "FTP path's final segment must not start with '-'".into(),
        ));
    }
    Ok(())
}

/// Utility capturing passive stream data up to socket EOF bounds.
///
/// `budget_ms` is a *duration*, not an absolute deadline: a fresh absolute deadline is
/// computed from `timer.now_millis() + budget_ms` before every individual read attempt (not
/// once for the whole transfer) — so a truly-stalled connection (zero bytes for `budget_ms`
/// straight) times out, while a slow-but-live transfer that keeps producing at least some
/// bytes every `budget_ms` never does, regardless of the transfer's total duration. This
/// matters here specifically because transfers can legitimately be large (up to
/// `FTPS_MAX_TRANSFER_BYTES`, hundreds of MB) — unlike `read_response`'s fixed per-call
/// deadline, which is fine for short control-channel replies but would falsely reject a
/// large, slow-but-healthy download if applied to the whole transfer at once.
pub(crate) async fn read_to_eof<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    out: &mut Vec<u8>,
    timer: &T,
    budget_ms: u64,
) -> Result<(), Error> {
    read_to_eof_bounded(stream, out, timer, budget_ms, FTPS_MAX_TRANSFER_BYTES).await
}

/// [`read_to_eof`] with an explicit size cap instead of [`FTPS_MAX_TRANSFER_BYTES`].
///
/// Exists so the cap-enforcement test can drive the abort path with a small value: exercising it
/// at the real 512 MiB constant really allocated half a gigabyte (peaking near 1 GiB through
/// `Vec` doubling) on every `cargo test`, pre-commit hook run, and CI job, in parallel with the
/// rest of the suite. Production callers use [`read_to_eof`].
pub(crate) async fn read_to_eof_bounded<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    out: &mut Vec<u8>,
    timer: &T,
    budget_ms: u64,
    max_bytes: usize,
) -> Result<(), Error> {
    let mut chunk = [0u8; FTPS_DATA_READ_BUF_SIZE];
    loop {
        let deadline_ms = ftps_deadline_from_ms(timer, budget_ms);
        match read_transfer_chunk(stream, &mut chunk, timer, deadline_ms).await {
            Ok(0) => break,
            Ok(n) => {
                if out.len() + n > max_bytes {
                    return Err(Error::ProtocolViolation(
                        "FTPS transfer exceeds maximum accepted size".into(),
                    ));
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(e) => return Err(Error::Network(e)),
        }
    }
    Ok(())
}

/// Reads `stream` into `buf` until `buf` is full, the stream ends, or `done` returns `true` for the bytes read so far.
///
/// `done` runs after every read. Returns the bytes read and whether the stream ended (EOF) before
/// `buf` filled or `done` stopped it: when that's `false` the rest of the stream is unread.
///
/// Same per-read deadline as [`read_to_eof`]: `budget_ms` restarts before every read, so only a
/// stall of `budget_ms` with no bytes times out.
pub(crate) async fn read_prefix_until<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    buf: &mut [u8],
    timer: &T,
    budget_ms: u64,
    mut done: impl FnMut(&[u8]) -> bool,
) -> Result<(usize, bool), Error> {
    let mut filled = 0;
    while filled < buf.len() {
        let deadline_ms = ftps_deadline_from_ms(timer, budget_ms);
        match read_transfer_chunk(stream, &mut buf[filled..], timer, deadline_ms).await {
            Ok(0) => return Ok((filled, true)),
            Ok(n) => filled += n,
            Err(e) => return Err(Error::Network(e)),
        }
        if done(&buf[..filled]) {
            break;
        }
    }
    Ok((filled, false))
}

/// Why [`read_each_to_eof`] stopped before the end of the stream.
pub(crate) enum EachStop {
    /// The read failed; the data channel is broken.
    Read(Error),
    /// The sink refused a chunk or the size cap was reached; the rest of the stream is unread.
    Stopped(Error),
}

/// Reads `stream` to EOF, handing each read to `sink` as it arrives, and returns the byte count.
///
/// Holds one `FTPS_DATA_READ_BUF_SIZE` buffer, the same reads [`read_to_eof`] makes, with its
/// per-read deadline. `max_bytes` caps the total like [`read_to_eof_bounded`]'s.
///
/// `hook` runs after every chunk the sink accepted. It lives in this loop rather than in the
/// sink because the sink is a synchronous `FnMut`, which can't await the work a hook does.
pub(crate) async fn read_each_to_eof<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    timer: &T,
    budget_ms: u64,
    max_bytes: u64,
    mut sink: impl FnMut(&[u8]) -> Result<(), Error>,
    hook: &mut impl TransferHook,
) -> Result<u64, EachStop> {
    let mut chunk = [0u8; FTPS_DATA_READ_BUF_SIZE];
    let mut total = 0u64;
    loop {
        let deadline_ms = ftps_deadline_from_ms(timer, budget_ms);
        let n = match read_transfer_chunk(stream, &mut chunk, timer, deadline_ms).await {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) => return Err(EachStop::Read(Error::Network(e))),
        };
        total += n as u64;
        if total > max_bytes {
            return Err(EachStop::Stopped(Error::ProtocolViolation(
                "FTPS transfer exceeds maximum accepted size".into(),
            )));
        }
        sink(&chunk[..n]).map_err(EachStop::Stopped)?;
        hook.between_chunks().await;
    }
}

/// Longest `LIST` line [`read_lines_to_eof`] passes on, in bytes, without its `\n`.
///
/// A real line is the fixed columns (~60 bytes) plus a name of at most 255 bytes on ext4, or 255
/// UTF-16 units (at most 765 UTF-8 bytes) on FAT, so this leaves wide room. It bounds the only
/// buffer `list_directory_each` keeps: a longer line can't be a real entry and is skipped.
pub(crate) const FTP_MAX_LISTING_LINE_BYTES: usize = 4096;

/// What [`read_lines_to_eof`] saw besides the complete lines it handed over.
pub(crate) struct LinesRead {
    /// Total payload bytes read.
    pub(crate) total_bytes: usize,
    /// Whether the payload's last byte was `\n`: `LIST`'s one integrity signal on a `426`.
    pub(crate) ends_on_newline: bool,
    /// The final line when the payload didn't end on `\n`, otherwise empty.
    ///
    /// Held back rather than passed to `on_line`, because whether it is a complete line or a
    /// truncated one depends on the transfer's final reply, which comes after EOF.
    pub(crate) tail: Vec<u8>,
}

/// Reads `stream` to EOF, handing each `\n`-terminated line (without the `\n`) to `on_line` as it arrives.
///
/// Keeps one line buffer, at most `max_line_bytes`; a longer line is logged and skipped whole,
/// never passed on truncated. `max_bytes` caps the total like [`read_to_eof_bounded`]'s, and the
/// per-read deadline is [`read_to_eof`]'s.
pub(crate) async fn read_lines_to_eof<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    timer: &T,
    budget_ms: u64,
    max_line_bytes: usize,
    max_bytes: usize,
    mut on_line: impl FnMut(&[u8]),
) -> Result<LinesRead, Error> {
    let mut chunk = [0u8; FTPS_DATA_READ_BUF_SIZE];
    let mut line = Vec::new();
    // Set once the current line passed `max_line_bytes`; its bytes are dropped up to its `\n`.
    let mut overlong = false;
    let mut total_bytes = 0usize;
    let mut last_byte = None;
    loop {
        let deadline_ms = ftps_deadline_from_ms(timer, budget_ms);
        let n = match read_transfer_chunk(stream, &mut chunk, timer, deadline_ms).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Err(Error::Network(e)),
        };
        total_bytes += n;
        if total_bytes > max_bytes {
            return Err(Error::ProtocolViolation(
                "FTPS transfer exceeds maximum accepted size".into(),
            ));
        }
        last_byte = Some(chunk[n - 1]);

        let mut rest = &chunk[..n];
        while let Some(pos) = rest.iter().position(|&b| b == b'\n') {
            let head = &rest[..pos];
            if overlong {
                // Already logged when it crossed the limit.
            } else if line.len() + head.len() > max_line_bytes {
                log::warn!("Skipping a LIST line longer than {max_line_bytes} bytes");
            } else if line.is_empty() {
                on_line(head);
            } else {
                line.extend_from_slice(head);
                on_line(&line);
            }
            line.clear();
            overlong = false;
            rest = &rest[pos + 1..];
        }
        if !overlong {
            if line.len() + rest.len() > max_line_bytes {
                log::warn!("Skipping a LIST line longer than {max_line_bytes} bytes");
                overlong = true;
                line.clear();
            } else {
                line.extend_from_slice(rest);
            }
        }
    }
    Ok(LinesRead {
        total_bytes,
        ends_on_newline: last_byte == Some(b'\n'),
        tail: line,
    })
}

#[cfg(test)]
mod tests;

// The wall-clock stall tests, which can't be expressed against a virtual clock — see the module's
// own doc comment. Split out so `tests` above stays compilable under `alloc`/`embassy` (#291).
#[cfg(all(test, feature = "tokio"))]
mod tests_tokio;
