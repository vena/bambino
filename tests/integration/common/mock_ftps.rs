//! # Mock FTPS Server
//!
//! Provides deterministic, state-machine driven FTP server fixtures designed to test
//! the `FtpsClient` over in-memory `tokio::io::duplex` streams.
//!
//! Supports multiple test scenarios via separate server functions, each exercising
//! different FTPS protocol paths (happy path, A1 plaintext, AVBL and MDTM replies,
//! download, directory ops, upload/download/LIST error recovery, poisoning). Each drives the
//! control channel through one [`Control`].

use super::client::ACCESS_CODE;
use super::io::DataContainer;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

use bambino::io::TokioIo;

/// The mock server's end of the control channel, and the slot its passive data channels go into.
struct Control {
    stream: DuplexStream,
    buf: Vec<u8>,
    /// `None` for a mock built with [`Control::control_only`]: [`Control::pasv`] then panics
    /// rather than hand the client's data stream to a slot its factory never reads.
    data: Option<DataContainer>,
}

impl Control {
    /// A control channel whose passive data channels are handed to the client through `data`.
    fn new(stream: DuplexStream, data: DataContainer) -> Self {
        Self {
            stream,
            buf: vec![0u8; 1024],
            data: Some(data),
        }
    }

    /// A control channel for a mock that never opens a data channel.
    fn control_only(stream: DuplexStream) -> Self {
        Self {
            stream,
            buf: vec![0u8; 1024],
            data: None,
        }
    }

    /// Reads the next command from the control stream and returns it as a string.
    ///
    /// This single, non-looping `read()` is *not* a safety net against
    /// `write_command`'s single-write-call guarantee regressing back to two writes — under
    /// tokio's cooperative scheduling, two sequential small writes on a `tokio::io::duplex`
    /// normally coalesce into one `.read()` before this task is ever polled, so every test built
    /// on this harness would very likely keep passing even if `write_command` regressed. The
    /// unit test `test_write_command_sends_single_write_call` in `src/ftps/protocol/tests.rs`
    /// is the only thing actually guarding that invariant; don't rely on this helper for it.
    async fn read_cmd(&mut self) -> String {
        let n = self
            .stream
            .read(&mut self.buf)
            .await
            .expect("Failed to read FTP command");
        core::str::from_utf8(&self.buf[..n])
            .expect("FTP command is not valid UTF-8")
            .to_string()
    }

    /// Writes a response line to the control stream.
    async fn respond(&mut self, response: &[u8]) {
        self.stream
            .write_all(response)
            .await
            .expect("Failed to write FTP response");
    }

    /// Reads the next command, asserts it is `cmd`, and answers with `reply`.
    async fn expect(&mut self, cmd: &str, reply: &[u8]) {
        let got = self.read_cmd().await;
        assert_eq!(got, cmd);
        self.respond(reply).await;
    }

    /// Runs the standard handshake (greeting, login, PBSZ, PROT P, TYPE I).
    async fn handshake(&mut self, expect_prot_p: bool) {
        self.handshake_with_greeting(expect_prot_p, b"220 vsFTPd 3.0.3\r\n")
            .await;
    }

    /// [`Control::handshake`] with a caller-supplied greeting.
    ///
    /// Split out so a test can drive a multi-line (`220-`…`220 `) greeting through
    /// `read_response`'s RFC 959 §4.2 continuation handling — every other mock here writes
    /// single-line replies only, so no integration test exercised that path end to end.
    async fn handshake_with_greeting(&mut self, expect_prot_p: bool, greeting: &[u8]) {
        self.respond(greeting).await;

        let cmd = self.read_cmd().await;
        assert!(cmd.starts_with("USER bblp"), "Expected USER bblp");
        self.respond(b"331 Please specify the password.\r\n").await;

        self.expect(
            &format!("PASS {ACCESS_CODE}\r\n"),
            b"230 Login successful.\r\n",
        )
        .await;
        self.expect("PBSZ 0\r\n", b"200 PBSZ set to 0.\r\n").await;
        // PROT P or TYPE I (depending on model)
        if expect_prot_p {
            self.expect("PROT P\r\n", b"200 PROT level set to P.\r\n")
                .await;
        }
        self.expect("TYPE I\r\n", b"200 Switching to Binary mode.\r\n")
            .await;
    }

    /// Handles a PASV negotiation, handing the client end of a fresh data stream to the factory.
    async fn pasv(&mut self) -> DuplexStream {
        let cmd = self.read_cmd().await;
        assert_eq!(cmd, "PASV\r\n");
        self.open_passive().await
    }

    /// Answers a `PASV` already read, handing the client end of a fresh data stream to the factory.
    async fn open_passive(&mut self) -> DuplexStream {
        let (client_data, server_data) = tokio::io::duplex(4096);
        let data = self.data.as_ref().expect(
            "PASV on a control-only mock: build it with Control::new and the factory's container",
        );
        *data.lock().await = Some(TokioIo::new(client_data));

        // Port = 192 * 256 + 168 = 49320
        self.respond(b"227 Entering Passive Mode (127,0,0,1,192,168).\r\n")
            .await;
        server_data
    }

    /// One complete passive transfer from the server: `PASV`, then `cmd` answered with
    /// `opening`, then `data` written and the data channel closed, then `closing`.
    async fn serve_data(&mut self, cmd: &str, opening: &[u8], data: &[u8], closing: &[u8]) {
        let mut server_data = self.pasv().await;
        self.expect(cmd, opening).await;
        server_data.write_all(data).await.expect("data write");
        server_data.flush().await.expect("data flush");
        drop(server_data);
        self.respond(closing).await;
    }

    /// Answers `LIST path` with `lines` as the listing, over a fresh passive data channel.
    async fn serve_listing(&mut self, path: &str, lines: &[u8]) {
        self.serve_data(
            &format!("LIST {path}\r\n"),
            b"150 Here comes directory listing.\r\n",
            lines,
            b"226 Directory send OK.\r\n",
        )
        .await;
    }
}

/// The file [`run_mock_server_any_order`] serves for every `RETR`; its length is every `SIZE` reply.
pub const ANY_ORDER_FILE: &[u8] = b"MOCK_FILE_CONTENT_FOR_DOWNLOAD";

/// Answers whatever commands arrive, in any order, until the client closes the control channel.
///
/// For tests that abandon an operation part-way and then send another command, where a script
/// can't know what comes next. Paths ending in `gone.3mf` get a `550` for `DELE`, and ones ending
/// in `refused.3mf` a `550` for `RNFR`. No two commands the tests send after an abandoned one
/// share a reply with it, so a reply read by the wrong command shows. A data channel the client
/// abandoned is not an error.
pub async fn run_mock_server_any_order(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
    expect_prot_p: bool,
) {
    let mut ctl = Control::new(server_control, data_container);
    ctl.handshake(expect_prot_p).await;

    let mut data = None;
    loop {
        let cmd = ctl.read_cmd().await;
        let cmd = cmd.trim_end();
        let (verb, path) = cmd.split_once(' ').unwrap_or((cmd, ""));
        match verb {
            "" => return,
            "PASV" => data = Some(ctl.open_passive().await),
            "LIST" | "RETR" | "STOR" => {
                let mut channel = data.take().expect("PASV before a transfer");
                ctl.respond(b"150 Opening data connection.\r\n").await;
                // Lets the client read the 150 on its own, before the final reply is there.
                tokio::task::yield_now().await;
                let _ = match verb {
                    "LIST" => {
                        channel
                            .write_all(b"-rw-r--r-- 1 1000 1000 30 Jun 17 12:14 job.3mf\r\n")
                            .await
                    }
                    "RETR" => channel.write_all(ANY_ORDER_FILE).await,
                    _ => channel.read_to_end(&mut Vec::new()).await.map(drop),
                };
                drop(channel);
                ctl.respond(b"226 Transfer complete.\r\n").await;
            }
            "SIZE" => {
                let reply = format!("213 {}\r\n", ANY_ORDER_FILE.len());
                ctl.respond(reply.as_bytes()).await;
            }
            "MDTM" => ctl.respond(b"213 20260617121400\r\n").await,
            "AVBL" => ctl.respond(b"213 107374182400\r\n").await,
            "DELE" | "RMD" if path.ends_with("gone.3mf") => ctl.respond(b"550 \r\n").await,
            "RNFR" if path.ends_with("refused.3mf") => ctl.respond(b"550 \r\n").await,
            "RNFR" => ctl.respond(b"350 Ready for RNTO.\r\n").await,
            "DELE" | "RMD" | "MKD" | "RNTO" => ctl.respond(b"250 Done.\r\n").await,
            other => panic!("unexpected command {other:?}"),
        }
    }
}

/// Primary happy-path mock server: handshake, list, AVBL, SIZE, upload, delete.
pub async fn run_mock_server(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    // LIST
    ctl.serve_data(
        "LIST /model\r\n",
        b"150 Here comes directory listing.\r\n",
        b"-rw-r--r--    1 1000     1000      102400 Jun 17 12:14 job.3mf\r\n",
        b"226 Directory send OK.\r\n",
    )
    .await;

    // AVBL
    ctl.expect("AVBL\r\n", b"213 107374182400\r\n").await;

    // SIZE
    ctl.expect("SIZE /model/job.3mf\r\n", b"213 102400\r\n")
        .await;

    // STOR upload
    let mut server_upload_data = ctl.pasv().await;
    ctl.expect("STOR /model/job.3mf\r\n", b"150 Ok to send data.\r\n")
        .await;

    let mut upload_buf = vec![0u8; 100];
    let bytes_read = server_upload_data
        .read(&mut upload_buf)
        .await
        .expect("upload data read");
    assert_eq!(&upload_buf[..bytes_read], b"MOCK_UPLOAD_DATA");
    drop(server_upload_data);

    ctl.respond(b"226 File receive OK.\r\n").await;

    // Post-upload SIZE verification
    ctl.expect("SIZE /model/job.3mf\r\n", b"213 16\r\n").await;

    // DELE
    ctl.expect(
        "DELE /model/job.3mf\r\n",
        b"250 File deleted successfully.\r\n",
    )
    .await;
}

/// Mock server for upload exercising `upload_file`'s multi-chunk write loop with a payload
/// larger than one `FTPS_UPLOAD_CHUNK_SIZE` (64 KiB).
///
/// `run_mock_server`'s upload capture does a single non-looping `read()` into a
/// fixed 100-byte buffer, and every test payload built on this harness (e.g.
/// `b"MOCK_UPLOAD_DATA"`, 16 bytes) is far under one chunk — so no test ever exercised
/// `upload_file`'s multi-chunk loop past its first iteration. This loops the read until
/// `expected_len` bytes are captured and returns them so the caller can assert content
/// integrity across chunk boundaries — it can't prove how many separate `write_all()` calls
/// produced the bytes (`.claude/rules/wire-framing-hardware-verification.md`: a mock reads a
/// stream regardless of write count), only that the client's offset-tracking loop reassembles
/// a multi-chunk payload correctly end-to-end.
pub async fn run_mock_server_upload_multi_chunk(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
    expected_len: usize,
) -> Vec<u8> {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let mut server_upload_data = ctl.pasv().await;
    ctl.expect("STOR /model/big.bin\r\n", b"150 Ok to send data.\r\n")
        .await;

    let mut received = Vec::with_capacity(expected_len);
    let mut chunk = vec![0u8; 8192];
    while received.len() < expected_len {
        let n = server_upload_data
            .read(&mut chunk)
            .await
            .expect("upload data read");
        assert!(n > 0, "data channel closed before all bytes were received");
        received.extend_from_slice(&chunk[..n]);
    }
    drop(server_upload_data);

    ctl.respond(b"226 File receive OK.\r\n").await;

    ctl.expect(
        "SIZE /model/big.bin\r\n",
        format!("213 {}\r\n", expected_len).as_bytes(),
    )
    .await;

    received
}

/// Mock server for A1 plaintext data channel tests: skips PROT P.
pub async fn run_mock_server_a1_plaintext(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    // A1 handshake: no PROT P
    ctl.handshake(false).await;

    // LIST over plaintext data channel
    ctl.serve_data(
        "LIST /\r\n",
        b"150 Here comes directory listing.\r\n",
        b"drwxr-xr-x    2 1000     1000         4096 Jun 17  2025 cache\r\n",
        b"226 Directory send OK.\r\n",
    )
    .await;
}

/// Mock server for download (RETR) test.
pub async fn run_mock_server_download(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    // RETR download
    ctl.serve_data(
        "RETR /model/job.3mf\r\n",
        b"150 Opening data connection.\r\n",
        b"MOCK_FILE_CONTENT_FOR_DOWNLOAD",
        b"226 Transfer complete.\r\n",
    )
    .await;

    // Post-download SIZE verification
    ctl.expect("SIZE /model/job.3mf\r\n", b"213 30\r\n").await;
}

/// The file [`run_mock_server_download_prefix`] serves: longer than any prefix the tests ask for.
pub const PREFIX_FILE: &[u8] = b"PK\x03\x04Metadata/plate_1.png....then the 3D model and G-code";

/// Mock server for an early-stopped `download_prefix`: RETR with no final reply.
///
/// Mirrors the P1S (GitHub issue #629): once the client resets the data channel the printer
/// closes the control connection, so nothing after `150` is sent and no further command is read.
/// `expect_prot_p` is `false` for the A1's plaintext data channel.
pub async fn run_mock_server_download_prefix(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
    expect_prot_p: bool,
) {
    let mut ctl = Control::new(server_control, data_container);
    ctl.handshake(expect_prot_p).await;

    let mut server_data = ctl.pasv().await;
    ctl.expect(
        "RETR /model/job.3mf\r\n",
        b"150 Opening data connection.\r\n",
    )
    .await;
    server_data
        .write_all(PREFIX_FILE)
        .await
        .expect("data write");
}

/// Appends one `.3mf` entry as the slicers write it: flag bit 3, then a signed data descriptor.
///
/// `method` is the ZIP method recorded (0 stored, 8 deflate); `data` goes in as given, since
/// nothing under test inflates. CRC-32 is computed bitwise here so the tests don't share the
/// library's.
pub fn zip_entry(out: &mut Vec<u8>, name: &str, method: u16, data: &[u8]) {
    let crc = !data.iter().fold(!0u32, |mut crc, &b| {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
        crc
    });
    out.extend_from_slice(b"PK\x03\x04\x14\x00\x08\x08");
    out.extend_from_slice(&method.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(b"PK\x07\x08");
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
}

/// [`zip_entry`] for a stored member.
pub fn stored_entry(out: &mut Vec<u8>, name: &str, data: &[u8]) {
    zip_entry(out, name, 0, data);
}

/// A PNG of `pixels` IDAT bytes: signature, IDAT, IEND (chunk CRCs zeroed).
pub fn test_png(pixels: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(&b"IDAT"[..], pixels), (b"IEND", &[])] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&[0; 4]);
    }
    out
}

/// Mock server for `read_front_members`: `RETR` of `file`, which the client stops reading early.
///
/// Like [`run_mock_server_download_prefix`], nothing follows the `150`. The write is allowed to
/// fail: the data channel holds 4 KiB, so a client that stops reading leaves the rest unsent.
pub async fn run_mock_server_front_members(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
    file: Vec<u8>,
) {
    let mut ctl = Control::new(server_control, data_container);
    ctl.handshake(true).await;

    let mut server_data = ctl.pasv().await;
    ctl.expect(
        "RETR /model/job.3mf\r\n",
        b"150 Opening data connection.\r\n",
    )
    .await;
    let _ = server_data.write_all(&file).await;
}

/// Mock server for a `download_prefix` whose file ends before the buffer fills.
///
/// The transfer completes as a normal `RETR` does, and the session must stay usable: an `AVBL`
/// follows on the same control connection.
pub async fn run_mock_server_download_prefix_short_file(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);
    ctl.handshake(true).await;

    ctl.serve_data(
        "RETR /model/job.3mf\r\n",
        b"150 Opening data connection.\r\n",
        PREFIX_FILE,
        b"226 Transfer complete.\r\n",
    )
    .await;
    ctl.expect("AVBL\r\n", b"213 107374182400\r\n").await;
}

/// Mock server for download (RETR) with a SIZE mismatch (should trigger ProtocolViolation).
pub async fn run_mock_server_download_size_mismatch(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    // RETR download
    // Data channel closes early after only partial content — the client still sees a clean
    // 226 confirmation, but the payload it actually read is shorter than the real file.
    ctl.serve_data(
        "RETR /model/job.3mf\r\n",
        b"150 Opening data connection.\r\n",
        b"MOCK_FILE_CONTENT_FOR_DOWNLOAD",
        b"226 Transfer complete.\r\n",
    )
    .await;

    // SIZE verification — report a larger size than what was actually transferred.
    ctl.expect("SIZE /model/job.3mf\r\n", b"213 99999\r\n")
        .await;
}

/// Mock server for directory operations: MKD, RMD, RNFR/RNTO, and the `550` re-check listing.
pub async fn run_mock_server_dir_ops(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    // MKD, answered the RFC 959 way.
    ctl.expect(
        "MKD /model/subdir\r\n",
        b"257 \"/model/subdir\" created.\r\n",
    )
    .await;

    // MKD, answered the way a P1S's `BBL-P003` server does: a bare `250` (#613).
    ctl.expect("MKD /model/other\r\n", b"250 \r\n").await;

    // RMD
    ctl.expect(
        "RMD /model/subdir\r\n",
        b"250 Directory removed successfully.\r\n",
    )
    .await;

    // RNFR + RNTO
    ctl.expect(
        "RNFR /model/old.3mf\r\n",
        b"350 Ready for destination name.\r\n",
    )
    .await;

    ctl.expect("RNTO /model/new.3mf\r\n", b"250 Rename successful.\r\n")
        .await;

    // RMD of a missing directory: a bare 550, and the parent listing doesn't show it (#392).
    ctl.expect("RMD /model/gone\r\n", b"550 \r\n").await;
    ctl.serve_listing(
        "/model",
        b"drwxr-xr-x    2 1000     1000           0 Jun 17 12:14 other\r\n",
    )
    .await;

    // DELE the printer refuses (a non-empty directory): the same bare 550, but the parent
    // listing still shows the target.
    ctl.expect("DELE /model/full\r\n", b"550 \r\n").await;
    ctl.serve_listing(
        "/model",
        b"drwxr-xr-x    2 1000     1000           0 Jun 17 12:14 full\r\n",
    )
    .await;

    // The same refusal for a target listed as `Feb 29 HH:MM`, a day no non-leap year has (#644).
    ctl.expect("DELE /model/leap\r\n", b"550 \r\n").await;
    ctl.serve_listing(
        "/model",
        b"drwxr-xr-x    2 1000     1000           0 Feb 29 12:14 leap\r\n",
    )
    .await;

    // And for a target whose date the listing parser rejects, so it drops the line (#844).
    ctl.expect("RMD /model/old\r\n", b"550 \r\n").await;
    ctl.serve_listing(
        "/model",
        b"drwxr-xr-x    2 1000     1000           0 Jan  1  1969 old\r\n",
    )
    .await;

    // A missing file under a directory whose name starts with `-`: the parent is still listed (#843).
    ctl.expect("DELE /-dir/gone.3mf\r\n", b"550 \r\n").await;
    ctl.serve_listing("/-dir", b"").await;

    // The same directory named relatively: `LIST -dir` could be read as options.
    ctl.expect("DELE -dir/kept.3mf\r\n", b"550 \r\n").await;
    ctl.serve_listing(
        "/-dir",
        b"-rw-r--r--    1 1000     1000           1 Jun 17 12:14 kept.3mf\r\n",
    )
    .await;

    // A caller's own listing of a relative path under it is rooted the same way.
    ctl.serve_listing("/-dir/sub", b"").await;
}

/// Mock server for `get_available_space()` when AVBL is unsupported.
///
/// There is no STAT fallback: real Bambu firmware (P1S capture)
/// responds to `STAT` with `502 Command not implemented`, so the fallback was dead code. The
/// client must now surface `Err(Error::FtpReply)` directly off the failed `AVBL` reply,
/// without ever sending `STAT`.
pub async fn run_mock_server_avbl_unsupported(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    // AVBL — unsupported, no STAT fallback follows.
    ctl.expect("AVBL\r\n", b"500 Syntax error, command unrecognized.\r\n")
        .await;
}

/// Mock server for `modification_time()` (`MDTM`) success — a well-formed `213 YYYYMMDDHHMMSS`
/// reply.
pub async fn run_mock_server_mdtm_success(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    ctl.expect("MDTM /model/job.3mf\r\n", b"213 20230415101530\r\n")
        .await;
}

/// Mock server for `modification_time()` when the firmware doesn't implement `MDTM` (`500`).
pub async fn run_mock_server_mdtm_unsupported(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    ctl.expect(
        "MDTM /model/job.3mf\r\n",
        b"500 Syntax error, command unrecognized.\r\n",
    )
    .await;
}

/// Mock server for `modification_time()` on an absent file (`550`).
pub async fn run_mock_server_mdtm_not_found(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    ctl.expect(
        "MDTM /model/gone.3mf\r\n",
        b"550 Failed to get modification time.\r\n",
    )
    .await;
}

/// Mock server for `modification_time()` with a malformed `213` body (not `YYYYMMDDHHMMSS`).
pub async fn run_mock_server_mdtm_malformed(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    ctl.expect("MDTM /model/job.3mf\r\n", b"213 not-a-timestamp\r\n")
        .await;
}

/// Mock server for upload with 426 (TLS 1.3 close race) + SIZE recovery.
///
/// `expected_len` is the caller's independently-known payload length, and the SIZE reply is
/// derived from it — not from the byte count this mock happened to read. Echoing the observed
/// count made the client's post-426 SIZE recheck tautological: a client bug that truncated the
/// upload would have been confirmed "correct" by a SIZE reply that shrank to match it. That
/// recheck is what `src/ftps/CLAUDE.md` cites to justify the fail-open
/// `allow_unverified_tls_1_2` opt-out, so the test proving it has to be able to fail.
pub async fn run_mock_server_upload_426_recovery(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
    expected_len: usize,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    // STOR upload
    let mut server_upload_data = ctl.pasv().await;
    ctl.expect("STOR /model/job.3mf\r\n", b"150 Ok to send data.\r\n")
        .await;

    // Loop until the full expected payload arrives, like run_mock_server_upload_multi_chunk:
    // a single read can return a short chunk, which the old single-read version silently
    // accepted as the whole upload.
    let mut received = 0usize;
    let mut chunk = vec![0u8; 8192];
    while received < expected_len {
        let n = server_upload_data
            .read(&mut chunk)
            .await
            .expect("upload data read");
        assert!(n > 0, "data channel closed before all bytes were received");
        received += n;
    }
    drop(server_upload_data);

    // Return 426 (TLS 1.3 close race) instead of 226
    ctl.respond(b"426 Failure reading network stream.\r\n")
        .await;

    // SIZE verification — report the independently-known length, not the observed count.
    let cmd = ctl.read_cmd().await;
    assert!(cmd.starts_with("SIZE "));
    ctl.respond(format!("213 {}\r\n", expected_len).as_bytes())
        .await;
}

/// Mock server for upload with 426 + SIZE mismatch (should trigger DiskWriteFailure).
pub async fn run_mock_server_upload_size_mismatch(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    // STOR upload
    let mut server_upload_data = ctl.pasv().await;
    ctl.expect("STOR /model/job.3mf\r\n", b"150 Ok to send data.\r\n")
        .await;

    let mut upload_buf = vec![0u8; 100];
    let _bytes_read = server_upload_data
        .read(&mut upload_buf)
        .await
        .expect("upload data read");
    drop(server_upload_data);

    // Return 426 (TLS close race)
    ctl.respond(b"426 Failure reading network stream.\r\n")
        .await;

    // SIZE verification — report WRONG size (truncated write)
    let cmd = ctl.read_cmd().await;
    assert!(cmd.starts_with("SIZE "));
    ctl.respond(b"213 0\r\n").await;
}

/// Mock server for the data-channel desync regression test
/// (`ftps_test.rs::test_ftps_data_channel_failure_poisons_client`).
///
/// Sends the `150` reply for a `LIST` command and then stops — it deliberately never sends the
/// matching `226`. The test pairs this with a `TlsConnector` that fails the data-channel
/// connect, so the client is expected to poison itself and return before ever trying to read a
/// final reply that will never arrive; if it instead ignored the failure and tried to read the
/// control channel again, that read would hang forever against this mock.
pub async fn run_mock_server_data_channel_failure(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let _server_data = ctl.pasv().await;
    ctl.expect("LIST /model\r\n", b"150 Here comes directory listing.\r\n")
        .await;
    // Intentionally no matching 226 — the client's TLS connector fails the data-channel connect
    // before it would ever consume this reply.
}

/// Mock server for a data-channel write failure during `STOR`: sends the `150` reply, then
/// drains the data channel until the client drops it, and never sends a final reply. Paired
/// with a connector whose data stream fails its writes or flush, so the client returns before
/// reading that reply. Draining keeps the data channel open while the client writes, so a
/// write that is meant to pass through doesn't fail on a closed pipe instead.
pub async fn run_mock_server_upload_data_failure(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let mut server_data = ctl.pasv().await;
    ctl.expect("STOR /model/job.3mf\r\n", b"150 Ok to send data.\r\n")
        .await;

    let mut drain = [0u8; 1024];
    while matches!(server_data.read(&mut drain).await, Ok(n) if n > 0) {}
}

/// Mock server for the single-reply-command poisoning regression test.
///
/// Reads the `DELE` command and then drops the control stream without ever replying — the
/// client's `read_response` sees a clean 0-byte read, which `read_chunk` maps to
/// `SocketError::ConnectionReset` immediately (no 30s timeout wait needed for this test).
pub async fn run_mock_server_dele_connection_drop(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    let cmd = ctl.read_cmd().await;
    assert_eq!(cmd, "DELE /model/job.3mf\r\n");
    // Drop the stream instead of responding.
}

/// Mock server for a `DELE` answered `550` whose parent re-check listing loses the connection.
///
/// Drops the control stream on the `PASV` that opens the listing, so the client is poisoned
/// mid-`delete_file` (#392).
pub async fn run_mock_server_dele_550_listing_drop(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    ctl.expect("DELE /model/job.3mf\r\n", b"550 \r\n").await;

    let cmd = ctl.read_cmd().await;
    assert_eq!(cmd, "PASV\r\n");
    // Drop the stream instead of responding.
}

/// Mock server for the `PASV`-step coverage gap (issue #261): reads `PASV` and then drops the
/// control stream without replying. A transport failure *during* the PASV exchange must poison
/// the client, the way every other control-channel transport failure does — every existing
/// poisoning test exercises a command issued *after* PASV already succeeded, so
/// `negotiate_passive_port`'s own calls to the poisoning helpers were never covered.
pub async fn run_mock_server_pasv_connection_drop(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    let cmd = ctl.read_cmd().await;
    assert_eq!(cmd, "PASV\r\n");
    // Drop the stream instead of responding.
}

/// Mock server for the other half of issue #261: `PASV` is answered, but with a rejection code
/// rather than `227`. The control channel is still perfectly in sync, so this must surface as a
/// `ProtocolViolation` *without* poisoning the client — the asymmetry with the drop case above
/// is the thing worth pinning.
pub async fn run_mock_server_pasv_rejected(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    ctl.expect("PASV\r\n", b"425 Can't open data connection.\r\n")
        .await;

    // The client is not poisoned, so it may legitimately issue a follow-up command; answer it
    // so the assertion under test is the client's own state, not a second transport failure.
    ctl.expect("AVBL\r\n", b"213 1024000\r\n").await;
}

/// Mock server for the regression test: a transport failure between `rename_file`'s two-step
/// `RNFR`/`RNTO` sequence must poison the client the same way a single-reply command's failure
/// already does. Acks `RNFR` normally, then drops the connection instead of responding to
/// `RNTO`.
pub async fn run_mock_server_rnto_connection_drop(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    ctl.expect(
        "RNFR /model/old.3mf\r\n",
        b"350 Ready for destination name.\r\n",
    )
    .await;

    let cmd = ctl.read_cmd().await;
    assert_eq!(cmd, "RNTO /model/new.3mf\r\n");
    // Drop the stream instead of responding.
}

/// Mock server for the regression test: `LIST`'s transfer-confirmation read must accept `426`
/// (the documented P2S/X2D TLS 1.3 close race [REF-FTPS-CONN]) the same way upload/download
/// already do — upload/download both have a dedicated 426-recovery test; LIST did not.
pub async fn run_mock_server_list_426_recovery(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let mut server_data = ctl.pasv().await;
    ctl.expect("LIST /model\r\n", b"150 Here comes directory listing.\r\n")
        .await;
    server_data
        .write_all(b"-rw-r--r--    1 1000     1000      102400 Jun 17 12:14 job.3mf\r\n")
        .await
        .expect("LIST data write");
    server_data.flush().await.expect("LIST data flush");
    drop(server_data);
    // 426 instead of 226 — the TLS 1.3 close race, tolerated the same as upload/download.
    ctl.respond(b"426 Connection closed; transfer aborted.\r\n")
        .await;
}

/// Mock server for the regression test: a `426` on `LIST` whose listing was cut mid-line.
///
/// The 426 tolerance exists for the P2S/X2D TLS 1.3 close race, but unlike upload/download it has
/// no `SIZE` recheck behind it — a data channel closing early yields a listing truncated mid-line,
/// `parse_unix_listing` drops the truncated tail as just another malformed line, and the caller
/// silently gets a short file list. The final line here ends without a terminator, which is the
/// signal `list_directory` now rejects.
pub async fn run_mock_server_list_426_truncated(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let mut server_data = ctl.pasv().await;
    ctl.expect("LIST /model\r\n", b"150 Here comes directory listing.\r\n")
        .await;
    server_data
        .write_all(
            b"-rw-r--r--    1 1000     1000      102400 Jun 17 12:14 job.3mf\r\n\
              -rw-r--r--    1 1000     1000      512 Jun 17 12:1",
        )
        .await
        .expect("LIST data write");
    server_data.flush().await.expect("LIST data flush");
    drop(server_data);
    ctl.respond(b"426 Connection closed; transfer aborted.\r\n")
        .await;
}

/// Mock server for the regression test: a `426` on `LIST` with **zero** data bytes delivered.
///
/// vsFTPd reports a genuinely empty directory as `226` + zero bytes, so a 426 with an empty
/// payload means the data channel died before delivering anything — accepting it would map a
/// failed transfer onto "empty directory", the exact silent-truncation class the framing guard
/// exists to catch.
pub async fn run_mock_server_list_426_empty(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let server_data = ctl.pasv().await;
    ctl.expect("LIST /model\r\n", b"150 Here comes directory listing.\r\n")
        .await;
    // No data bytes at all — the data channel dies before delivering anything.
    drop(server_data);
    ctl.respond(b"426 Connection closed; transfer aborted.\r\n")
        .await;
}

/// Mock server for the regression test: a listing carrying one valid line and one
/// non-UTF-8 filename (a Latin-1 byte on a FAT microSD). The whole listing completes
/// normally (`226`), so only the per-line decoding is under test.
pub async fn run_mock_server_list_non_utf8_line(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let mut server_data = ctl.pasv().await;
    ctl.expect("LIST /model\r\n", b"150 Here comes directory listing.\r\n")
        .await;
    server_data
        .write_all(b"-rw-r--r--    1 1000     1000      102400 Jun 17 12:14 job.3mf\r\n")
        .await
        .expect("LIST data write");
    // 0xE9 is not valid UTF-8 on its own; the whole line must be skipped, not fail the LIST.
    server_data
        .write_all(b"-rw-r--r--    1 1000     1000      512 Jun 17 12:15 caf\xE9.3mf\r\n")
        .await
        .expect("LIST data write");
    server_data.flush().await.expect("LIST data flush");
    drop(server_data);
    ctl.respond(b"226 Transfer complete.\r\n").await;
}

/// Mock server for the regression test: `LIST`'s *initial* write/read (the `150`/`125`
/// negotiation, before the data-transfer window the single-reply-command case already covered) must
/// poison the client on failure too. Drops the control stream right after reading the `LIST`
/// command, before ever sending a `150`/`125` reply.
pub async fn run_mock_server_list_connection_drop(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let _server_data = ctl.pasv().await;
    let cmd = ctl.read_cmd().await;
    assert_eq!(cmd, "LIST /model\r\n");
    // Drop the stream instead of responding.
}

/// Mock server for the regression test: `download_file`'s confirmation-read handling
/// must accept `426` (the documented P2S/X2D TLS 1.3 close race [REF-FTPS-CONN]) and fall
/// through to the SIZE recheck, symmetric with `upload_file`'s existing 426 handling —
/// previously RETR treated 426 as an unconditional hard failure.
pub async fn run_mock_server_download_426_recovery(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let mut server_download_data = ctl.pasv().await;
    ctl.expect(
        "RETR /model/job.3mf\r\n",
        b"150 Opening data connection.\r\n",
    )
    .await;

    let payload = b"TEST_DATA";
    server_download_data
        .write_all(payload)
        .await
        .expect("download data write");
    drop(server_download_data);

    // Return 426 (TLS 1.3 close race) instead of 226 — the payload was already fully sent.
    ctl.respond(b"426 Failure reading network stream.\r\n")
        .await;

    // SIZE verification — report size matches, so download_file should still succeed.
    let cmd = ctl.read_cmd().await;
    assert!(cmd.starts_with("SIZE "));
    ctl.respond(format!("213 {}\r\n", payload.len()).as_bytes())
        .await;
}

/// Mock server whose greeting is a multi-line `220-`…`220 ` reply written in one `write_all`.
///
/// Every other mock here writes one complete single-line reply per command, so `read_response`'s
/// multi-line continuation handling (`FTP_MAX_RESPONSE_LINES`, the header-code terminator rule)
/// was only ever covered by unit tests over an in-memory reader, never through a real socket and
/// the client's own `control_fill_buf`. Ends with QUIT so the caller can assert a clean session.
pub async fn run_mock_server_multiline_greeting(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake_with_greeting(
        true,
        b"220-vsFTPd 3.0.3\r\n220-Bambu Lab storage service\r\n220 Ready.\r\n",
    )
    .await;

    ctl.expect("QUIT\r\n", b"221 Goodbye.\r\n").await;
}

/// Mock server for RETR whose `150` and `226` replies are written in a *single* `write_all`.
///
/// `read_response`'s doc credits `test_ftps_download_file` with catching the `fill_buf`-scoping
/// desync, but that test only reproduces the coalescing because the mock's two back-to-back
/// writes happen not to yield to the client task in between — nothing forces it, so the same
/// regression could slip through under a different runtime or a small reordering. Here the two
/// replies are unavoidably one socket read, so the second `read_response` *must* come from the
/// carried-over leftover bytes.
pub async fn run_mock_server_download_coalesced_replies(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
) {
    let mut ctl = Control::new(server_control, data_container);

    ctl.handshake(true).await;

    let mut server_data = ctl.pasv().await;
    let cmd = ctl.read_cmd().await;
    assert_eq!(cmd, "RETR /model/job.3mf\r\n");

    let payload = b"MOCK_FILE_CONTENT_FOR_DOWNLOAD";
    server_data
        .write_all(payload)
        .await
        .expect("RETR data write");
    server_data.flush().await.expect("RETR data flush");
    drop(server_data);

    // Both replies in one write: not two writes that merely tend to coalesce.
    ctl.respond(b"150 Opening data connection.\r\n226 Transfer complete.\r\n")
        .await;

    ctl.expect(
        "SIZE /model/job.3mf\r\n",
        format!("213 {}\r\n", payload.len()).as_bytes(),
    )
    .await;
}

/// One step of a [`run_script`] session, after the handshake.
pub enum Step {
    /// Reads the command line (without `\r\n`) and answers with the reply line (without `\r\n`).
    Expect(String, String),
    /// Answers `LIST path` with the listing.
    List(String, Vec<u8>),
    /// Answers `RETR path` with the whole file and `226`.
    Retr(String, Vec<u8>),
    /// Answers `RETR path` with the file and sends nothing more, as a P1S does once the client
    /// resets the data channel (#629): the session ends here. The write may fail: a client that
    /// stops reading early, as a front-of-file read does, leaves the rest unsent.
    RetrStopped(String, Vec<u8>),
    /// [`Step::RetrStopped`] that writes the file in 1 KiB pieces and counts the bytes accepted.
    ///
    /// A test can see how far into the file the client read before it reset the data channel.
    /// The counter runs ahead of the client by what the channel buffers (4 KiB) and one piece.
    RetrCounted(
        String,
        Vec<u8>,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ),
    /// Accepts `STOR path` of exactly this many bytes, answering `226`.
    Stor(String, usize),
    /// Answers `RETR path` with `550`, as for a file that isn't there.
    RetrMissing(String),
    /// Answers `LIST path` with `550`, as for a directory that isn't there.
    ListMissing(String),
    /// Accepts `STOR path` and reads the data channel until the client closes it, answering
    /// nothing more: the client gave up mid-transfer, so no `226` is owed.
    StorAbandoned(String),
    /// Answers `STOR path` with this reply (for example `553`), opening no transfer.
    StorRefused(String, String),
    /// Tells the test the script got this far, reading and writing nothing.
    Notify(tokio::sync::oneshot::Sender<()>),
    /// Waits for the test's signal before the next step, reading and writing nothing.
    WaitFor(tokio::sync::oneshot::Receiver<()>),
}

impl Step {
    /// [`Step::Expect`] from string slices.
    pub fn expect(cmd: &str, reply: &str) -> Self {
        Self::Expect(cmd.to_string(), reply.to_string())
    }
}

/// Runs the handshake, then `steps` in order, over one control channel.
///
/// Panics (failing the awaiting test) on any command the script didn't expect.
pub async fn run_script(
    server_control: tokio::io::DuplexStream,
    data_container: DataContainer,
    steps: Vec<Step>,
) {
    let mut ctl = Control::new(server_control, data_container);
    ctl.handshake(true).await;
    for step in steps {
        match step {
            Step::Expect(cmd, reply) => {
                ctl.expect(&format!("{cmd}\r\n"), format!("{reply}\r\n").as_bytes())
                    .await;
            }
            Step::List(path, lines) => ctl.serve_listing(&path, &lines).await,
            Step::Notify(signal) => signal.send(()).expect("the test stopped listening"),
            Step::WaitFor(signal) => signal.await.expect("the test dropped the signal"),
            Step::Retr(path, data) => {
                ctl.serve_data(
                    &format!("RETR {path}\r\n"),
                    b"150 Opening data connection.\r\n",
                    &data,
                    b"226 Transfer complete.\r\n",
                )
                .await;
            }
            Step::ListMissing(path) => {
                let _server_data = ctl.pasv().await;
                ctl.expect(
                    &format!("LIST {path}\r\n"),
                    b"550 Failed to change directory.\r\n",
                )
                .await;
            }
            Step::RetrMissing(path) => {
                let _server_data = ctl.pasv().await;
                ctl.expect(&format!("RETR {path}\r\n"), b"550 Failed to open file.\r\n")
                    .await;
            }
            Step::RetrStopped(path, data) => {
                let mut server_data = ctl.pasv().await;
                ctl.expect(
                    &format!("RETR {path}\r\n"),
                    b"150 Opening data connection.\r\n",
                )
                .await;
                let _ = server_data.write_all(&data).await;
                return;
            }
            Step::RetrCounted(path, data, written) => {
                let mut server_data = ctl.pasv().await;
                ctl.expect(
                    &format!("RETR {path}\r\n"),
                    b"150 Opening data connection.\r\n",
                )
                .await;
                for piece in data.chunks(1024) {
                    if server_data.write_all(piece).await.is_err() {
                        break;
                    }
                    written.fetch_add(piece.len(), std::sync::atomic::Ordering::SeqCst);
                }
                return;
            }
            Step::StorAbandoned(path) => {
                let mut server_data = ctl.pasv().await;
                ctl.expect(&format!("STOR {path}\r\n"), b"150 Ok to send data.\r\n")
                    .await;
                let mut sink = Vec::new();
                let _ = server_data.read_to_end(&mut sink).await;
                return;
            }
            Step::StorRefused(path, reply) => {
                let _server_data = ctl.pasv().await;
                ctl.expect(
                    &format!("STOR {path}\r\n"),
                    format!("{reply}\r\n").as_bytes(),
                )
                .await;
            }
            Step::Stor(path, len) => {
                let mut server_data = ctl.pasv().await;
                ctl.expect(&format!("STOR {path}\r\n"), b"150 Ok to send data.\r\n")
                    .await;
                let mut received = vec![0u8; len];
                server_data
                    .read_exact(&mut received)
                    .await
                    .expect("upload data read");
                // The client closes the data channel after the last byte; nothing may follow.
                let mut extra = Vec::new();
                server_data
                    .read_to_end(&mut extra)
                    .await
                    .expect("upload data drain");
                assert!(
                    extra.is_empty(),
                    "STOR {path} sent {} bytes past the expected {len}",
                    extra.len()
                );
                drop(server_data);
                ctl.respond(b"226 File receive OK.\r\n").await;
            }
        }
    }
}

/// Mock server for disconnect (QUIT) test.
pub async fn run_mock_server_disconnect(server_control: tokio::io::DuplexStream) {
    let mut ctl = Control::control_only(server_control);

    ctl.handshake(true).await;

    // QUIT
    ctl.expect("QUIT\r\n", b"221 Goodbye.\r\n").await;
}
