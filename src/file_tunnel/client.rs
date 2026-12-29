//! A connected port-6000 file tunnel session [REF-FILESVC].

#[cfg(not(feature = "std"))]
use alloc::{format, string::String, vec, vec::Vec};

use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};

use crate::client::transfer_keepalive::{NoHook, TransferHook};
use crate::error::Error;
use crate::ftps::protocol::{FTPS_TRANSFER_CONFIRM_TIMEOUT_SECS, ftps_deadline_ms, write_bounded};
use crate::identity::PrinterIdentity;
use crate::io::{AsyncIo, TimerProvider, TlsConnector, read_chunk, with_deadline};
use crate::upload::{UploadSource, read_next};

use super::protocol::{
    self as p, DownloadReply, DownloadReq, Envelope, FileDelReq, FrameHeader, ListInfoReply,
    ListInfoReq, MediaAbilityReply, MediaAbilityReq, MemDownloadStatus, ProjectFileParam,
    SubFileReply, SubFileReq, TaskCancelReq, UploadChunkReq, UploadInitReply, UploadInitReq, cmd,
    result,
};
use super::{FileKind, TunnelFile};

/// A reply body the client doesn't read, for [`FileTunnelClient::single_reply`]'s `Default` bound.
#[derive(Default)]
struct IgnoredAnyDefault;

impl<'de> serde::Deserialize<'de> for IgnoredAnyDefault {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        IgnoredAny::deserialize(d).map(|_| Self)
    }
}

/// Wall-clock budget for each handshake reply: the login ack and the setup reply.
///
/// Studio gives the whole tunnel connect 8 s before falling back to FTPS
/// (`SendToPrinterDialog::GetConnection`). A printer that doesn't serve the tunnel sends nothing at
/// all, so this timeout is what detects it; the P1S would otherwise hold the connection 60 s.
pub(crate) const FILE_TUNNEL_HANDSHAKE_TIMEOUT_SECS: u64 = 8;
/// Wall-clock budget for a request's reply after the handshake, matching the other channels' 30 s.
///
/// It covers the whole wait for a single reply, and each frame of a streamed one (`FrameDeadline`).
pub(crate) const FILE_TUNNEL_READ_TIMEOUT_SECS: u64 = 30;
/// Wall-clock budget for the whole wait between an upload's last chunk and its final reply.
///
/// The printer may say nothing while it flushes the file to storage and checks its MD5, as it does
/// over FTPS, so this is FTPS's budget (#851). How long a printer takes is unmeasured. The other
/// clients allow more than the 30 s of an ordinary read too:
///
/// - BambuStudio's `SendToPrinterDialog::UploadFileProgressCallback` restarts a 200 s timer
///   (`timeout_period`) at a progress of exactly 99, and any other progress stops it. When it
///   fires there it only shows an error. What the closed plugin itself allows is unknown.
/// - open-bamboo-networking's `run_chunked_upload` sets a 120 s timeout on each socket operation.
pub(crate) const FILE_TUNNEL_UPLOAD_CONFIRM_TIMEOUT_SECS: u64 = FTPS_TRANSFER_CONFIRM_TIMEOUT_SECS;
/// Wall-clock budget for writing one frame, and for the TLS close at disconnect.
pub(crate) const FILE_TUNNEL_WRITE_TIMEOUT_SECS: u64 = 30;
/// Frames skipped while waiting for one reply (notifies, stale replies) before the session is declared desynced.
const MAX_SKIPPED_FRAMES: usize = 64;
/// Frames skipped, per reply read, because their `sequence` belongs to a cancelled stream or to a
/// cancel's own reply: the cancelled stream's in-flight fragments can be many. Counted apart from
/// [`MAX_SKIPPED_FRAMES`].
const CANCEL_MAX_SKIPPED_FRAMES: usize = 256;
/// Most stale sequences remembered at once; the oldest is dropped when a new one would exceed it.
const MAX_STALE_SEQUENCES: usize = 16;
/// `mem:/` index of a member of the running job's `.3mf` (Studio's `PrinterFileSystem::GetPickImage`).
pub(crate) const MEM_PROJECT_FILE_INDEX: u32 = 16;
/// The command name a running-job member read reports in its errors.
const MEM_DOWNLOAD_COMMAND: &str = "FILE_DOWNLOAD mem:/16";
/// Largest frame accepted during the handshake: the login ack is 4 bytes and the setup reply a short JSON object.
const HANDSHAKE_MAX_FRAME_PAYLOAD: usize = 1024;

/// Which bytes the `file_md5` of a resumed upload covers.
///
/// The two agree when the printer asks for the file from offset 0. Which one a printer checks on
/// a resumed upload is unverified (`reference/08_file_service.md` §8.4 "Resume", #852).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UploadMd5 {
    /// The whole file, as open-bamboo-networking does. What [`FileTunnelClient::upload`] sends.
    #[default]
    WholeFile,
    /// Only the bytes from the printer's offset on, as BambuStudio's unused `UploadFileTask` does.
    FromOffset,
}

/// How [`FileTunnelClient::upload_traced`] differs from an ordinary upload; the default is no difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UploadTestOptions {
    /// Which bytes a resumed upload's `file_md5` covers.
    pub md5: UploadMd5,
    /// Whether a source error after the first chunk sends `TASK_CANCEL`.
    ///
    /// Without it the printer is left waiting and the session is poisoned, so the next
    /// disconnect drops the connection. A source error before the first chunk always cancels.
    pub cancel_on_source_error: bool,
}

/// What passed between client and printer during an upload, filled in as it happens.
///
/// After an error, the fields say how far the upload got.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct UploadTrace {
    /// The init reply's `result` (`1` is `CONTINUE`, `19` is `FILE_EXIST`).
    pub init_result: Option<i64>,
    /// The init reply's `chunk_size`, in KiB; `0` when the reply had none.
    pub chunk_size_kib: Option<u64>,
    /// The init reply's `offset`, where the printer asks to start; `0` when the reply had none.
    pub offset: Option<u64>,
    /// The position in the file up to which chunks were written, or `None` before the first.
    pub sent_to: Option<u64>,
    /// The `file_md5` that went out with the last chunk.
    pub file_md5: Option<String>,
    /// The final reply's `result` (`0` is `SUCCESS`, `23` is `MD5_COMPARE_ERR`).
    pub final_result: Option<i64>,
}

/// A session with a printer's port-6000 file tunnel.
///
/// **Poisoning.** Requests run one at a time, and each reply is matched by `sequence`. An
/// operation that ends before its request's final reply can leave half a frame on the wire, or
/// frames that a later request would have to read past. So the client records that a reply is
/// owed before a request's first byte is written, and clears it once the final reply is read. An
/// operation that ends in between leaves the session poisoned, however it ended: a failed read or
/// write, a frame that can't be parsed, or **a future the caller dropped** (a timeout around the
/// call, a losing `select!` branch). Every public method then returns
/// [`Error::ProtocolViolation`], and the only way back is a new connection, which
/// [`PrinterClient::file_tunnel`](crate::client::PrinterClient::file_tunnel) makes by itself. The
/// printer may carry out a dropped request anyway, and a dropped upload can leave part of the file.
///
/// A stream the client stops itself (a sink error, a size limit) is cancelled with `TASK_CANCEL`
/// instead, as Studio does: the cancel is sent without waiting for its reply, and the cancelled
/// stream's late frames and the cancel's reply are discarded by `sequence` during later reads.
/// Only a cancel that isn't sent in full poisons the session. A failure `result` the printer
/// sends in full (`FILE_NO_EXIST`) is [`Error::TunnelReply`] and leaves the session usable.
///
/// **Timer.** Every method takes the timer that bounds its reads and writes, as the camera
/// stream's `read_next_frame_with_timer` does, so the client holds only its TLS stream `S`.
/// Under a timer with no real clock (the crate's `DummyTimer`) nothing is bounded, including the
/// handshake, so a printer that never answers the login (every P1/A1) hangs
/// [`connect`](Self::connect) until it closes the socket after 60 s.
/// [`PrinterClient::file_tunnel`](crate::client::PrinterClient::file_tunnel) supplies its own
/// timer through [`FileTunnel`].
///
/// **Frame size.** Each frame's payload is allocated in full before it is parsed, so a corrupt
/// header is refused above [`DEFAULT_MAX_FRAME_PAYLOAD`](super::DEFAULT_MAX_FRAME_PAYLOAD)
/// (4 MiB). That is far more than an embedded heap holds; lower it with
/// [`with_max_frame_payload`](Self::with_max_frame_payload). The largest frames reported are
/// 20 KiB download fragments; a `LIST_INFO` reply grows with the number of files.
pub struct FileTunnelClient<S: AsyncIo> {
    stream: S,
    /// Largest frame payload accepted after the handshake.
    max_frame_payload: usize,
    /// The header `seq` of the next frame this client sends.
    frame_seq: u32,
    /// The JSON `sequence` of the next request; `0` belongs to the setup frame.
    next_sequence: u32,
    /// Sequences of cancelled streams and of cancels, whose frames later reads discard (bounded).
    stale_sequences: Vec<u32>,
    /// Whether a request already written still awaits its final reply (see the struct docs).
    ///
    /// Set before a request's first byte and cleared when its final reply is read or its cancel is
    /// sent, so it is already right wherever an operation stops, a dropped future included. No
    /// operation starts while it is `true`.
    reply_owed: bool,
}

/// Writes one frame: the header, then the payload, as two writes, the way both reference clients send them.
async fn write_frame<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    timer: &T,
    frame_seq: &mut u32,
    magic: u32,
    payload: &[u8],
) -> Result<(), Error> {
    let payload_len = u32::try_from(payload.len())
        .map_err(|_| Error::InvalidArgument("file tunnel frame over 4 GiB".into()))?;
    let header = FrameHeader {
        payload_len,
        magic,
        seq: *frame_seq,
    }
    .encode();
    *frame_seq = frame_seq.wrapping_add(1);
    let deadline_ms = ftps_deadline_ms(timer, FILE_TUNNEL_WRITE_TIMEOUT_SECS);
    write_bounded(stream.write_all(&header), timer, deadline_ms).await?;
    if !payload.is_empty() {
        write_bounded(stream.write_all(payload), timer, deadline_ms).await?;
    }
    write_bounded(stream.flush(), timer, deadline_ms).await
}

/// Fills `buf` completely before `deadline_ms`; a peer close mid-buffer is `ConnectionReset`.
async fn read_exact_bounded<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    buf: &mut [u8],
    timer: &T,
    deadline_ms: Option<u64>,
) -> Result<(), Error> {
    let mut filled = 0;
    while filled < buf.len() {
        filled += read_chunk(stream, &mut buf[filled..], timer, deadline_ms).await?;
    }
    Ok(())
}

/// Reads one whole frame, header and payload, before `deadline_ms`, refusing a payload over `max_payload`.
async fn read_frame<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    timer: &T,
    deadline_ms: Option<u64>,
    max_payload: usize,
) -> Result<(FrameHeader, Vec<u8>), Error> {
    let mut header = [0u8; p::FRAME_HEADER_LEN];
    read_exact_bounded(stream, &mut header, timer, deadline_ms).await?;
    let header = FrameHeader::decode(&header);
    let len = header.payload_len as usize;
    if len > max_payload {
        return Err(Error::ProtocolViolation(
            format!("file tunnel frame declares {len} bytes, over the {max_payload} byte limit")
                .into(),
        ));
    }
    let mut payload = vec![0u8; len];
    read_exact_bounded(stream, &mut payload, timer, deadline_ms).await?;
    Ok((header, payload))
}

fn rejected() -> Error {
    Error::ProtocolViolation(
        "file tunnel refused the session (reject frame 0x0003013F); the printer does not serve \
         the file tunnel to this client"
            .into(),
    )
}

/// Logs in and runs the setup exchange on a fresh TLS stream [REF-FILESVC] §8.2.
async fn handshake<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    access_code: &str,
    timer: &T,
    frame_seq: &mut u32,
) -> Result<(), Error> {
    let login = p::build_login_payload(access_code)?;
    write_frame(stream, timer, frame_seq, p::MAGIC_LOGIN, &login).await?;
    let (ack, _) = read_frame(
        stream,
        timer,
        ftps_deadline_ms(timer, FILE_TUNNEL_HANDSHAKE_TIMEOUT_SECS),
        HANDSHAKE_MAX_FRAME_PAYLOAD,
    )
    .await?;
    match ack.magic {
        p::MAGIC_LOGIN_ACK => {}
        p::MAGIC_REJECT => return Err(rejected()),
        // ha-bambulab accepts any frame here; only open-bamboo-networking checks the magic.
        other => log::debug!("file tunnel login answered with magic {other:#010x}"),
    }

    let pid = p::setup_pid(*frame_seq);
    let setup = p::build_setup_json(&pid)?;
    write_frame(stream, timer, frame_seq, p::MAGIC_CTRL, &setup).await?;
    let (header, payload) = read_frame(
        stream,
        timer,
        ftps_deadline_ms(timer, FILE_TUNNEL_HANDSHAKE_TIMEOUT_SECS),
        HANDSHAKE_MAX_FRAME_PAYLOAD,
    )
    .await?;
    if header.magic == p::MAGIC_REJECT {
        return Err(rejected());
    }
    let (json, _) = p::split_payload(&payload);
    let reply: Envelope<IgnoredAny> = p::parse_envelope(json, "setup reply")?;
    match reply.result {
        Some(result::SUCCESS) => Ok(()),
        Some(code) => Err(Error::TunnelReply {
            command: "setup",
            result: code,
        }),
        None => Err(Error::ProtocolViolation(
            "file tunnel setup reply carries no result".into(),
        )),
    }
}

/// Whether a reply with this `result` is the last its request gets, so the printer owes nothing more.
///
/// `FILE_EXIST` answers an upload's init as `CONTINUE` does: the printer then waits for the
/// chunks, and its final reply comes after them. A reply with no `result` doesn't say that the
/// request is over, so it isn't taken as final.
fn is_final_reply(cmdtype: u32, code: Option<i64>) -> bool {
    match code {
        None | Some(result::CONTINUE) => false,
        Some(result::FILE_EXIST) => cmdtype != cmd::FILE_UPLOAD,
        Some(_) => true,
    }
}

/// Returns `Ok` for `SUCCESS`, and `TunnelReply` for any failure code.
///
/// `CONTINUE` is handled by the caller, since only a streamed reply may send it.
fn require_success(command: &'static str, code: Option<i64>) -> Result<(), Error> {
    match code {
        Some(result::SUCCESS) => Ok(()),
        Some(code) => Err(Error::TunnelReply {
            command,
            result: code,
        }),
        None => Err(Error::ProtocolViolation(
            format!("file tunnel {command} reply carries no result").into(),
        )),
    }
}

impl<S: AsyncIo> FileTunnelClient<S> {
    /// Wraps `raw` in TLS, logs in and runs the setup exchange.
    ///
    /// `raw` must already be dialed to the printer's [`FILE_TUNNEL_PORT`](super::FILE_TUNNEL_PORT).
    /// TLS uses the printer's serial as its identity, like every other channel; keep
    /// `tls_connector` to [`disconnect`](Self::disconnect) through. A printer that doesn't serve
    /// the tunnel either refuses the login ([`Error::ProtocolViolation`]) or, like every P1/A1,
    /// sends nothing, which the handshake timeout turns into
    /// [`SocketError::TimedOut`](crate::io::SocketError::TimedOut) when `timer` has a real clock.
    pub async fn connect<RawIO, Tls, T>(
        raw: RawIO,
        tls_connector: &Tls,
        identity: &PrinterIdentity,
        timer: &T,
    ) -> Result<Self, Error>
    where
        RawIO: AsyncIo,
        Tls: TlsConnector<RawIO, Stream = S>,
        T: TimerProvider,
    {
        identity.validate()?;
        let mut stream = tls_connector.connect(&identity.serial, raw).await?;
        // Both reference clients seed the frame counter randomly; a clock reading serves.
        let mut frame_seq = timer.unix_millis().unwrap_or_else(|| timer.now_millis()) as u32;
        handshake(&mut stream, &identity.access_code, timer, &mut frame_seq).await?;
        Ok(Self {
            stream,
            max_frame_payload: super::DEFAULT_MAX_FRAME_PAYLOAD,
            frame_seq,
            next_sequence: 1,
            stale_sequences: Vec::new(),
            reply_owed: false,
        })
    }

    /// Lowers (or raises) the largest frame payload accepted, in bytes; see the struct docs.
    ///
    /// A frame over the limit is a protocol violation and poisons the session.
    #[must_use]
    pub fn with_max_frame_payload(mut self, bytes: usize) -> Self {
        self.max_frame_payload = bytes;
        self
    }

    /// Whether an earlier operation failed or was dropped part-way, so the session must be replaced; see the struct docs.
    pub fn is_poisoned(&self) -> bool {
        self.reply_owed
    }

    fn check_poisoned(&self) -> Result<(), Error> {
        if self.reply_owed {
            return Err(Error::ProtocolViolation(
                "file tunnel session is out of sync after an operation that failed or was \
                 dropped; reconnect"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Sends one request and returns the `sequence` its reply will carry.
    ///
    /// Records first that its reply is owed, so a failed write, or a future dropped with the
    /// request partly sent, leaves the session poisoned.
    async fn send_request<R: Serialize, T: TimerProvider>(
        &mut self,
        timer: &T,
        cmdtype: u32,
        req: &R,
        binary: &[u8],
    ) -> Result<u32, Error> {
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1).max(1);
        let payload = p::encode_request(cmdtype, sequence, req, binary)?;
        self.reply_owed = true;
        write_frame(
            &mut self.stream,
            timer,
            &mut self.frame_seq,
            p::MAGIC_CTRL,
            &payload,
        )
        .await?;
        Ok(sequence)
    }

    /// Reads frames until one answers `cmdtype`/`sequence`, skipping notifies and stale replies; `deadline` bounds the wait.
    ///
    /// Matches on both, as ha-bambulab and open-bamboo-networking do; Studio matches on
    /// `sequence` alone. A reply that omits `cmdtype` is accepted on its `sequence`.
    ///
    /// Reading a request's final reply records that nothing is owed any more; a failed or dropped
    /// read leaves the session poisoned.
    ///
    /// A frame whose `sequence` is in `stale_sequences` is skipped against a separate budget of
    /// [`CANCEL_MAX_SKIPPED_FRAMES`]; a terminal one (any `result` but `CONTINUE`) retires its sequence.
    async fn read_reply_frame<T: TimerProvider>(
        &mut self,
        timer: &T,
        cmdtype: u32,
        sequence: u32,
        deadline: FrameDeadline,
    ) -> Result<Vec<u8>, Error> {
        let mut skipped = 0usize;
        let mut stale_skipped = 0usize;
        let fresh_deadline_ms = || ftps_deadline_ms(timer, FILE_TUNNEL_READ_TIMEOUT_SECS);
        let mut deadline_ms = match deadline {
            FrameDeadline::PerFrame | FrameDeadline::Reply => fresh_deadline_ms(),
            FrameDeadline::Until(deadline_ms) => deadline_ms,
        };
        loop {
            let (header, payload) =
                read_frame(&mut self.stream, timer, deadline_ms, self.max_frame_payload).await?;
            match header.magic {
                p::MAGIC_REJECT => return Err(rejected()),
                p::MAGIC_CTRL_REPLY => {}
                // Only open-bamboo-networking reports the reply magic; ha-bambulab ignores it.
                other => log::debug!("file tunnel reply frame with magic {other:#010x}"),
            }
            let (json, _) = p::split_payload(&payload);
            let head: Envelope<IgnoredAny> = p::parse_envelope(json, "reply")?;
            if head.is_notify() {
                log::debug!("file tunnel notify {:?} skipped", head.cmdtype);
                skipped += 1;
                if skipped > MAX_SKIPPED_FRAMES {
                    return Err(Error::ProtocolViolation(
                        format!(
                            "file tunnel sent {MAX_SKIPPED_FRAMES} unrelated frames without answering"
                        )
                        .into(),
                    ));
                }
                if matches!(deadline, FrameDeadline::PerFrame) {
                    deadline_ms = fresh_deadline_ms();
                }
                continue;
            }
            if head.sequence == Some(sequence) && head.cmdtype.is_none_or(|c| c == cmdtype) {
                self.reply_owed = !is_final_reply(cmdtype, head.result);
                return Ok(payload);
            }
            if let Some(stale) = head.sequence.filter(|s| self.stale_sequences.contains(s)) {
                if head.result != Some(result::CONTINUE) {
                    self.stale_sequences.retain(|s| *s != stale);
                }
                log::debug!("file tunnel discarded a frame of cancelled sequence {stale}");
                stale_skipped += 1;
                if stale_skipped > CANCEL_MAX_SKIPPED_FRAMES {
                    return Err(Error::ProtocolViolation(
                        format!(
                            "file tunnel sent {CANCEL_MAX_SKIPPED_FRAMES} frames of a cancelled stream without answering"
                        )
                        .into(),
                    ));
                }
                if !matches!(deadline, FrameDeadline::Until(_)) {
                    deadline_ms = fresh_deadline_ms();
                }
                continue;
            }
            log::debug!(
                "file tunnel skipped a stale frame (cmdtype {:?}, sequence {:?}) waiting for {cmdtype}/{sequence}",
                head.cmdtype,
                head.sequence
            );
            skipped += 1;
            if skipped > MAX_SKIPPED_FRAMES {
                return Err(Error::ProtocolViolation(
                    format!(
                        "file tunnel sent {MAX_SKIPPED_FRAMES} unrelated frames without answering"
                    )
                    .into(),
                ));
            }
            if matches!(deadline, FrameDeadline::PerFrame) {
                deadline_ms = fresh_deadline_ms();
            }
        }
    }

    /// Stops an unfinished streamed reply with `TASK_CANCEL`, as Studio's `CancelRequest` does, so the session stays usable.
    ///
    /// Like Studio, this does not wait for the cancel's reply: it records the stream's `sequence` and
    /// the cancel's own as stale, and later reads discard their frames by `sequence`. The
    /// stream's reply stays owed until the cancel is sent in full, so a failed send, or a future
    /// dropped during it, leaves the session poisoned.
    async fn abandon<T: TimerProvider>(&mut self, timer: &T, sequence: u32) {
        let tasks = [sequence];
        let sent = self
            .send_request(
                timer,
                cmd::TASK_CANCEL,
                &TaskCancelReq { tasks: &tasks },
                &[],
            )
            .await;
        self.mark_stale(sequence);
        match sent {
            Ok(cancel_seq) => {
                self.mark_stale(cancel_seq);
                self.reply_owed = false;
            }
            Err(_) => log::debug!("file tunnel could not send the cancel of sequence {sequence}"),
        }
    }

    /// Remembers a sequence whose frames are to be discarded, dropping the oldest past the cap.
    fn mark_stale(&mut self, sequence: u32) {
        if self.stale_sequences.len() >= MAX_STALE_SEQUENCES {
            self.stale_sequences.remove(0);
        }
        self.stale_sequences.push(sequence);
    }

    /// Sends a single-reply request and parses its reply body.
    async fn single_reply<R: Serialize, B: DeserializeOwned + Default, T: TimerProvider>(
        &mut self,
        timer: &T,
        command: &'static str,
        cmdtype: u32,
        req: &R,
    ) -> Result<B, Error> {
        self.check_poisoned()?;
        let sequence = self.send_request(timer, cmdtype, req, &[]).await?;
        let payload = self
            .read_reply_frame(timer, cmdtype, sequence, FrameDeadline::Reply)
            .await?;
        let (json, _) = p::split_payload(&payload);
        let env: Envelope<B> = p::parse_envelope(json, command)?;
        if env.result == Some(result::CONTINUE) {
            return Err(Error::ProtocolViolation(
                format!("file tunnel {command} answered CONTINUE to a single-reply request").into(),
            ));
        }
        require_success(command, env.result)?;
        Ok(env.reply.unwrap_or_default())
    }

    /// Lists the storages the printer has (`REQUEST_MEDIA_ABILITY`), such as `["emmc","udisk"]`.
    ///
    /// Probe this instead of guessing labels for [`list_files`](Self::list_files).
    pub async fn media_ability<T: TimerProvider>(
        &mut self,
        timer: &T,
    ) -> Result<Vec<String>, Error> {
        let reply: MediaAbilityReply = self
            .single_reply(
                timer,
                "REQUEST_MEDIA_ABILITY",
                cmd::REQUEST_MEDIA_ABILITY,
                &MediaAbilityReq {
                    peer: p::PEER_STUDIO,
                    api_version: p::API_VERSION,
                },
            )
            .await?;
        Ok(reply.storage)
    }

    /// Lists files of one kind on one storage (`LIST_INFO`).
    ///
    /// `storage` is a label from [`media_ability`](Self::media_ability), or `None` for the
    /// printer's default, which Studio's file browser treats as external storage.
    pub async fn list_files<T: TimerProvider>(
        &mut self,
        timer: &T,
        kind: FileKind,
        storage: Option<&str>,
    ) -> Result<Vec<TunnelFile>, Error> {
        let reply: ListInfoReply = self
            .single_reply(
                timer,
                "LIST_INFO",
                cmd::LIST_INFO,
                &ListInfoReq {
                    kind: kind.as_wire(),
                    storage,
                    api_version: p::API_VERSION,
                    notify: p::LIST_NOTIFY_DETAIL,
                },
            )
            .await?;
        // Studio rejects a video or model listing with a pathless entry: older firmware answers
        // every listing with timelapses (`PrinterFileSystem::ListAllFiles`).
        if kind != FileKind::Timelapse && reply.file_lists.iter().any(|f| f.path.is_empty()) {
            return Err(Error::ProtocolViolation(
                "file tunnel listing has entries without a path; this firmware lists only \
                 timelapses"
                    .into(),
            ));
        }
        Ok(reply
            .file_lists
            .into_iter()
            .map(|f| TunnelFile {
                name: f.name,
                path: (!f.path.is_empty()).then_some(f.path),
                time: f.time,
                size: f.size,
                storage: storage.map(String::from),
            })
            .collect())
    }

    /// Downloads a listed file, passing each fragment to `sink` in order, and returns its size.
    ///
    /// The transfer is checked as Studio checks it: the byte count must reach the reply's `total`,
    /// and the MD5 of the bytes must match the final frame's `file_md5`. A mismatch is reported
    /// after `sink` has seen every byte, so a caller writing to storage should treat its output as
    /// provisional until this returns `Ok`. An error from `sink` stops the transfer: the client
    /// cancels the rest with `TASK_CANCEL` without waiting for its reply, and poisons the session
    /// only if the cancel can't be sent.
    pub async fn download<T: TimerProvider>(
        &mut self,
        timer: &T,
        file: &TunnelFile,
        sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        self.download_with(timer, file, sink, &mut NoHook).await
    }

    /// [`download`](Self::download) that runs `hook` after every fragment but the last.
    ///
    /// For `PrinterClient::download_file`, which keeps its MQTT session alive between fragments
    /// (`.claude/rules/transfer-keepalive.md`). The hook only awaits work off this session, so
    /// the fragments it lets queue up are read after it as usual.
    pub(crate) async fn download_with<T: TimerProvider>(
        &mut self,
        timer: &T,
        file: &TunnelFile,
        mut sink: impl FnMut(&[u8]) -> Result<(), Error>,
        hook: &mut impl TransferHook,
    ) -> Result<u64, Error> {
        self.check_poisoned()?;
        let req = DownloadReq {
            path: file.path.as_deref(),
            file: file.path.is_none().then_some(file.name.as_str()),
            offset: 0,
            mem_dl_param_size: None,
        };
        let sequence = self
            .send_request(timer, cmd::FILE_DOWNLOAD, &req, &[])
            .await?;
        self.receive_download(timer, "FILE_DOWNLOAD", sequence, None, &mut sink, hook)
            .await
    }

    /// Reads a member of the running job's `.3mf` by its path inside the archive, with no file path (`mem:/16`, `get_project_file`).
    ///
    /// This is the read BambuStudio's skip-objects dialog makes for `Metadata/pick_<plate>.png`,
    /// `Metadata/model_settings.config` and `Metadata/slice_info.config`
    /// (`PartSkipDialog::DownloadPartsFile`). A member larger than `max_bytes` is refused before
    /// any of it is buffered, as [`Error::InvalidProjectFile`]. A member the printer doesn't have is refused with
    /// [`Error::TunnelReply`]; Studio treats every refusal here as "no such file". The client
    /// cancels whatever the printer would still send, without waiting for the reply, and poisons the
    /// session only if the cancel can't be sent.
    pub async fn read_running_job_member<T: TimerProvider>(
        &mut self,
        timer: &T,
        member: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>, Error> {
        let sequence = self.request_running_job_member(timer, member).await?;
        let mut out = Vec::new();
        self.receive_download(
            timer,
            MEM_DOWNLOAD_COMMAND,
            sequence,
            Some(DownloadLimit::Cap(max_bytes as u64)),
            &mut |chunk: &[u8]| {
                out.extend_from_slice(chunk);
                Ok(())
            },
            &mut NoHook,
        )
        .await?;
        Ok(out)
    }

    /// Like [`read_running_job_member`](Self::read_running_job_member), but fills `out` instead of allocating, and returns the member's length.
    ///
    /// A member longer than `out` is refused before any of it is written, as
    /// [`Error::InvalidArgument`]: pass a larger `out`.
    pub async fn read_running_job_member_into<T: TimerProvider>(
        &mut self,
        timer: &T,
        member: &str,
        out: &mut [u8],
    ) -> Result<usize, Error> {
        let sequence = self.request_running_job_member(timer, member).await?;
        let mut filled = 0usize;
        self.receive_download(
            timer,
            MEM_DOWNLOAD_COMMAND,
            sequence,
            Some(DownloadLimit::Buffer(out.len() as u64)),
            &mut |chunk: &[u8]| {
                // `receive_download` keeps the running total within `out.len()`.
                let dest = out
                    .get_mut(filled..filled + chunk.len())
                    .ok_or_else(|| Error::ProtocolViolation("fragment past the buffer".into()))?;
                dest.copy_from_slice(chunk);
                filled += chunk.len();
                Ok(())
            },
            &mut NoHook,
        )
        .await?;
        Ok(filled)
    }

    /// Sends a `mem:/16` `get_project_file` request for `member` and returns its `sequence`.
    async fn request_running_job_member<T: TimerProvider>(
        &mut self,
        timer: &T,
        member: &str,
    ) -> Result<u32, Error> {
        self.check_poisoned()?;
        if member.is_empty() {
            return Err(Error::InvalidArgument(
                "running-job member path is empty".into(),
            ));
        }
        // Studio numbers its three reads 1, 2, 3; Bambu's own plugin repeats the request's
        // `sequence` (open-bamboo-networking capture). The printer accepts either.
        let param = crate::client::serialize(&ProjectFileParam {
            sequence_id: self.next_sequence,
            version: p::MEM_PARAM_VERSION,
            peer_host: p::PEER_STUDIO,
            command: p::MEM_COMMAND_GET_PROJECT_FILE,
            file_rel_path: member,
        })?;
        let path = format!("mem:/{MEM_PROJECT_FILE_INDEX}");
        let req = DownloadReq {
            path: Some(&path),
            file: None,
            offset: 0,
            mem_dl_param_size: Some(param.len()),
        };
        self.send_request(timer, cmd::FILE_DOWNLOAD, &req, &param)
            .await
    }

    /// Reads one member of a listed file without downloading the file (`SUB_FILE`), or `None` when the file has no such member.
    ///
    /// `member` is a path inside the archive, such as `Metadata/plate_1.png`; for a video, the
    /// member `thumbnail` is its thumbnail. `file` must carry the `path` its listing gave:
    /// `SUB_FILE` addresses members as `<path>#<member>` (Studio's
    /// `PrinterFileSystem::UpdateFocusThumbnail2`). A member larger than `max_bytes` is refused
    /// ([`Error::InvalidProjectFile`]),
    /// and the rest of the stream cancelled.
    ///
    /// A missing member is `None` whether the printer answers `result` 0 or, as an X2D does
    /// (`reference/08_file_service.md` §8.4), a final `result` 14 (`FILE_READ_WRITE_ERR`) whose
    /// reply has `size` 0. A 14 with a nonzero size, or with no reply, is still an error.
    ///
    /// A raw reply larger than 262144 bytes gets no reply at all and stalls the session for about
    /// 12 to 13 s; above 1 MiB the printer answers 14 at once (single source, same section). The
    /// read timeout and poisoning already cover the stall.
    pub async fn read_file_member<T: TimerProvider>(
        &mut self,
        timer: &T,
        file: &TunnelFile,
        member: &str,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, Error> {
        self.check_poisoned()?;
        let Some(path) = file.path.as_deref() else {
            return Err(Error::InvalidArgument(
                "SUB_FILE needs the file's path, which its listing didn't give".into(),
            ));
        };
        if member.is_empty() {
            return Err(Error::InvalidArgument("file member path is empty".into()));
        }
        let paths = [format!("{path}#{member}")];
        let sequence = self
            .send_request(
                timer,
                cmd::SUB_FILE,
                &SubFileReq {
                    paths: &paths,
                    storage: file.storage.as_deref(),
                },
                &[],
            )
            .await?;
        let mut out = Vec::new();
        loop {
            let payload = self
                .read_reply_frame(timer, cmd::SUB_FILE, sequence, FrameDeadline::PerFrame)
                .await?;
            let (json, binary) = p::split_payload(&payload);
            let env: Envelope<SubFileReply> = p::parse_envelope(json, "SUB_FILE")?;
            let more = env.result == Some(result::CONTINUE);
            // An X2D answers a missing member with a final 14 and a size-0 reply.
            let missing_as_14 = env.result == Some(result::FILE_READ_WRITE_ERR)
                && env.reply.as_ref().is_some_and(|body| body.size == 0);
            if missing_as_14 {
                return Ok(None);
            }
            if !more {
                require_success("SUB_FILE", env.result)?;
            }
            let body = env.reply.unwrap_or_default();
            // Studio matches each frame to its file by `path` and ignores one that matches no
            // file. open-bamboo-networking's X2D capture echoes the request's entry exactly in
            // raw mode and the bare `<file>` in zip mode (single source), so a mismatch is only
            // logged.
            if !body.path.is_empty() && body.path != paths[0] {
                log::debug!(
                    "file tunnel SUB_FILE answered for {:?} after asking for {:?}",
                    body.path,
                    paths[0]
                );
            }
            // A size of 0 is Studio's "no such member" (`FILE_SIZE_ERR` in its translator).
            if body.size == 0 {
                if more {
                    self.abandon(timer, sequence).await;
                }
                return Ok(None);
            }
            let Some(chunk) = usize::try_from(body.size)
                .ok()
                .and_then(|n| binary.get(..n))
            else {
                let err = Error::ProtocolViolation(
                    format!(
                        "file tunnel SUB_FILE fragment declares {} bytes but carries {}",
                        body.size,
                        binary.len()
                    )
                    .into(),
                );
                return Err(err);
            };
            if out.len() + chunk.len() > max_bytes {
                if more {
                    self.abandon(timer, sequence).await;
                }
                // The member's size is the file's, not a fault in the session.
                return Err(Error::InvalidProjectFile(
                    format!("file tunnel SUB_FILE member exceeds the {max_bytes} byte limit")
                        .into(),
                ));
            }
            out.extend_from_slice(chunk);
            if body.more_fragments && more {
                continue;
            }
            // One member was asked for; a stream still marked CONTINUE after it is cancelled.
            if more {
                self.abandon(timer, sequence).await;
            }
            return Ok(Some(out));
        }
    }

    /// Deletes a listed file (`FILE_DEL`).
    ///
    /// Addresses it by `path` when its listing gave one and by name otherwise, as Studio's
    /// `PrinterFileSystem::DeleteFilesContinue` does. Don't delete before an upload of the same
    /// name: an upload overwrites, and an extra request first can race the upload's reply.
    pub async fn delete_file<T: TimerProvider>(
        &mut self,
        timer: &T,
        file: &TunnelFile,
    ) -> Result<(), Error> {
        let target = [file.path.as_deref().unwrap_or(file.name.as_str())];
        let req = if file.path.is_some() {
            FileDelReq {
                paths: Some(&target),
                delete: None,
            }
        } else {
            FileDelReq {
                paths: None,
                delete: Some(&target),
            }
        };
        let _: IgnoredAnyDefault = self
            .single_reply(timer, "FILE_DEL", cmd::FILE_DEL, &req)
            .await?;
        Ok(())
    }

    /// Uploads `source` to `storage` under `name` (`FILE_UPLOAD`).
    ///
    /// A file of the same name is overwritten on external storage. On an H2C, `emmc` uploads go
    /// into an 8-entry `history/` ring that silently evicts the oldest file, every path is cut to
    /// its basename, and the uploaded file can't be read back (`reference/08_file_service.md`
    /// §8.4 `FILE_UPLOAD`, single source).
    ///
    /// `storage` is a label from [`media_ability`](Self::media_ability), such as `emmc`; there is
    /// no default. To print the file afterwards from internal storage, start the job with
    /// [`PrintJobConfig::from_internal_storage`](crate::mqtt::PrintJobConfig::from_internal_storage).
    ///
    /// The flow follows Studio's `PrinterFileSystem::RequestUploadFile` and `UploadFileTask`: an
    /// init request, whose reply sets the chunk size, then every chunk on the init's `sequence`
    /// with the whole file's MD5 on the last, then one final reply. The chunks go out back to
    /// back without reading between them: open-bamboo-networking found that a P2S answers a
    /// per-chunk read with `-9203`.
    ///
    /// **The wait for the final reply can take 300 s.** The printer may be silent while it writes
    /// the file out, so after the last chunk the reply gets that long, as over FTPS, and a link
    /// that died silently is reported only then. The caller may drop the future sooner: the
    /// session is then poisoned (see the struct docs) and the file may or may not be stored.
    ///
    /// **Nothing is deleted after a failure**, as neither BambuStudio's send dialog nor
    /// open-bamboo-networking does (`reference/08_file_service.md` §8.4 `FILE_UPLOAD`). Any error
    /// after the init was answered `CONTINUE` or `FILE_EXIST` is [`Error::UploadIncomplete`]
    /// wrapping the cause: the printer may hold part of the file under `name`, and with
    /// `FILE_EXIST` the earlier file may be gone. An error before that is returned as it is, and
    /// storage is unchanged.
    ///
    /// **Not yet run against a printer.** The pipelining rests on open-bamboo-networking's P2S
    /// captures alone. Which print URL finds a file uploaded to a storage other than `emmc`
    /// (`udisk`) is also unchecked.
    pub async fn upload<T: TimerProvider>(
        &mut self,
        timer: &T,
        storage: &str,
        name: &str,
        source: impl UploadSource,
    ) -> Result<(), Error> {
        self.upload_with(timer, storage, name, source, &mut NoHook)
            .await
    }

    /// [`upload`](Self::upload) with test options, recording in `trace` what the printer answered and what was sent.
    ///
    /// For finding out how a printer treats an interrupted upload (#852); an application uses
    /// [`upload`](Self::upload). `trace` is reset first and filled in as the upload runs, so it
    /// is of use after an error too. To stop part-way, return an error from `source`:
    /// [`UploadTestOptions::cancel_on_source_error`] decides how the printer learns of it.
    ///
    /// # Errors
    ///
    /// As for [`upload`](Self::upload).
    pub async fn upload_traced<T: TimerProvider>(
        &mut self,
        timer: &T,
        storage: &str,
        name: &str,
        source: impl UploadSource,
        options: UploadTestOptions,
        trace: &mut UploadTrace,
    ) -> Result<(), Error> {
        *trace = UploadTrace::default();
        self.upload_noting(timer, storage, name, source, &mut NoHook, options, trace)
            .await
    }

    /// [`upload`](Self::upload) that runs `hook` after every chunk is written.
    ///
    /// For `PrinterClient::upload_file`, which keeps its MQTT session alive between chunks
    /// (`.claude/rules/transfer-keepalive.md`). The hook runs after the last chunk too, before the
    /// final reply is awaited, but not during that wait. It adds no read on this session, so the
    /// chunks still go out back to back (see the module's note on `-9203`).
    pub(crate) async fn upload_with<T: TimerProvider>(
        &mut self,
        timer: &T,
        storage: &str,
        name: &str,
        source: impl UploadSource,
        hook: &mut impl TransferHook,
    ) -> Result<(), Error> {
        let options = UploadTestOptions::default();
        let mut trace = UploadTrace::default();
        self.upload_noting(timer, storage, name, source, hook, options, &mut trace)
            .await
    }

    /// Runs the upload and wraps an error after the printer accepted it in [`Error::UploadIncomplete`].
    #[allow(clippy::too_many_arguments)]
    async fn upload_noting<T: TimerProvider>(
        &mut self,
        timer: &T,
        storage: &str,
        name: &str,
        source: impl UploadSource,
        hook: &mut impl TransferHook,
        options: UploadTestOptions,
        trace: &mut UploadTrace,
    ) -> Result<(), Error> {
        let result = self
            .upload_accepting(timer, storage, name, source, hook, options, trace)
            .await;
        result.map_err(|cause| match trace.init_result {
            Some(result::CONTINUE) => Error::upload_incomplete(name, false, cause),
            Some(result::FILE_EXIST) => Error::upload_incomplete(name, true, cause),
            _ => cause,
        })
    }

    /// The upload behind [`upload_noting`](Self::upload_noting), filling in `trace` as it goes.
    #[allow(clippy::too_many_arguments)]
    async fn upload_accepting<T: TimerProvider>(
        &mut self,
        timer: &T,
        storage: &str,
        name: &str,
        mut source: impl UploadSource,
        hook: &mut impl TransferHook,
        options: UploadTestOptions,
        trace: &mut UploadTrace,
    ) -> Result<(), Error> {
        self.check_poisoned()?;
        if storage.is_empty() || name.is_empty() {
            return Err(Error::InvalidArgument(
                "upload needs a storage label and a file name".into(),
            ));
        }
        // Studio refuses an empty file (`UploadFileTask` reads nothing and fails).
        if source.is_empty() {
            return Err(Error::InvalidArgument("upload of an empty file".into()));
        }
        let total = source.len();
        let sequence = self
            .send_request(
                timer,
                cmd::FILE_UPLOAD,
                &UploadInitReq {
                    kind: p::UPLOAD_TYPE_MODEL,
                    storage,
                    path: name,
                    total,
                },
                &[],
            )
            .await?;
        let payload = self
            .read_reply_frame(timer, cmd::FILE_UPLOAD, sequence, FrameDeadline::Reply)
            .await?;
        let (json, _) = p::split_payload(&payload);
        let env: Envelope<UploadInitReply> = p::parse_envelope(json, "FILE_UPLOAD init")?;
        trace.init_result = env.result;
        // Anything but CONTINUE or FILE_EXIST ends the request before a chunk is sent.
        match env.result {
            Some(result::CONTINUE | result::FILE_EXIST) => {}
            Some(result::SUCCESS) => {
                return Err(Error::ProtocolViolation(
                    "file tunnel FILE_UPLOAD init finished without asking for data".into(),
                ));
            }
            other => require_success("FILE_UPLOAD", other)?,
        }
        let init = env.reply.unwrap_or_default();
        trace.chunk_size_kib = Some(init.chunk_size);
        trace.offset = Some(init.offset);
        let chunk_len = init
            .chunk_size
            .checked_mul(1024)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n > 0 && n <= self.max_frame_payload);
        let start = Some(init.offset).filter(|&o| o < total);
        let (Some(chunk_len), Some(start)) = (chunk_len, start) else {
            // The printer is waiting for chunks this client won't send: cancel the upload.
            self.abandon(timer, sequence).await;
            return Err(Error::ProtocolViolation(
                format!(
                    "file tunnel FILE_UPLOAD init asked for {} KiB chunks from offset {} of a \
                     {total} byte file, which this client can't send (frame limit {} bytes)",
                    init.chunk_size, init.offset, self.max_frame_payload
                )
                .into(),
            ));
        };
        // open-bamboo-networking: the MD5 of the entire file, on the last chunk only. A resumed
        // upload hashes the bytes before the offset too, which are read here and not sent.
        // BambuStudio's `UploadFileTask` hashes only from the offset on, but nothing calls its
        // entry point. Every observed offset was 0, where both agree, so which form a resumed
        // upload needs is unverified (#852, `reference/08_file_service.md` §8.4 "Resume").
        // `UploadMd5::FromOffset` sends the second form, for a test.
        let mut digest = md5::Context::new();
        let mut buf = vec![0u8; chunk_len];
        let mut hashed: u64 = match options.md5 {
            UploadMd5::WholeFile => 0,
            UploadMd5::FromOffset => start,
        };
        while hashed < start {
            let want = usize::try_from(start - hashed).map_or(chunk_len, |r| r.min(chunk_len));
            let n = match read_next(&mut source, hashed, &mut buf[..want]).await {
                Ok(n) => n,
                Err(e) => {
                    // The printer is waiting for chunks that won't come: cancel the upload.
                    self.abandon(timer, sequence).await;
                    return Err(e);
                }
            };
            digest.consume(&buf[..n]);
            hashed += n as u64;
        }
        let remaining = total - start;
        let chunk_count = remaining.div_ceil(chunk_len as u64);
        let last = chunk_count - 1;
        let mut offset = start;
        for index in 0..chunk_count {
            // Fill the whole chunk: the chunk count above assumes every chunk but the last is
            // `chunk_len` long, and a source may return less per read.
            let want = usize::try_from(total - offset).map_or(chunk_len, |r| r.min(chunk_len));
            let mut n = 0;
            while n < want {
                match read_next(&mut source, offset + n as u64, &mut buf[n..want]).await {
                    Ok(read) => n += read,
                    Err(e) if index == 0 || options.cancel_on_source_error => {
                        // No chunk is out yet: cancel the upload, as before the offset. Or a
                        // test asked for it.
                        self.abandon(timer, sequence).await;
                        return Err(e);
                    }
                    // Earlier chunks are out and the printer is waiting for the rest: the final
                    // reply stays owed, which poisons the session.
                    Err(e) => return Err(e),
                }
            }
            let chunk = &buf[..n];
            digest.consume(chunk);
            let file_md5 = (index == last).then(|| format!("{:x}", digest.clone().finalize()));
            let req = UploadChunkReq {
                frag_id: index as u32,
                offset,
                size: chunk.len(),
                file_md5: file_md5.as_deref(),
            };
            let frame = p::encode_request(cmd::FILE_UPLOAD, sequence, &req, chunk)?;
            write_frame(
                &mut self.stream,
                timer,
                &mut self.frame_seq,
                p::MAGIC_CTRL,
                &frame,
            )
            .await?;
            offset += n as u64;
            trace.sent_to = Some(offset);
            if file_md5.is_some() {
                trace.file_md5 = file_md5;
            }
            hook.between_chunks().await;
        }
        // One final reply; skip any progress frames a firmware sends in between, at most one per
        // chunk plus the usual slack. One deadline covers the whole wait, whatever arrives.
        let deadline = FrameDeadline::Until(ftps_deadline_ms(
            timer,
            FILE_TUNNEL_UPLOAD_CONFIRM_TIMEOUT_SECS,
        ));
        for _ in 0..=last as usize + MAX_SKIPPED_FRAMES {
            let payload = self
                .read_reply_frame(timer, cmd::FILE_UPLOAD, sequence, deadline)
                .await?;
            let (json, _) = p::split_payload(&payload);
            let env: Envelope<IgnoredAny> = p::parse_envelope(json, "FILE_UPLOAD")?;
            if env.result == Some(result::CONTINUE) {
                continue;
            }
            trace.final_result = env.result;
            return require_success("FILE_UPLOAD", env.result);
        }
        Err(Error::ProtocolViolation(
            "file tunnel FILE_UPLOAD sent progress frames without a final reply".into(),
        ))
    }

    /// Receives a streamed `FILE_DOWNLOAD` reply, checking offsets, `total` and `file_md5`.
    ///
    /// A `total` over `max_total` is refused before any of it reaches `sink`:
    /// [`Error::InvalidProjectFile`] over a cap, [`Error::InvalidArgument`] over the caller's
    /// buffer.
    async fn receive_download<T: TimerProvider>(
        &mut self,
        timer: &T,
        command: &'static str,
        sequence: u32,
        max_total: Option<DownloadLimit>,
        sink: &mut impl FnMut(&[u8]) -> Result<(), Error>,
        hook: &mut impl TransferHook,
    ) -> Result<u64, Error> {
        let mut digest = md5::Context::new();
        let mut received: u64 = 0;
        loop {
            let payload = self
                .read_reply_frame(timer, cmd::FILE_DOWNLOAD, sequence, FrameDeadline::PerFrame)
                .await?;
            let (json, binary) = p::split_payload(&payload);
            let env: Envelope<DownloadReply> = p::parse_envelope(json, command)?;
            let code = env.result;
            let more = code == Some(result::CONTINUE);
            if !more {
                require_success(command, code)?;
            }
            let body = env.reply.unwrap_or_default();

            // The first frame of a `mem:/` read carries the printer's status blob, not file data
            // (`PrinterFileSystem::DownloadRamFile`).
            if let Some(len) = body.mem_dl_param_size {
                let status = binary
                    .get(..len)
                    .and_then(|b| serde_json::from_slice::<MemDownloadStatus>(b).ok());
                let Some(status) = status else {
                    return Err(Error::ProtocolViolation(
                        format!("file tunnel {command} status blob is missing or malformed").into(),
                    ));
                };
                if !status.accepted() {
                    // Studio's codes for the two refusals: ERROR_JSON for a missing or `1`
                    // result, FILE_SIZE_ERR for size 0. Frames may follow, so cancel the rest.
                    let code = if status.size == Some(0) {
                        result::FILE_SIZE_ERR
                    } else {
                        result::ERROR_JSON
                    };
                    if more {
                        self.abandon(timer, sequence).await;
                    }
                    return Err(Error::TunnelReply {
                        command,
                        result: code,
                    });
                }
                if more {
                    continue;
                }
                return Err(Error::ProtocolViolation(
                    format!("file tunnel {command} ended after its status blob").into(),
                ));
            }

            if let Some(limit) = max_total
                && body.total > limit.bytes()
            {
                let message = format!(
                    "file tunnel {command}: {} bytes exceeds the {} byte limit",
                    body.total,
                    limit.bytes()
                )
                .into();
                // The member's size is the file's, not a fault in the session.
                let err = match limit {
                    DownloadLimit::Cap(_) => Error::InvalidProjectFile(message),
                    DownloadLimit::Buffer(_) => Error::InvalidArgument(message),
                };
                if more {
                    self.abandon(timer, sequence).await;
                }
                return Err(err);
            }
            if received.saturating_add(body.size) > body.total {
                let err = Error::ProtocolViolation(
                    format!(
                        "file tunnel {command} fragment of {} bytes at {received} runs past the \
                         {} byte total",
                        body.size, body.total
                    )
                    .into(),
                );
                return Err(err);
            }
            if body.offset != received {
                let err = Error::ProtocolViolation(
                    format!(
                        "file tunnel {command} fragment at offset {} after {received} bytes",
                        body.offset
                    )
                    .into(),
                );
                return Err(err);
            }
            let Some(chunk) = usize::try_from(body.size)
                .ok()
                .and_then(|n| binary.get(..n))
            else {
                let err = Error::ProtocolViolation(
                    format!(
                        "file tunnel {command} fragment declares {} bytes but carries {}",
                        body.size,
                        binary.len()
                    )
                    .into(),
                );
                return Err(err);
            };
            if let Err(e) = sink(chunk) {
                if more {
                    self.abandon(timer, sequence).await;
                }
                return Err(e);
            }
            digest.consume(chunk);
            received += body.size;
            if more {
                hook.between_chunks().await;
                continue;
            }

            if received != body.total {
                return Err(Error::ProtocolViolation(
                    format!(
                        "file tunnel {command} ended at {received} of {} bytes",
                        body.total
                    )
                    .into(),
                ));
            }
            let Some(expected) = body.file_md5.as_deref() else {
                return Err(Error::ProtocolViolation(
                    format!("file tunnel {command} final frame carries no file_md5").into(),
                ));
            };
            if !p::md5_matches(&digest.finalize(), expected) {
                return Err(Error::ProtocolViolation(
                    format!("file tunnel {command} MD5 mismatch").into(),
                ));
            }
            return Ok(received);
        }
    }

    /// Closes the TLS session through `tls_connector` (the one that opened it), then drops it.
    ///
    /// A poisoned session is dropped without a close: there is no orderly shutdown to negotiate
    /// with a peer in an unknown state (`.claude/rules/tls-session-teardown.md`).
    pub async fn disconnect<RawIO, Tls, T>(mut self, tls_connector: &Tls, timer: &T)
    where
        RawIO: AsyncIo,
        Tls: TlsConnector<RawIO, Stream = S>,
        T: TimerProvider,
    {
        if !self.reply_owed {
            let close = tls_connector.close(&mut self.stream);
            match with_deadline(
                close,
                timer,
                FILE_TUNNEL_WRITE_TIMEOUT_SECS.saturating_mul(1000),
            )
            .await
            {
                Ok(Ok(())) => {}
                Ok(Err(e)) | Err(e) => log::debug!("file tunnel TLS close failed: {e:?}"),
            }
        }
        drop(self.stream);
    }

    #[cfg(test)]
    pub(crate) fn stream(&self) -> &S {
        &self.stream
    }
}

/// A [`FileTunnelClient`] paired with the timer that bounds it, as [`PrinterClient::file_tunnel`](crate::client::PrinterClient::file_tunnel) hands it out.
///
/// The same operations as the client, without the timer argument. Borrowed from the
/// `PrinterClient` for the length of one use; get a fresh one per operation.
pub struct FileTunnel<'a, S: AsyncIo, T: TimerProvider> {
    pub(crate) client: &'a mut FileTunnelClient<S>,
    pub(crate) timer: &'a T,
}

impl<S: AsyncIo, T: TimerProvider> FileTunnel<'_, S, T> {
    /// See [`FileTunnelClient::media_ability`].
    pub async fn media_ability(&mut self) -> Result<Vec<String>, Error> {
        self.client.media_ability(self.timer).await
    }

    /// See [`FileTunnelClient::list_files`].
    pub async fn list_files(
        &mut self,
        kind: FileKind,
        storage: Option<&str>,
    ) -> Result<Vec<TunnelFile>, Error> {
        self.client.list_files(self.timer, kind, storage).await
    }

    /// See [`FileTunnelClient::download`].
    pub async fn download(
        &mut self,
        file: &TunnelFile,
        sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        self.client.download(self.timer, file, sink).await
    }

    /// See [`FileTunnelClient::read_running_job_member`].
    pub async fn read_running_job_member(
        &mut self,
        member: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>, Error> {
        self.client
            .read_running_job_member(self.timer, member, max_bytes)
            .await
    }

    /// See [`FileTunnelClient::read_running_job_member_into`].
    pub async fn read_running_job_member_into(
        &mut self,
        member: &str,
        out: &mut [u8],
    ) -> Result<usize, Error> {
        self.client
            .read_running_job_member_into(self.timer, member, out)
            .await
    }

    /// See [`FileTunnelClient::read_file_member`].
    pub async fn read_file_member(
        &mut self,
        file: &TunnelFile,
        member: &str,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, Error> {
        self.client
            .read_file_member(self.timer, file, member, max_bytes)
            .await
    }

    /// See [`FileTunnelClient::delete_file`].
    pub async fn delete_file(&mut self, file: &TunnelFile) -> Result<(), Error> {
        self.client.delete_file(self.timer, file).await
    }

    /// See [`FileTunnelClient::upload`].
    pub async fn upload(
        &mut self,
        storage: &str,
        name: &str,
        source: impl UploadSource,
    ) -> Result<(), Error> {
        self.client.upload(self.timer, storage, name, source).await
    }

    /// See [`FileTunnelClient::upload_traced`].
    pub async fn upload_traced(
        &mut self,
        storage: &str,
        name: &str,
        source: impl UploadSource,
        options: UploadTestOptions,
        trace: &mut UploadTrace,
    ) -> Result<(), Error> {
        self.client
            .upload_traced(self.timer, storage, name, source, options, trace)
            .await
    }

    /// See [`FileTunnelClient::is_poisoned`].
    pub fn is_poisoned(&self) -> bool {
        self.client.is_poisoned()
    }
}

/// How long a wait for a reply lasts, given that other frames may arrive before it.
#[derive(Debug, Clone, Copy)]
enum FrameDeadline {
    /// Each frame gets a fresh [`FILE_TUNNEL_READ_TIMEOUT_SECS`], for a streamed reply that may run longer than that.
    PerFrame,
    /// One [`FILE_TUNNEL_READ_TIMEOUT_SECS`] from the start of the wait, for a request with a single reply.
    ///
    /// Notifies and unrelated replies don't extend it, or a printer that keeps sending them and
    /// never answers would hold the wait for up to [`MAX_SKIPPED_FRAMES`] times as long (#903).
    /// Only a frame of a cancelled stream starts it again: those are still on their way before the
    /// reply, and there can be many on a slow link. They have their own count limit.
    Reply,
    /// One absolute deadline from [`ftps_deadline_ms`] covers every frame of the wait.
    Until(Option<u64>),
}

/// What bounds a streamed member read, and so which error a member over it is.
#[derive(Debug, Clone, Copy)]
enum DownloadLimit {
    /// The member's own read cap: a member over it is a fault in the file.
    Cap(u64),
    /// The caller's buffer: a member over it needs a larger one.
    Buffer(u64),
}

impl DownloadLimit {
    /// The most bytes the read takes.
    fn bytes(self) -> u64 {
        match self {
            Self::Cap(n) | Self::Buffer(n) => n,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::DummyTimer;
    use crate::io::SocketError;
    use crate::test_support::MockIo;

    #[cfg(not(feature = "std"))]
    use alloc::vec::Vec;

    /// Hands the raw stream back as the "TLS" stream, so a test scripts the printer's bytes directly.
    struct PassthroughTls;

    impl TlsConnector<MockIo> for PassthroughTls {
        type Stream = MockIo;
        async fn connect(&self, _host: &str, raw: MockIo) -> Result<MockIo, SocketError> {
            Ok(raw)
        }
    }

    fn identity() -> PrinterIdentity {
        PrinterIdentity::new("192.168.1.50", "00M00A000000000", "12345678")
    }

    fn frame(magic: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = FrameHeader {
            payload_len: payload.len() as u32,
            magic,
            seq: 0,
        }
        .encode()
        .to_vec();
        out.extend_from_slice(payload);
        out
    }

    fn reply(json: &str) -> Vec<u8> {
        frame(p::MAGIC_CTRL_REPLY, json.as_bytes())
    }

    fn reply_with(json: &str, binary: &[u8]) -> Vec<u8> {
        let mut payload = json.as_bytes().to_vec();
        payload.extend_from_slice(p::BINARY_SEPARATOR);
        payload.extend_from_slice(binary);
        frame(p::MAGIC_CTRL_REPLY, &payload)
    }

    fn handshake_frames() -> Vec<Vec<u8>> {
        vec![
            frame(p::MAGIC_LOGIN_ACK, &[0, 0, 0, 0]),
            reply(r#"{"mtype":12291,"sequence":0,"result":0,"reply":{}}"#),
        ]
    }

    async fn connected(after_handshake: &[Vec<u8>]) -> FileTunnelClient<MockIo> {
        let mut frames = handshake_frames();
        frames.extend_from_slice(after_handshake);
        let chunks: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
        FileTunnelClient::connect(
            MockIo::with_chunks(&chunks),
            &PassthroughTls,
            &identity(),
            &DummyTimer,
        )
        .await
        .unwrap()
    }

    /// Splits everything the client wrote into `(magic, payload)` frames.
    fn written_frames(io: &MockIo) -> Vec<(u32, Vec<u8>)> {
        let bytes = io.written();
        let mut out = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let header: [u8; p::FRAME_HEADER_LEN] = bytes[at..at + 16].try_into().unwrap();
            let h = FrameHeader::decode(&header);
            let end = at + 16 + h.payload_len as usize;
            out.push((h.magic, bytes[at + 16..end].to_vec()));
            at = end;
        }
        out
    }

    #[tokio::test]
    async fn handshake_sends_login_then_setup() {
        let client = connected(&[]).await;
        let sent = written_frames(client.stream());
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].0, p::MAGIC_LOGIN);
        assert_eq!(sent[0].1, [&b"bblp\0\0\0\0"[..], b"12345678"].concat());
        assert_eq!(sent[1].0, p::MAGIC_CTRL);
        let setup = core::str::from_utf8(&sent[1].1).unwrap();
        assert!(setup.starts_with(r#"{"sequence":0,"mtype":12291,"req":{"t_av":1"#));
    }

    #[tokio::test]
    async fn header_and_payload_are_separate_writes() {
        let client = connected(&[]).await;
        // Login: header write, payload write. Setup: header write, payload write.
        assert_eq!(client.stream().writes.len(), 4);
        assert_eq!(client.stream().writes[0].len(), p::FRAME_HEADER_LEN);
    }

    #[tokio::test]
    async fn reject_frame_fails_the_connect() {
        let reject = frame(p::MAGIC_REJECT, &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0]);
        let result = FileTunnelClient::connect(
            MockIo::with_chunks(&[&reject]),
            &PassthroughTls,
            &identity(),
            &DummyTimer,
        )
        .await;
        assert!(matches!(result, Err(Error::ProtocolViolation(_))));
    }

    #[tokio::test]
    async fn silent_peer_that_closes_fails_the_connect() {
        let result =
            FileTunnelClient::connect(MockIo::empty(), &PassthroughTls, &identity(), &DummyTimer)
                .await;
        assert!(matches!(
            result,
            Err(Error::Network(SocketError::ConnectionReset))
        ));
    }

    #[tokio::test]
    async fn failing_setup_result_is_a_tunnel_reply() {
        let frames = [
            frame(p::MAGIC_LOGIN_ACK, &[0, 0, 0, 0]),
            reply(r#"{"mtype":12291,"sequence":0,"result":18,"reply":{}}"#),
        ];
        let chunks: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
        let result = FileTunnelClient::connect(
            MockIo::with_chunks(&chunks),
            &PassthroughTls,
            &identity(),
            &DummyTimer,
        )
        .await;
        assert!(matches!(
            result,
            Err(Error::TunnelReply {
                command: "setup",
                result: 18
            })
        ));
    }

    #[tokio::test]
    async fn media_ability_returns_storage_labels() {
        let mut client = connected(&[reply(
            r#"{"cmdtype":7,"mtype":12289,"reply":{"storage":["emmc","udisk"]},"result":0,"sequence":1}"#,
        )])
        .await;
        assert_eq!(
            client.media_ability(&DummyTimer).await.unwrap(),
            vec!["emmc", "udisk"]
        );
        let sent = written_frames(client.stream());
        assert_eq!(
            core::str::from_utf8(&sent[2].1).unwrap(),
            r#"{"mtype":12289,"cmdtype":7,"sequence":1,"req":{"peer":"studio","api_version":2}}"#
        );
    }

    #[tokio::test]
    async fn notify_and_stale_frames_are_skipped() {
        let mut client = connected(&[
            reply(r#"{"cmdtype":256,"sequence":0,"notify":{}}"#),
            reply(r#"{"cmdtype":3,"sequence":99,"result":0}"#),
            reply(r#"{"cmdtype":7,"reply":{"storage":["emmc"]},"result":0,"sequence":1}"#),
        ])
        .await;
        assert_eq!(
            client.media_ability(&DummyTimer).await.unwrap(),
            vec!["emmc"]
        );
    }

    #[tokio::test]
    async fn a_few_notifies_before_the_reply_are_tolerated() {
        let mut script = vec![reply(r#"{"cmdtype":256,"sequence":0,"notify":{}}"#); 5];
        script.push(reply(
            r#"{"cmdtype":7,"reply":{"storage":["emmc"]},"result":0,"sequence":1}"#,
        ));
        let mut client = connected(&script).await;
        assert_eq!(
            client.media_ability(&DummyTimer).await.unwrap(),
            vec!["emmc"]
        );
        assert!(!client.is_poisoned());
    }

    #[tokio::test]
    async fn a_notify_flood_poisons_the_session() {
        let mut script =
            vec![reply(r#"{"cmdtype":256,"sequence":0,"notify":{}}"#); MAX_SKIPPED_FRAMES + 1];
        script.push(reply(
            r#"{"cmdtype":7,"reply":{"storage":["emmc"]},"result":0,"sequence":1}"#,
        ));
        let mut client = connected(&script).await;
        let err = client.media_ability(&DummyTimer).await.unwrap_err();
        assert!(matches!(err, Error::ProtocolViolation(_)), "{err:?}");
        assert!(client.is_poisoned());
    }

    #[tokio::test]
    async fn transport_failure_poisons_the_session() {
        let mut client = connected(&[]).await;
        assert!(client.media_ability(&DummyTimer).await.is_err());
        assert!(client.is_poisoned());
        assert!(matches!(
            client.media_ability(&DummyTimer).await,
            Err(Error::ProtocolViolation(_))
        ));
    }

    #[tokio::test]
    async fn list_files_carries_storage_and_optional_path() {
        let mut client = connected(&[reply(
            r#"{"cmdtype":1,"result":0,"sequence":1,"reply":{"file_lists":[{"name":"a.mp4","path":"/t/a.mp4","time":5,"size":9},{"name":"b.mp4","size":3}]}}"#,
        )])
        .await;
        let files = client
            .list_files(&DummyTimer, FileKind::Timelapse, Some("internal"))
            .await
            .unwrap();
        assert_eq!(files[0].path.as_deref(), Some("/t/a.mp4"));
        assert_eq!(files[0].storage.as_deref(), Some("internal"));
        assert_eq!(files[1].path, None);
    }

    #[tokio::test]
    async fn model_listing_without_paths_is_refused() {
        let mut client = connected(&[reply(
            r#"{"cmdtype":1,"result":0,"sequence":1,"reply":{"file_lists":[{"name":"x.mp4","size":3}]}}"#,
        )])
        .await;
        assert!(matches!(
            client.list_files(&DummyTimer, FileKind::Model, None).await,
            Err(Error::ProtocolViolation(_))
        ));
    }

    fn md5_hex(data: &[u8]) -> String {
        format!("{:x}", md5::compute(data))
    }

    #[tokio::test]
    async fn download_streams_fragments_and_checks_size_and_md5() {
        let data = b"hello world!";
        let final_json = format!(
            r#"{{"cmdtype":4,"result":0,"sequence":1,"reply":{{"offset":6,"total":12,"size":6,"file_md5":"{}"}}}}"#,
            md5_hex(data)
        );
        let mut client = connected(&[
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":0,"total":12,"size":6}}"#,
                &data[..6],
            ),
            reply_with(&final_json, &data[6..]),
        ])
        .await;
        let file = TunnelFile {
            name: "a.3mf".into(),
            path: Some("/userdata/model/a.3mf".into()),
            time: 0,
            size: 12,
            storage: None,
        };
        let mut out = Vec::new();
        let n = client
            .download(&DummyTimer, &file, |chunk| {
                out.extend_from_slice(chunk);
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(n, 12);
        assert_eq!(out, data);
        let sent = written_frames(client.stream());
        assert_eq!(
            core::str::from_utf8(&sent[2].1).unwrap(),
            r#"{"mtype":12289,"cmdtype":4,"sequence":1,"req":{"path":"/userdata/model/a.3mf","offset":0}}"#
        );
    }

    #[tokio::test]
    async fn download_addresses_a_pathless_file_by_name() {
        let mut client = connected(&[reply_with(
            &format!(
                r#"{{"cmdtype":4,"result":0,"sequence":1,"reply":{{"offset":0,"total":1,"size":1,"file_md5":"{}"}}}}"#,
                md5_hex(b"x")
            ),
            b"x",
        )])
        .await;
        let file = TunnelFile {
            name: "old.mp4".into(),
            path: None,
            time: 0,
            size: 1,
            storage: None,
        };
        client
            .download(&DummyTimer, &file, |_| Ok(()))
            .await
            .unwrap();
        let sent = written_frames(client.stream());
        assert!(
            core::str::from_utf8(&sent[2].1)
                .unwrap()
                .contains(r#""file":"old.mp4""#)
        );
    }

    #[tokio::test]
    async fn download_md5_mismatch_is_an_error() {
        let mut client = connected(&[reply_with(
            r#"{"cmdtype":4,"result":0,"sequence":1,"reply":{"offset":0,"total":1,"size":1,"file_md5":"00000000000000000000000000000000"}}"#,
            b"x",
        )])
        .await;
        let file = TunnelFile {
            name: "a".into(),
            path: Some("/a".into()),
            time: 0,
            size: 1,
            storage: None,
        };
        assert!(matches!(
            client.download(&DummyTimer, &file, |_| Ok(())).await,
            Err(Error::ProtocolViolation(_))
        ));
    }

    #[tokio::test]
    async fn running_job_member_skips_the_status_blob() {
        let png = b"\x89PNG....";
        let final_json = format!(
            r#"{{"cmdtype":4,"result":0,"sequence":1,"reply":{{"offset":0,"total":8,"size":8,"file_md5":"{}"}}}}"#,
            md5_hex(png)
        );
        let mut client = connected(&[
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"mem_dl_param_size":12,"total":8,"size":0}}"#,
                br#"{"result":0}"#,
            ),
            reply_with(&final_json, png),
        ])
        .await;
        let out = client
            .read_running_job_member(&DummyTimer, "Metadata/pick_1.png", 1024)
            .await
            .unwrap();
        assert_eq!(out, png);

        let sent = written_frames(client.stream());
        let (json, blob) = p::split_payload(&sent[2].1);
        assert_eq!(
            core::str::from_utf8(json).unwrap(),
            format!(
                r#"{{"mtype":12289,"cmdtype":4,"sequence":1,"req":{{"path":"mem:/16","offset":0,"mem_dl_param_size":{}}}}}"#,
                blob.len()
            )
        );
        assert_eq!(
            core::str::from_utf8(blob).unwrap(),
            r#"{"sequence_id":1,"version":1,"peer_host":"studio","command":"get_project_file","file_rel_path":"Metadata/pick_1.png"}"#
        );
    }

    #[tokio::test]
    async fn refused_running_job_member_is_a_tunnel_reply() {
        let mut client = connected(&[reply_with(
            r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"mem_dl_param_size":12}}"#,
            br#"{"result":1}"#,
        )])
        .await;
        assert!(matches!(
            client
                .read_running_job_member(&DummyTimer, "Metadata/pick_9.png", 1024)
                .await,
            Err(Error::TunnelReply { result: 2, .. })
        ));
        // The stream is cancelled without waiting for a reply, so the session stays usable.
        assert!(!client.is_poisoned());
        let sent = written_frames(client.stream());
        assert_eq!(
            core::str::from_utf8(&sent[3].1).unwrap(),
            r#"{"mtype":12289,"cmdtype":4096,"sequence":2,"req":{"tasks":[1]}}"#
        );
    }

    fn listed(path: Option<&str>, storage: Option<&str>) -> TunnelFile {
        TunnelFile {
            name: "a.3mf".into(),
            path: path.map(Into::into),
            time: 0,
            size: 1,
            storage: storage.map(Into::into),
        }
    }

    #[tokio::test]
    async fn sink_error_cancels_the_stream_and_keeps_the_session() {
        let mut client = connected(&[
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":0,"total":8,"size":4}}"#,
                b"abcd",
            ),
            // A fragment already in flight when the cancel goes out, discarded by sequence.
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":4,"total":8,"size":4}}"#,
                b"efgh",
            ),
            reply(r#"{"cmdtype":4096,"result":0,"sequence":2,"reply":{"tasks":[1]}}"#),
            reply(r#"{"cmdtype":7,"result":0,"sequence":3,"reply":{"storage":["emmc"]}}"#),
        ])
        .await;
        let err = client
            .download(&DummyTimer, &listed(Some("/a"), None), |_| {
                Err(Error::InvalidArgument("disk full".into()))
            })
            .await
            .unwrap_err();
        assert!(matches!(err, Error::InvalidArgument(_)));
        assert!(!client.is_poisoned());
        let sent = written_frames(client.stream());
        assert_eq!(
            core::str::from_utf8(&sent[3].1).unwrap(),
            r#"{"mtype":12289,"cmdtype":4096,"sequence":2,"req":{"tasks":[1]}}"#
        );
        assert_eq!(
            client.media_ability(&DummyTimer).await.unwrap(),
            vec!["emmc"]
        );
    }

    /// A download whose sink fails on the first fragment: the cancel goes out as sequence 2.
    fn sink_failure_script(then: &[Vec<u8>]) -> Vec<Vec<u8>> {
        let mut frames = vec![reply_with(
            r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":0,"total":8,"size":4}}"#,
            b"abcd",
        )];
        frames.extend_from_slice(then);
        frames
    }

    async fn fail_sink<S: AsyncIo>(client: &mut FileTunnelClient<S>) {
        let err = client
            .download(&DummyTimer, &listed(Some("/a"), None), |_| {
                Err(Error::InvalidArgument("disk full".into()))
            })
            .await
            .unwrap_err();
        assert!(matches!(err, Error::InvalidArgument(_)));
    }

    #[tokio::test]
    async fn next_request_discards_late_frames_of_the_cancelled_stream_and_the_cancel_reply() {
        let mut client = connected(&sink_failure_script(&[
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":4,"total":8,"size":4}}"#,
                b"efgh",
            ),
            reply(r#"{"cmdtype":4096,"result":0,"sequence":2,"reply":{"tasks":[1]}}"#),
            reply_with(
                r#"{"cmdtype":4,"result":0,"sequence":1,"reply":{"offset":8,"total":8,"size":0}}"#,
                b"",
            ),
            reply(r#"{"cmdtype":7,"result":0,"sequence":3,"reply":{"storage":["emmc"]}}"#),
        ]))
        .await;
        fail_sink(&mut client).await;
        assert_eq!(
            client.media_ability(&DummyTimer).await.unwrap(),
            vec!["emmc"]
        );
        assert!(!client.is_poisoned());
        // Both terminal frames retired their sequences; the cancelled stream's is gone.
        assert!(client.stale_sequences.is_empty());
    }

    #[tokio::test]
    async fn stale_frames_past_their_budget_poison_the_session() {
        let mut script = Vec::new();
        for _ in 0..=CANCEL_MAX_SKIPPED_FRAMES {
            script.push(reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":4,"total":8,"size":4}}"#,
                b"efgh",
            ));
        }
        let mut client = connected(&sink_failure_script(&script)).await;
        fail_sink(&mut client).await;
        assert!(client.media_ability(&DummyTimer).await.is_err());
        assert!(client.is_poisoned());
    }

    #[tokio::test]
    async fn failing_to_send_the_cancel_poisons_the_session() {
        let mut client = connected(&[]).await;
        client.stream = MockIo::failing(embedded_io_async::ErrorKind::BrokenPipe);
        client.abandon(&DummyTimer, 1).await;
        assert!(client.is_poisoned());
    }

    #[tokio::test]
    async fn file_member_is_read_by_path_and_storage() {
        let mut client = connected(&[
            reply_with(
                r#"{"cmdtype":2,"result":1,"sequence":1,"reply":{"path":"/m/a.3mf#Metadata/plate_1.png","size":3,"continue":true}}"#,
                b"abc",
            ),
            reply_with(
                r#"{"cmdtype":2,"result":0,"sequence":1,"reply":{"path":"/m/a.3mf#Metadata/plate_1.png","size":2}}"#,
                b"de",
            ),
        ])
        .await;
        let data = client
            .read_file_member(
                &DummyTimer,
                &listed(Some("/m/a.3mf"), Some("emmc")),
                "Metadata/plate_1.png",
                64,
            )
            .await
            .unwrap();
        assert_eq!(data.as_deref(), Some(&b"abcde"[..]));
        let sent = written_frames(client.stream());
        assert_eq!(
            core::str::from_utf8(&sent[2].1).unwrap(),
            r##"{"mtype":12289,"cmdtype":2,"sequence":1,"req":{"paths":["/m/a.3mf#Metadata/plate_1.png"],"storage":"emmc"}}"##
        );
    }

    #[tokio::test]
    async fn file_member_over_its_cap_is_an_invalid_project_file() {
        let mut client = connected(&[reply_with(
            r#"{"cmdtype":2,"result":0,"sequence":1,"reply":{"path":"/m/a.3mf#Metadata/plate_1.png","size":5}}"#,
            b"abcde",
        )])
        .await;
        let result = client
            .read_file_member(
                &DummyTimer,
                &listed(Some("/m/a.3mf"), None),
                "Metadata/plate_1.png",
                4,
            )
            .await;
        assert!(
            matches!(&result, Err(Error::InvalidProjectFile(m)) if m.contains("4 byte limit")),
            "{result:?}"
        );
        assert!(!client.is_poisoned());
    }

    #[tokio::test]
    async fn missing_file_member_is_none() {
        for (label, body) in [
            // The X2D's shape: a final 14 with a size-0 reply (open-bamboo-networking capture).
            (
                "result 14, size 0",
                r##"{"cmdtype":2,"result":14,"sequence":1,"reply":{"path":"/m/a.3mf#x","size":0,"thumbnail":"/m/a.3mf#x"}}"##,
            ),
            // Studio keys "missing" on size 0.
            (
                "result 0, size 0",
                r#"{"cmdtype":2,"result":0,"sequence":1,"reply":{"path":"/m/a.3mf#x","size":0}}"#,
            ),
        ] {
            let mut client = connected(&[reply(body)]).await;
            let data = client
                .read_file_member(&DummyTimer, &listed(Some("/m/a.3mf"), None), "x", 64)
                .await
                .unwrap();
            assert_eq!(data, None, "{label}");
        }
    }

    #[tokio::test]
    async fn result_14_with_data_or_no_reply_is_an_error() {
        for body in [
            r#"{"cmdtype":2,"result":14,"sequence":1,"reply":{"path":"/m/a.3mf#x","size":3}}"#,
            r#"{"cmdtype":2,"result":14,"sequence":1}"#,
        ] {
            let mut client = connected(&[reply(body)]).await;
            let err = client
                .read_file_member(&DummyTimer, &listed(Some("/m/a.3mf"), None), "x", 64)
                .await
                .unwrap_err();
            assert!(
                matches!(err, Error::TunnelReply { result: 14, .. }),
                "{body}: {err:?}"
            );
        }
    }

    #[tokio::test]
    async fn file_member_needs_a_listed_path() {
        let mut client = connected(&[]).await;
        assert!(matches!(
            client
                .read_file_member(&DummyTimer, &listed(None, None), "x", 64)
                .await,
            Err(Error::InvalidArgument(_))
        ));
    }

    #[tokio::test]
    async fn delete_uses_paths_or_bare_names() {
        let mut client = connected(&[
            reply(r#"{"cmdtype":3,"result":0,"sequence":1}"#),
            reply(r#"{"cmdtype":3,"result":0,"sequence":2}"#),
        ])
        .await;
        client
            .delete_file(&DummyTimer, &listed(Some("/m/a.3mf"), None))
            .await
            .unwrap();
        client
            .delete_file(&DummyTimer, &listed(None, None))
            .await
            .unwrap();
        let sent = written_frames(client.stream());
        assert_eq!(
            core::str::from_utf8(&sent[2].1).unwrap(),
            r#"{"mtype":12289,"cmdtype":3,"sequence":1,"req":{"paths":["/m/a.3mf"]}}"#
        );
        assert_eq!(
            core::str::from_utf8(&sent[3].1).unwrap(),
            r#"{"mtype":12289,"cmdtype":3,"sequence":2,"req":{"delete":["a.3mf"]}}"#
        );
    }

    #[tokio::test]
    async fn upload_pipelines_chunks_with_the_md5_on_the_last() {
        let data = vec![7u8; 2048 + 100];
        let mut client = connected(&[
            // `FILE_EXIST` continues and overwrites, as Studio does.
            reply(r#"{"cmdtype":5,"result":19,"sequence":1,"reply":{"chunk_size":1,"offset":0}}"#),
            reply(r#"{"cmdtype":5,"result":0,"sequence":1}"#),
        ])
        .await;
        client
            .upload(&DummyTimer, "emmc", "job.gcode.3mf", &data[..])
            .await
            .unwrap();
        let sent = written_frames(client.stream());
        assert_eq!(
            core::str::from_utf8(&sent[2].1).unwrap(),
            r#"{"mtype":12289,"cmdtype":5,"sequence":1,"req":{"type":"model","storage":"emmc","path":"job.gcode.3mf","total":2148}}"#
        );
        // Three 1 KiB-or-less chunks on the init's sequence, all written before any reply is read.
        let chunks: Vec<_> = sent[3..].iter().map(|(_, p)| p::split_payload(p)).collect();
        assert_eq!(chunks.len(), 3);
        let json = |i: usize| core::str::from_utf8(chunks[i].0).unwrap();
        assert_eq!(
            json(0),
            r#"{"mtype":12289,"cmdtype":5,"sequence":1,"req":{"frag_id":0,"offset":0,"size":1024}}"#
        );
        assert_eq!(
            json(1),
            r#"{"mtype":12289,"cmdtype":5,"sequence":1,"req":{"frag_id":1,"offset":1024,"size":1024}}"#
        );
        assert_eq!(
            json(2),
            format!(
                r#"{{"mtype":12289,"cmdtype":5,"sequence":1,"req":{{"frag_id":2,"offset":2048,"size":100,"file_md5":"{}"}}}}"#,
                md5_hex(&data)
            )
        );
        let rejoined: Vec<u8> = chunks
            .iter()
            .flat_map(|(_, bin)| bin.iter().copied())
            .collect();
        assert_eq!(rejoined, data);
    }

    #[tokio::test]
    async fn resumed_upload_hashes_the_whole_file() {
        // Distinct bytes, so an MD5 over only the sent tail would differ from the whole file's.
        let data: Vec<u8> = (0..2148usize).map(|i| (i % 253) as u8).collect();
        let mut client = connected(&[
            reply(
                r#"{"cmdtype":5,"result":1,"sequence":1,"reply":{"chunk_size":1,"offset":1024}}"#,
            ),
            reply(r#"{"cmdtype":5,"result":0,"sequence":1}"#),
        ])
        .await;
        client
            .upload(&DummyTimer, "emmc", "job.gcode.3mf", &data[..])
            .await
            .unwrap();
        let sent = written_frames(client.stream());
        let chunks: Vec<_> = sent[3..].iter().map(|(_, p)| p::split_payload(p)).collect();
        assert_eq!(chunks.len(), 2);
        let json = |i: usize| core::str::from_utf8(chunks[i].0).unwrap();
        assert_eq!(
            json(0),
            r#"{"mtype":12289,"cmdtype":5,"sequence":1,"req":{"frag_id":0,"offset":1024,"size":1024}}"#
        );
        assert_eq!(
            json(1),
            format!(
                r#"{{"mtype":12289,"cmdtype":5,"sequence":1,"req":{{"frag_id":1,"offset":2048,"size":100,"file_md5":"{}"}}}}"#,
                md5_hex(&data)
            )
        );
        let rejoined: Vec<u8> = chunks
            .iter()
            .flat_map(|(_, bin)| bin.iter().copied())
            .collect();
        assert_eq!(rejoined, data[1024..]);
    }

    /// The trace of a resumed upload whose printer answers the last chunk with `final_result`.
    async fn resumed_trace(md5: UploadMd5, data: &[u8], final_result: i64) -> UploadTrace {
        let mut client = connected(&[
            reply(
                r#"{"cmdtype":5,"result":19,"sequence":1,"reply":{"chunk_size":1,"offset":1024}}"#,
            ),
            reply(&format!(
                r#"{{"cmdtype":5,"result":{final_result},"sequence":1}}"#
            )),
        ])
        .await;
        let options = UploadTestOptions {
            md5,
            ..Default::default()
        };
        let mut trace = UploadTrace::default();
        let result = client
            .upload_traced(&DummyTimer, "emmc", "a.3mf", data, options, &mut trace)
            .await;
        assert_eq!(result.is_ok(), final_result == 0, "{result:?}");
        let sent = written_frames(client.stream());
        let (last, _) = p::split_payload(&sent.last().unwrap().1);
        let md5 = trace.file_md5.as_deref().unwrap();
        assert!(core::str::from_utf8(last).unwrap().contains(md5));
        trace
    }

    /// Both forms of a resumed upload's MD5, and a refusal that keeps its trace (#852).
    #[tokio::test]
    async fn a_traced_upload_records_the_exchange() {
        let data: Vec<u8> = (0..2148usize).map(|i| (i % 253) as u8).collect();
        for (md5, covered, final_result) in [
            (UploadMd5::WholeFile, &data[..], 0),
            (UploadMd5::FromOffset, &data[1024..], 23),
        ] {
            assert_eq!(
                resumed_trace(md5, &data, final_result).await,
                UploadTrace {
                    init_result: Some(19),
                    chunk_size_kib: Some(1),
                    offset: Some(1024),
                    sent_to: Some(2148),
                    file_md5: Some(md5_hex(covered)),
                    final_result: Some(final_result),
                }
            );
        }
    }

    /// Fails every read at or past its limit.
    struct FailsAt<'a>(&'a [u8], u64);

    impl crate::upload::UploadSource for FailsAt<'_> {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }

        async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
            if offset >= self.1 {
                return Err(Error::Cancelled);
            }
            self.0.read_at(offset, buf).await
        }
    }

    #[tokio::test]
    async fn a_source_error_after_a_chunk_cancels_only_when_asked() {
        for cancel_on_source_error in [false, true] {
            let mut client = connected(&[reply(UPLOAD_INIT)]).await;
            let options = UploadTestOptions {
                cancel_on_source_error,
                ..Default::default()
            };
            let mut trace = UploadTrace::default();
            let source = FailsAt(&[7; 3000], 1024);
            let err = client
                .upload_traced(&DummyTimer, "emmc", "a.3mf", source, options, &mut trace)
                .await
                .unwrap_err();
            assert!(matches!(err.upload_cause(), Error::Cancelled), "{err:?}");
            assert_eq!((trace.sent_to, trace.final_result), (Some(1024), None));
            assert_eq!(client.is_poisoned(), !cancel_on_source_error);
            let sent = written_frames(client.stream());
            let last = String::from_utf8_lossy(&sent.last().unwrap().1).into_owned();
            assert_eq!(
                last.contains(r#""cmdtype":4096"#),
                cancel_on_source_error,
                "{last}"
            );
        }
    }

    /// A source that hands back at most 5 bytes per read.
    struct Trickle<'a>(&'a [u8]);

    impl crate::upload::UploadSource for Trickle<'_> {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }

        async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
            let rest = &self.0[offset as usize..];
            let n = rest.len().min(buf.len()).min(5);
            buf[..n].copy_from_slice(&rest[..n]);
            Ok(n)
        }
    }

    #[tokio::test]
    async fn short_reads_still_fill_every_chunk() {
        let data: Vec<u8> = (0..2148usize).map(|i| (i % 253) as u8).collect();
        let mut client = connected(&[
            reply(r#"{"cmdtype":5,"result":1,"sequence":1,"reply":{"chunk_size":1,"offset":0}}"#),
            reply(r#"{"cmdtype":5,"result":0,"sequence":1}"#),
        ])
        .await;
        client
            .upload(&DummyTimer, "emmc", "job.gcode.3mf", Trickle(&data))
            .await
            .unwrap();
        let sent = written_frames(client.stream());
        let chunks: Vec<_> = sent[3..].iter().map(|(_, p)| p::split_payload(p)).collect();
        let sizes: Vec<usize> = chunks.iter().map(|(_, bin)| bin.len() as usize).collect();
        assert_eq!(sizes, [1024, 1024, 100]);
        assert!(
            core::str::from_utf8(chunks[2].0)
                .unwrap()
                .contains(&md5_hex(&data))
        );
        let rejoined: Vec<u8> = chunks
            .iter()
            .flat_map(|(_, bin)| bin.iter().copied())
            .collect();
        assert_eq!(rejoined, data);
    }

    #[tokio::test]
    async fn unusable_upload_init_is_cancelled() {
        // A zero chunk size can't be sent; the printer is left expecting chunks, so cancel.
        let mut client = connected(&[
            reply(r#"{"cmdtype":5,"result":1,"sequence":1,"reply":{"chunk_size":0,"offset":0}}"#),
            reply(r#"{"cmdtype":4096,"result":0,"sequence":2,"reply":{"tasks":[1]}}"#),
        ])
        .await;
        // The printer accepted a new name (`CONTINUE`), so a file may remain, but none was replaced.
        let err = client
            .upload(&DummyTimer, "emmc", "a.3mf", &b"data"[..])
            .await
            .unwrap_err();
        match &err {
            Error::UploadIncomplete {
                path,
                may_have_replaced: false,
                cause,
            } if path == "a.3mf" => {
                assert!(matches!(**cause, Error::ProtocolViolation(_)), "{cause:?}")
            }
            other => panic!("expected UploadIncomplete for a new name, got {other:?}"),
        }
        let sent = written_frames(client.stream());
        assert_eq!(
            core::str::from_utf8(&sent[3].1).unwrap(),
            r#"{"mtype":12289,"cmdtype":4096,"sequence":2,"req":{"tasks":[1]}}"#
        );
        // Neither TASK_CANCEL's frames nor anything after it is a FILE_DEL: nothing is deleted.
        assert_eq!(sent.len(), 4, "init, cancel and nothing else: {sent:?}");
        assert!(!client.is_poisoned());
    }

    #[tokio::test]
    async fn failed_upload_over_an_existing_name_may_have_replaced_it() {
        let mut client = connected(&[
            reply(
                r#"{"cmdtype":5,"result":19,"sequence":1,"reply":{"chunk_size":255,"offset":0}}"#,
            ),
            reply(r#"{"cmdtype":5,"result":23,"sequence":1}"#),
        ])
        .await;
        let err = client
            .upload(&DummyTimer, "emmc", "a.3mf", &b"data"[..])
            .await
            .unwrap_err();
        match &err {
            Error::UploadIncomplete {
                may_have_replaced: true,
                cause,
                ..
            } => assert!(
                matches!(**cause, Error::TunnelReply { result: 23, .. }),
                "{cause:?}"
            ),
            other => panic!("expected UploadIncomplete over FILE_EXIST, got {other:?}"),
        }
        assert!(matches!(err.upload_cause(), Error::TunnelReply { .. }));
        // Handshake (two frames), init, the one chunk, and no FILE_DEL after the failure.
        let sent = written_frames(client.stream());
        assert_eq!(sent.len(), 4, "{sent:?}");
        assert!(
            !sent
                .iter()
                .any(|(_, payload)| payload.windows(11).any(|w| w == br#""cmdtype":3"#)),
            "no FILE_DEL"
        );
        assert!(!client.is_poisoned());
    }

    #[tokio::test]
    async fn refused_upload_init_sends_no_chunks() {
        let mut client = connected(&[reply(r#"{"cmdtype":5,"result":20,"sequence":1}"#)]).await;
        let err = client
            .upload(&DummyTimer, "emmc", "big.3mf", &b"data"[..])
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            Error::TunnelReply {
                command: "FILE_UPLOAD",
                result: 20
            }
        ));
        assert_eq!(written_frames(client.stream()).len(), 3);
        assert!(!client.is_poisoned());
    }

    #[tokio::test]
    async fn fragments_past_the_declared_total_are_refused() {
        // A printer that keeps sending past `total` must not grow the caller's buffer.
        let mut client = connected(&[
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":0,"total":4,"size":4}}"#,
                b"abcd",
            ),
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":4,"total":4,"size":4}}"#,
                b"efgh",
            ),
        ])
        .await;
        let file = TunnelFile {
            name: "a".into(),
            path: Some("/a".into()),
            time: 0,
            size: 4,
            storage: None,
        };
        assert!(matches!(
            client.download(&DummyTimer, &file, |_| Ok(())).await,
            Err(Error::ProtocolViolation(_))
        ));
        assert!(client.is_poisoned());
    }

    #[tokio::test]
    async fn frame_over_the_payload_limit_is_refused() {
        let mut client = connected(&[reply(
            r#"{"cmdtype":7,"reply":{"storage":["emmc"]},"result":0,"sequence":1}"#,
        )])
        .await
        .with_max_frame_payload(16);
        assert!(matches!(
            client.media_ability(&DummyTimer).await,
            Err(Error::ProtocolViolation(_))
        ));
        assert!(client.is_poisoned());
    }

    #[tokio::test]
    async fn running_job_member_over_the_limit_is_refused() {
        let mut client = connected(&[
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"mem_dl_param_size":12}}"#,
                br#"{"result":0}"#,
            ),
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":0,"total":5000,"size":4}}"#,
                b"abcd",
            ),
        ])
        .await;
        assert!(matches!(
            client
                .read_running_job_member(&DummyTimer, "Metadata/pick_1.png", 100)
                .await,
            Err(Error::InvalidProjectFile(_))
        ));
    }

    #[tokio::test]
    async fn running_job_member_over_the_buffer_is_an_invalid_argument() {
        let mut client = connected(&[
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"mem_dl_param_size":12}}"#,
                br#"{"result":0}"#,
            ),
            reply_with(
                r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":0,"total":5000,"size":4}}"#,
                b"abcd",
            ),
        ])
        .await;
        let mut out = [0u8; 100];
        assert!(matches!(
            client
                .read_running_job_member_into(&DummyTimer, "Metadata/pick_1.png", &mut out)
                .await,
            Err(Error::InvalidArgument(_))
        ));
    }

    /// A clock that jumps to whatever happens next: a frame arriving on its [`LateIo`], or a deadline.
    #[derive(Default)]
    struct LateClock {
        now_ms: core::cell::Cell<u64>,
        /// When the frame a pending read waits for arrives; `None` if there is none.
        arrival_ms: core::cell::Cell<Option<u64>>,
    }

    impl TimerProvider for LateClock {
        async fn sleep(&self, duration: core::time::Duration) -> Result<(), crate::io::TimerError> {
            let end = self.now_ms.get() + duration.as_millis() as u64;
            core::future::poll_fn(|cx| match self.arrival_ms.take() {
                Some(at) if at < end => {
                    // The frame comes first: let the read this races against take it.
                    self.now_ms.set(at);
                    cx.waker().wake_by_ref();
                    core::task::Poll::Pending
                }
                _ => {
                    self.now_ms.set(end);
                    core::task::Poll::Ready(())
                }
            })
            .await;
            Ok(())
        }

        fn now_millis(&self) -> u64 {
            self.now_ms.get()
        }
    }

    /// A stream whose frames each arrive at a set time on a [`LateClock`], then silence.
    struct LateIo<'a> {
        clock: &'a LateClock,
        frames: Vec<(u64, Vec<u8>)>,
    }

    impl embedded_io_async::ErrorType for LateIo<'_> {
        type Error = embedded_io_async::ErrorKind;
    }

    impl embedded_io_async::Read for LateIo<'_> {
        async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
            core::future::poll_fn(|_| {
                let Some((at, bytes)) = self.frames.first_mut() else {
                    return core::task::Poll::Pending;
                };
                if *at > self.clock.now_ms.get() {
                    self.clock.arrival_ms.set(Some(*at));
                    return core::task::Poll::Pending;
                }
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                bytes.drain(..n);
                if bytes.is_empty() {
                    self.frames.remove(0);
                }
                core::task::Poll::Ready(Ok(n))
            })
            .await
        }
    }

    impl embedded_io_async::Write for LateIo<'_> {
        async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
            Ok(buf.len())
        }

        async fn flush(&mut self) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    /// A connected session with a printer that sends each frame at its time, in seconds.
    fn late_session<'a>(
        clock: &'a LateClock,
        frames: &[(u64, Vec<u8>)],
    ) -> FileTunnelClient<LateIo<'a>> {
        FileTunnelClient {
            stream: LateIo {
                clock,
                frames: frames
                    .iter()
                    .map(|(secs, frame)| (secs * 1000, frame.clone()))
                    .collect(),
            },
            max_frame_payload: crate::file_tunnel::DEFAULT_MAX_FRAME_PAYLOAD,
            frame_seq: 0,
            next_sequence: 1,
            stale_sequences: Vec::new(),
            reply_owed: false,
        }
    }

    /// Uploads a one-chunk file to a printer that sends each frame at its time, in seconds.
    ///
    /// Returns the result, whether the session is poisoned, and the time it took, in seconds.
    async fn upload_against(frames: &[(u64, &str)]) -> (Result<(), Error>, bool, u64) {
        let clock = LateClock::default();
        let frames: Vec<_> = frames.iter().map(|(at, json)| (*at, reply(json))).collect();
        let mut client = late_session(&clock, &frames);
        let result = client.upload(&clock, "emmc", "a.3mf", &b"data"[..]).await;
        (result, client.is_poisoned(), clock.now_millis() / 1000)
    }

    const UPLOAD_INIT: &str =
        r#"{"cmdtype":5,"result":1,"sequence":1,"reply":{"chunk_size":1,"offset":0}}"#;
    const UPLOAD_PROGRESS: &str = r#"{"cmdtype":5,"result":1,"sequence":1}"#;
    const UPLOAD_DONE: &str = r#"{"cmdtype":5,"result":0,"sequence":1}"#;
    const NOTIFY: &str = r#"{"cmdtype":256,"sequence":0,"notify":{}}"#;

    #[tokio::test]
    async fn a_final_upload_reply_may_take_longer_than_an_ordinary_one() {
        let (result, poisoned, secs) =
            upload_against(&[(0, UPLOAD_INIT), (299, UPLOAD_DONE)]).await;
        result.unwrap();
        assert!(!poisoned);
        assert_eq!(secs, 299);
    }

    #[tokio::test]
    async fn other_frames_do_not_extend_the_wait_for_the_final_upload_reply() {
        let (result, poisoned, secs) = upload_against(&[
            (0, UPLOAD_INIT),
            (100, UPLOAD_PROGRESS),
            (200, NOTIFY),
            (301, UPLOAD_DONE),
        ])
        .await;
        let err = result.unwrap_err();
        assert!(
            matches!(err.upload_cause(), Error::Network(SocketError::TimedOut)),
            "{err:?}"
        );
        assert!(poisoned);
        assert_eq!(secs, 300);
    }

    #[tokio::test]
    async fn an_upload_without_a_final_reply_fails_at_the_deadline() {
        let (result, poisoned, secs) = upload_against(&[(0, UPLOAD_INIT)]).await;
        let err = result.unwrap_err();
        assert!(matches!(err, Error::UploadIncomplete { .. }), "{err:?}");
        assert!(
            matches!(err.upload_cause(), Error::Network(SocketError::TimedOut)),
            "{err:?}"
        );
        assert!(poisoned);
        assert_eq!(secs, 300);
    }

    /// Only the final reply gets the long wait: the init's reply has an ordinary read's 30 s.
    #[tokio::test]
    async fn an_unanswered_upload_init_fails_after_an_ordinary_read() {
        let (result, poisoned, secs) = upload_against(&[(31, UPLOAD_INIT)]).await;
        assert!(
            matches!(result, Err(Error::Network(SocketError::TimedOut))),
            "{result:?}"
        );
        assert!(poisoned);
        assert_eq!(secs, 30);
    }

    #[tokio::test]
    async fn a_notify_does_not_extend_the_wait_for_the_upload_init_reply() {
        let (result, poisoned, secs) = upload_against(&[(20, NOTIFY), (31, UPLOAD_INIT)]).await;
        assert!(
            matches!(result, Err(Error::Network(SocketError::TimedOut))),
            "{result:?}"
        );
        assert!(poisoned);
        assert_eq!(secs, 30);
    }

    /// A reply to some other request, neither ours nor a cancelled stream's.
    const UNRELATED: &str = r#"{"cmdtype":3,"sequence":99,"result":0}"#;
    /// The reply to a [`FileTunnelClient::media_ability`] sent as sequence 1.
    const STORAGES: &str = r#"{"cmdtype":7,"result":0,"sequence":1,"reply":{"storage":["emmc"]}}"#;

    /// Regression (#903): each skipped frame used to start the 30 s again.
    #[tokio::test]
    async fn unrelated_frames_do_not_extend_the_wait_for_a_single_reply() {
        for other in [NOTIFY, UNRELATED] {
            let clock = LateClock::default();
            let frames: Vec<_> = (1..=5).map(|i| (i * 20, reply(other))).collect();
            let mut client = late_session(&clock, &frames);
            let result = client.media_ability(&clock).await;
            assert!(
                matches!(result, Err(Error::Network(SocketError::TimedOut))),
                "{other}: {result:?}"
            );
            assert!(client.is_poisoned(), "{other}");
            assert_eq!(clock.now_millis(), 30_000, "{other}");
        }
    }

    #[tokio::test]
    async fn a_single_reply_after_other_frames_but_in_time_is_returned() {
        let clock = LateClock::default();
        let mut client = late_session(
            &clock,
            &[
                (10, reply(NOTIFY)),
                (20, reply(UNRELATED)),
                (29, reply(STORAGES)),
            ],
        );
        assert_eq!(client.media_ability(&clock).await.unwrap(), ["emmc"]);
        assert!(!client.is_poisoned());
    }

    /// Frames of a cancelled stream restart the wait for the next reply; other frames still don't.
    #[tokio::test]
    async fn late_frames_of_a_cancelled_stream_extend_the_wait_for_a_single_reply() {
        const FRAGMENT: &str =
            r#"{"cmdtype":4,"result":1,"sequence":50,"reply":{"offset":4,"total":8,"size":4}}"#;
        let stream = [
            (20, reply_with(FRAGMENT, b"efgh")),
            (40, reply_with(FRAGMENT, b"efgh")),
        ];

        let clock = LateClock::default();
        let mut client = late_session(&clock, &[&stream[..], &[(69, reply(STORAGES))]].concat());
        client.mark_stale(50);
        assert_eq!(client.media_ability(&clock).await.unwrap(), ["emmc"]);
        assert!(!client.is_poisoned());

        let clock = LateClock::default();
        let then = [(60, reply(NOTIFY)), (71, reply(STORAGES))];
        let mut client = late_session(&clock, &[&stream[..], &then[..]].concat());
        client.mark_stale(50);
        let result = client.media_ability(&clock).await;
        assert!(
            matches!(result, Err(Error::Network(SocketError::TimedOut))),
            "{result:?}"
        );
        assert_eq!(clock.now_millis(), 70_000);
    }

    /// A streamed reply keeps 30 s per frame, whatever kind of frame it is.
    #[tokio::test]
    async fn a_download_may_run_longer_than_one_reply() {
        let last = format!(
            r#"{{"cmdtype":4,"result":0,"sequence":1,"reply":{{"offset":4,"total":8,"size":4,"file_md5":"{}"}}}}"#,
            md5_hex(b"abcdefgh")
        );
        let clock = LateClock::default();
        let mut client = late_session(
            &clock,
            &[
                (
                    25,
                    reply_with(
                        r#"{"cmdtype":4,"result":1,"sequence":1,"reply":{"offset":0,"total":8,"size":4}}"#,
                        b"abcd",
                    ),
                ),
                (50, reply(NOTIFY)),
                (75, reply_with(&last, b"efgh")),
            ],
        );
        let size = client
            .download(&clock, &listed(Some("/a"), None), |_| Ok(()))
            .await
            .unwrap();
        assert_eq!(size, 8);
        assert!(!client.is_poisoned());
    }

    /// The request is over once its final frame is read, whether or not the body makes sense (#882).
    #[tokio::test]
    async fn an_unparsable_final_body_keeps_the_session() {
        let mut client = connected(&[
            reply(r#"{"cmdtype":4,"result":0,"sequence":1,"reply":{"offset":"x"}}"#),
            reply(r#"{"cmdtype":7,"result":0,"sequence":2,"reply":{"storage":["emmc"]}}"#),
        ])
        .await;
        let result = client
            .download(&DummyTimer, &listed(Some("/a"), None), |_| Ok(()))
            .await;
        assert!(matches!(result, Err(Error::Serialization(_))), "{result:?}");
        assert!(!client.is_poisoned());
        assert_eq!(client.media_ability(&DummyTimer).await.unwrap(), ["emmc"]);
    }

    /// A reply with no `result` doesn't say that the request is over (#882).
    #[tokio::test]
    async fn a_reply_without_a_result_poisons_the_session() {
        let mut client = connected(&[reply(r#"{"cmdtype":3,"sequence":1}"#)]).await;
        let result = client
            .delete_file(&DummyTimer, &listed(Some("/a"), None))
            .await;
        assert!(
            matches!(result, Err(Error::ProtocolViolation(_))),
            "{result:?}"
        );
        assert!(client.is_poisoned());
    }

    /// `FILE_EXIST` is never taken as an upload's last reply, not even after the last chunk (#882).
    #[tokio::test]
    async fn a_file_exist_after_the_last_chunk_poisons_the_session() {
        let mut client = connected(&[
            reply(UPLOAD_INIT),
            reply(r#"{"cmdtype":5,"result":19,"sequence":1}"#),
        ])
        .await;
        let err = client
            .upload(&DummyTimer, "emmc", "a.3mf", &b"data"[..])
            .await
            .unwrap_err();
        assert!(
            matches!(err.upload_cause(), Error::TunnelReply { result: 19, .. }),
            "{err:?}"
        );
        assert!(client.is_poisoned());
    }
}
