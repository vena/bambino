//! # Lightweight, Transport-Agnostic MQTT v3.1.1 Client Session
//!
//! Implements a dedicated async MQTT client designed to execute over our abstract
//! `AsyncIo` trait bounds. This custom client facilitates secure MQTTS connection
//! negotiations, subscription registrations, QoS 1 publish queues, keep-alive frames,
//! and write-channel zombie detection [REF-MQTT-CONN] [REF-MQTT-ZOMBIE].
//!
//! Designed for absolute execution safety across standard hosts, ESP-IDF microcontrollers,
//! and bare-metal Embassy targets.

#[cfg(not(feature = "std"))]
use alloc::collections::BTreeMap;
#[cfg(not(feature = "std"))]
use alloc::collections::VecDeque;
#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

#[cfg(feature = "std")]
use std::collections::BTreeMap;
#[cfg(feature = "std")]
use std::collections::VecDeque;

use core::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};

use crate::client::dummy::DummyTimer;
use crate::error::Error;
use crate::io::{AsyncIo, Raced, SocketError, TimerProvider, race};

mod codec;
use codec::{
    PACKET_TYPE_CONNACK, PACKET_TYPE_PINGRESP, PACKET_TYPE_PUBACK, PACKET_TYPE_PUBLISH,
    PACKET_TYPE_SUBACK, encode_connect, encode_pingreq, encode_puback, encode_publish_qos1,
    encode_subscribe,
};

mod frame;
pub(crate) use frame::MQTT_WRITE_TIMEOUT_SECS;
use frame::{FrameReadState, MQTT_MAX_PAYLOAD_BYTES, MQTT_READ_TIMEOUT_SECS, read_exact_packet};

mod pending;
pub(crate) use pending::{Claimed, PendingMessage};

/// Monotonic counter for generating unique MQTT client IDs across connections.
/// Each `connect()` call increments this to avoid stale QoS 1 queue conflicts
/// when the broker hasn't fully torn down a prior session's TCP socket.
static CONNECTION_COUNTER: AtomicU32 = AtomicU32::new(0);

pub(crate) const MQTT_IN_FLIGHT_LIMIT: usize = 200;
/// How long an unacknowledged QoS 1 packet id is kept in `in_flight` before `tick_zombie_check`
/// drops it.
///
/// Entries used to be removed *only* by a matching PUBACK, so a broker that dropped PUBACKs
/// leaked them permanently: once 200 accumulated, every later `publish_command` failed forever
/// against a condition nothing could clear. Set well above `MQTT_ZOMBIE_TIMEOUT_SECS` so a
/// genuinely slow ack is never aged out before the zombie check has had its say — this is a
/// leak backstop, not a retransmission policy (QoS 1 redelivery is the broker's job).
pub(crate) const MQTT_IN_FLIGHT_TTL_SECS: u32 = 120;
/// Seconds a published command may go unanswered before [`MqttClient::tick_zombie_check`] reports [`Liveness::WriteZombie`].
pub const MQTT_ZOMBIE_TIMEOUT_SECS: u32 = 10;
pub(crate) const MQTT_STALE_CONNECTION_SECS: u32 = 60;

/// How long the connection may go with no client-to-broker traffic before
/// `poll_telemetry` sends a keepalive PINGREQ. A file transfer on the same task sends it between
/// chunks instead (`.claude/rules/transfer-keepalive.md`).
///
/// `MQTT_KEEP_ALIVE_SECS` (30) obliges this client to send *something* within 1.5× that
/// window — 45s — or the broker drops the connection (MQTT 3.1.1 §3.1.2.10). Nothing in the
/// library honored that: only the CLI's monitor sent pings, on its own timer, so a
/// library-only consumer following README's "connect, then `poll_telemetry()` in a loop"
/// sent zero bytes and was dropped after ~45s — surfacing as a bare I/O error, since
/// `MQTT_STALE_CONNECTION_SECS` (60) could not even report staleness before the disconnect.
///
/// 20s sits below the 45s broker deadline with room for the ping to cross the link. Reads in
/// `poll_wire` are bounded by the time until the next ping is due (`read_budget_ms`), so a
/// ping goes out within this interval of the last outbound frame however a poll starts and
/// even on a link with no inbound telemetry at all; the `MQTT_READ_TIMEOUT_SECS` (30) wait is
/// not shortened for the caller (#734).
pub(crate) const MQTT_PING_INTERVAL_SECS: u64 = 20;

/// How long [`MqttClient::drain_available`] waits for the next frame before deciding nothing more is
/// arriving, in milliseconds.
///
/// This is the stall a file transfer pays at each service tick when the broker is quiet, so it
/// has to be small against a transfer chunk (a 64 KiB FTPS write takes tens of milliseconds to
/// seconds on a LAN or Wi-Fi link). It also has to be long enough for a frame the broker has
/// already sent to cross the stack: 10 ms covers the TLS record and socket hop on every target,
/// and a frame that is still arriving when it expires is not lost, because `read_state` resumes
/// it on the next tick or the next `poll_telemetry` (`.claude/rules/wire-read-deadline.md`).
/// One tick per [`TRANSFER_SERVICE_INTERVAL_MS`] makes the cost at most 1% of transfer time.
pub(crate) const MQTT_DRAIN_READ_BUDGET_MS: u64 = 10;

/// Most frames [`MqttClient::drain_available`] reads in one call.
///
/// Bounds the time one service tick can take when the broker is sending steadily: eight frames
/// is more than the printer publishes between ticks (about one report a second, plus the
/// acknowledgements of this client's own commands), so a steady stream is caught up on within
/// a tick or two, and a burst cannot hold a transfer chunk back for long.
pub(crate) const MQTT_DRAIN_MAX_FRAMES: usize = 8;

/// How often a transfer reads MQTT frames between chunks, in milliseconds.
///
/// The keep-alive check runs on every chunk because it only writes when a ping is due. The read
/// is the part with a cost (up to [`MQTT_DRAIN_READ_BUDGET_MS`] of waiting), so it runs at most
/// this often. One second keeps up with the printer's report rate, so the socket buffer never
/// holds more than a few reports, without slowing a fast transfer.
pub(crate) const TRANSFER_SERVICE_INTERVAL_MS: u64 = 1000;

/// Most PUBLISH packets [`MqttClient::connect`] accepts while it waits for the SUBACK.
///
/// A broker sends the SUBACK within moments, and the printer reports about once a second, so a
/// real one stays far below this. It ends a handshake that a peer streaming messages and never
/// acknowledging the subscription would hold open. The buffer they go to is bounded in bytes by
/// `push_pending`.
pub(crate) const MQTT_MAX_PUBLISHES_BEFORE_SUBACK: usize = 32;

// ============================================================================
// MQTT Client Session Management
// ============================================================================

/// Incoming MQTT message details parsed from the wire.
#[derive(Debug, Clone)]
pub struct MqttMessage {
    /// Full MQTT topic string the message arrived on (e.g. "device/{serial}/report").
    pub topic: String,
    /// Raw JSON payload bytes as received off the wire.
    pub payload: Vec<u8>,
}

/// Lightweight MQTT client session running over an established `AsyncIo` stream.
pub struct MqttClient<IO: AsyncIo> {
    stream: IO,
    request_topic: String,
    serial: String,
    next_packet_id: u16,
    /// Outgoing QoS 1 packet tracking registry, packet id → seconds elapsed since it was
    /// published. Handles up to `MQTT_IN_FLIGHT_LIMIT` concurrent unacknowledged entries; a
    /// PUBACK removes an entry, and `tick_zombie_check` ages out anything past
    /// `MQTT_IN_FLIGHT_TTL_SECS` so a broker dropping acks cannot wedge the queue permanently.
    in_flight: BTreeMap<u16, u32>,
    /// Messages buffered by request-response round-trips (e.g. `poll_until`), drained first by `poll_telemetry()` before reading from the wire.
    pending_messages: VecDeque<PendingMessage>,
    /// Combined topic+payload byte size of every message currently in `pending_messages`.
    /// Kept in sync by `push_pending()` (adds/evicts) and `poll_telemetry()` (drains) so
    /// eviction in `push_pending()` never has to walk the whole deque to size it.
    pending_bytes: usize,
    /// A message read off the wire whose automatic PUBACK write is in progress (#306).
    ///
    /// Empty except while that write is pending: `handle_packet` takes it straight back after
    /// the write. If the future is dropped mid-write it stays here, and the next entry point
    /// moves it to the back of `pending_messages` (`settle_parked`), so it comes out after the
    /// older buffered messages and before anything read later. Not counted in `pending_bytes`.
    parked: Option<MqttMessage>,
    /// Accumulated elapsed seconds since the last command publish while waiting for a response update.
    write_pending_secs: Option<u32>,
    /// [`EchoKey`] [REF-MQTT-ACK] of the command that armed `write_pending_secs`.
    ///
    /// poll_wire's PUBLISH arm only clears the zombie timer on a reply echoing both values, not
    /// on any incoming PUBLISH (background telemetry arrives far more often than
    /// MQTT_ZOMBIE_TIMEOUT_SECS and would otherwise mask a real zombie episode forever). The
    /// command name is part of the key because the number alone is not unique on the shared
    /// report topic: the printer's `push_status` counter and other clients' commands mint ids
    /// from overlapping ranges.
    write_pending_echo: Option<EchoKey>,
    /// Accumulated elapsed seconds since the last received message of any kind.
    /// Used to detect silent connection loss independent of publish activity.
    secs_since_last_message: u32,
    /// Byte-level progress of an in-flight frame read, preserved across a timed-out `read_exact_packet` call so `poll_wire()` resumes correctly instead of desyncing the stream — see `FrameReadState`'s doc comment.
    read_state: FrameReadState,
    /// Milliseconds [`poll_wire`](Self::poll_wire) has spent blocked in reads since the last packet arrived, for the `MQTT_READ_TIMEOUT_SECS` limit.
    ///
    /// Kept here, and added to by [`SilentWait`] even when a read is cancelled, so a caller that
    /// cuts its polls short still reaches the limit on a dead link (#900). It counts waiting, not
    /// the time since the last packet: a caller that didn't poll for a minute has learned nothing
    /// about the link, and must not be told it is dead before the next ping can be answered.
    silent_wait_ms: u64,
    /// Monotonic timestamp of the last frame this client wrote, driving the keepalive PINGREQ
    /// in `poll_telemetry` (see [`MQTT_PING_INTERVAL_SECS`]).
    ///
    /// Deliberately *not* derived from `secs_since_last_message`: that counter only advances
    /// when the caller calls `tick_zombie_check`, so gating keepalives on it would reproduce the
    /// very "works only if the consumer knows to do extra work" flaw this exists to remove.
    ///
    /// `None` means unstamped — nothing was written since the handshake, or only under a timer
    /// with no real clock — and the next keepalive check pings at once. It is an `Option` rather than a `0` sentinel because a monotonic clock legitimately reads 0:
    /// `TokioTimer` measures from its own construction, so the first `now_millis()` of a fresh
    /// client really is 0, and a sentinel would read that as "never stamped" forever.
    last_outbound_ms: Option<u64>,
    /// Set before each `write_frame_guarded` write and cleared only when it succeeds.
    ///
    /// Still set between calls means a write failed, timed out or was dropped part-way (#834).
    /// It may have put a partial frame on the wire, and unlike a read timeout (safe to retry
    /// via `FrameReadState`), a write has no resumable partial-progress state, so every later
    /// write fails fast instead of writing again into a desynced stream.
    write_unfinished: bool,
}

/// Adds the time it lives to a [`MqttClient::silent_wait_ms`] when dropped, so a cancelled read is counted too.
struct SilentWait<'a, T: TimerProvider> {
    timer: &'a T,
    total_ms: &'a mut u64,
    started_ms: u64,
}

impl<'a, T: TimerProvider> SilentWait<'a, T> {
    fn start(timer: &'a T, total_ms: &'a mut u64) -> Self {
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

/// Advances an MQTT packet identifier, skipping 0 (reserved) on wraparound.
fn advance_packet_id(current: u16) -> u16 {
    let next = current.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

/// The `(command, sequence_id)` pair that ties a command to its echo [REF-MQTT-ACK].
///
/// Both halves are required: background `push_status` telemetry carries its own independent
/// `sequence_id` counter under the same shape, so a number match alone can be a different
/// message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EchoKey {
    /// The wire command name.
    pub command: String,
    /// The `sequence_id`, decoded from whichever form (decimal string or number) it was sent in.
    pub sequence_id: u32,
}

/// Decodes a `sequence_id` sent as a decimal string (what this crate sends) or a JSON number.
pub(crate) fn parse_sequence_id(value: &serde_json::Value) -> Option<u32> {
    match value {
        serde_json::Value::String(s) => s.trim().parse().ok(),
        serde_json::Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    }
}

/// Reads the [`EchoKey`] from the first top-level wrapper (`print`/`system`/`pushing`/`info`) that carries one.
///
/// The one reader for both directions: an outgoing payload when a command is published, and an
/// incoming echo when deciding whether it answers the command that armed the write-zombie
/// timer. Accepting both `sequence_id` forms on both sides keeps a numerically-echoed id from
/// resolving a command handle while leaving its write-zombie armed.
pub fn echo_key(payload: &[u8]) -> Option<EchoKey> {
    let value: serde_json::Value = serde_json::from_slice(payload).ok()?;
    value.as_object()?.values().find_map(|inner| {
        Some(EchoKey {
            command: inner.get("command")?.as_str()?.to_string(),
            sequence_id: parse_sequence_id(inner.get("sequence_id")?)?,
        })
    })
}

/// Wire command names confirmed to produce an echoed ack [REF-MQTT-ACK] that write-zombie detection can correlate against by `sequence_id`.
///
/// Each entry is the payload type's own `COMMAND` constant, the same one its constructor writes,
/// so a renamed command can't silently fall off this list. Deliberately an allowlist, not "every
/// command except pushall": most command families here have never been checked against real
/// hardware, and defaulting an unverified command to "assumed correlatable" is exactly the bug
/// that shipped and broke bambino-cli's monitor against a real P1S (pushall has no ack at all;
/// see "Not on this list" below) — an allowlist instead degrades an
/// unverified command to the old permissive "any PUBLISH clears it" behavior, never to a hang.
///
/// Evidence per entry:
/// - `pause`/`resume`/`stop`/`gcode_line`/`clean_print_error`/`calibration`/`print_speed`/
///   `ledctrl`: documented directly in `reference/03_mqtt_telemetry.md` [REF-MQTT-ACK].
/// - `ams_filament_setting`/`ams_filament_drying`/`extrusion_cali_get`/`extrusion_cali_set`/
///   `extrusion_cali_sel`/`extrusion_cali_del`: confirmed against real hardware by bambuddy's
///   independently reverse-engineered MQTT client (`backend/app/services/bambu_mqtt.py`),
///   which runs its own 10s write-zombie watchdog off `ams_filament_setting`'s echoed response
///   (their issue #887) and separately handles echoed responses for the `extrusion_cali_*`
///   family and `ams_filament_drying`.
/// - `get_version`: echoed-response shape confirmed by `src/types/version.rs`'s deserialization
///   test fixture.
/// - `get_access_code`: confirmed on a real P1S by `bambino-cli ack-probe` (issue #140) — a
///   `system`-wrapped reply echoing the `sequence_id` within 14ms.
/// - `get_auto_nozzle_mapping`: BambuStudio's `DevNozzleMappingCtrl::ParseAutoNozzleMapping`
///   (`DevMappingNozzle.cpp`) accepts a reply only when its `sequence_id` equals the request's
///   `m_sequence_id`.
/// - `refill`: BambuStudio's `publish_refill` (`DevFilaAutoRefillMgrCtrl.cpp`) builds a
///   `DevCtrlToken` for the request's `sequence_id`, and `DevCtrlToken::MatchesReply`
///   (`DevCtrlToken.cpp`) accepts a reply only by that echoed `sequence_id` (string or integer).
///
/// - `skip_objects`/`project_file`/`ams_control`/`ams_get_rfid`/`ams_change_filament`/
///   `set_airduct`/`print_option`/`buzzer_ctrl`: confirmed on a real P1S (firmware 2025) by a
///   `bambino-cli ack-probe` run, issue #26. Each was published with a known `sequence_id` and
///   each echoed it back within 13-57ms inside a `print` wrapper carrying the same `command`
///   name, with background `push_status` traffic flowing alongside in six of the eight windows
///   — so the correlation is genuinely by ID, not "a message happened to arrive".
///
/// - `set_against_continued_heating_mode`: confirmed on the same P1S by an `ack-probe` run on
///   2026-10-07 (#618), a `print`-wrapped reply echoing the `sequence_id` in 18ms. The P1S has
///   no idle heating protection, so this too is receipt only.
///
/// Every entry above returned `result: "success"`, including `set_airduct` and `buzzer_ctrl`,
/// which address hardware a P1S does not have (no chamber damper, no fire-alarm buzzer), and
/// `project_file` aimed at a file that does not exist. That is the documented P1S behavior
/// [REF-MQTT-ACK]: the ack confirms *receipt*, not execution or even feature support. Presence
/// on this list therefore says nothing about whether a command does anything on a given model
/// — it says only that the printer answers, which is all write-zombie detection needs.
///
/// Not on this list: `pushall`, confirmed to produce *no* ack at all — it triggers an unlabeled
/// state dump instead [REF-MQTT-LIFECYCLE]. Also absent, with no ack evidence recorded for them:
/// the error-dialog commands `ignore`, `idle_ignore`, `uiop`, `refresh_nozzle`,
/// `close_air_filt` and `auto_stop_ams_dry` (#383). They degrade to "any PUBLISH clears the
/// zombie", never to a hang. Also absent, with *negative* P1S evidence from the 2026-10-07
/// `ack-probe` run: `xcam_control_set`, `set_door_stat` and `print_cache_set` drew no reply
/// in a 5s window while `push_status` kept arriving (#616, #617, #619). The P1S has none of
/// those features, so a supporting model may still answer; re-run there, or find BambuStudio's
/// reply matcher for them, before adding them.
///
/// To add a further command, cite either kind of evidence that the printer echoes the request's
/// `sequence_id`:
///
/// - **A `bambino-cli ack-probe` report from real hardware.** It publishes the command with a
///   known `sequence_id` and records whether a response echoing that exact ID arrives, which
///   tells a real ack apart from the background `push_status` stream. A run on one model does not
///   generalize: the P1S runs above say nothing about another model's firmware.
/// - **BambuStudio source that matches the command's reply by its echoed `sequence_id`**, cited
///   by file and function: for example a `DevCtrlToken` built for the request
///   (`DevCtrlToken::MatchesReply`, `DevCtrlToken.cpp`), or a parser that compares the reply's
///   `sequence_id` with the one it sent. This is sufficient on its own. BambuStudio is the
///   vendor's client and authoritative for the wire, and for hardware nobody here owns it is the
///   only evidence there is. Other upstreams count as `.claude/skills/backlog/evidence.md` says.
///
/// Do not add an entry on the strength of a payload's *shape* alone: a reply that carries a
/// `sequence_id` field proves nothing until something shows it echoes the request's.
const ACK_CORRELATED_COMMANDS: &[&str] = {
    use crate::diagnostics::kprofile::{
        ExtrusionCaliGetRequest, ExtrusionCaliSelRequest, ExtrusionCaliSetRequest,
        StandardCaliDelRequest,
    };
    use crate::mqtt::commands::*;
    &[
        StandardCommand::Pause.as_wire(),
        StandardCommand::Resume.as_wire(),
        StandardCommand::Stop.as_wire(),
        GCodeRequest::COMMAND,
        CleanPrintErrorRequest::COMMAND,
        CalibrationRequest::COMMAND,
        PrintSpeedRequest::COMMAND,
        LedCtrlRequest::COMMAND,
        AmsFilamentSettingRequest::COMMAND,
        AmsFilamentDryingRequest::COMMAND,
        ExtrusionCaliGetRequest::COMMAND,
        ExtrusionCaliSetRequest::COMMAND,
        ExtrusionCaliSelRequest::COMMAND,
        StandardCaliDelRequest::COMMAND,
        GetVersionRequest::COMMAND,
        SkipObjectsRequest::COMMAND,
        ProjectFileRequest::COMMAND,
        AmsControlRequest::COMMAND,
        AmsGetRfidRequest::COMMAND,
        AmsChangeFilamentRequest::COMMAND,
        AirductRequest::COMMAND,
        PromptSoundRequest::COMMAND,
        BuzzerRequest::COMMAND,
        GetAccessCodeRequest::COMMAND,
        IdleHeatingProtectionRequest::COMMAND,
        AutoNozzleMappingRequest::COMMAND,
        RefillRequest::COMMAND,
    ]
};

/// Whether `command` is confirmed to echo its `sequence_id` — membership in [`ACK_CORRELATED_COMMANDS`].
///
/// The single source for both write-zombie correlation and the
/// [`AckExpectation`](crate::client::AckExpectation) a `PrinterClient` command handle carries,
/// so the two cannot disagree about which commands answer.
pub(crate) fn command_echoes(command: &str) -> bool {
    ACK_CORRELATED_COMMANDS.contains(&command)
}

/// The topic the printer publishes its reports and command echoes on.
pub fn report_topic(serial: &str) -> String {
    format!("device/{serial}/report")
}

/// The topic commands are published to.
pub fn request_topic(serial: &str) -> String {
    format!("device/{serial}/request")
}

/// Packet id of the one SUBSCRIBE the handshake sends; publishes start after it.
const SUBSCRIBE_PACKET_ID: u16 = 1;

/// Which liveness condition [`MqttClient::tick_zombie_check`] found violated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Liveness {
    /// A published command has gone [`MQTT_ZOMBIE_TIMEOUT_SECS`] with no answer [REF-MQTT-ZOMBIE].
    ///
    /// The broker may be discarding writes. Telemetry may still be arriving, so the read side can
    /// look healthy; it is still the signal to reconnect.
    WriteZombie,
    /// Nothing at all has arrived for `MQTT_STALE_CONNECTION_SECS` (60s) [REF-MQTT-CONN]: the link
    /// is dead. Reconnect.
    Stale,
}

impl core::fmt::Display for Liveness {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Liveness::WriteZombie => "command unanswered past the zombie timeout",
            Liveness::Stale => "no packets received past the stale-connection timeout",
        })
    }
}

/// Writes and flushes a complete packet to `stream`, mapping I/O failures via `crate::io::map_embedded_io_error_kind` — the one mapping the read side uses too — instead of collapsing everything to a fixed `ConnectionAborted`.
/// A free function (not a method) so `connect()` can call it before `Self` exists.
async fn write_frame<IO: AsyncIo>(stream: &mut IO, packet: &[u8]) -> Result<(), Error> {
    use embedded_io_async::Error as _;
    stream
        .write_all(packet)
        .await
        .map_err(|e| Error::Network(crate::io::map_embedded_io_error_kind(e.kind())))?;
    stream
        .flush()
        .await
        .map_err(|e| Error::Network(crate::io::map_embedded_io_error_kind(e.kind())))
}

/// Writes a frame like [`write_frame`], racing it against `MQTT_WRITE_TIMEOUT_SECS` when `timer` has a real wall-clock.
///
/// Without this, a stalled peer that stops draining its
/// socket buffer (or a dead connection with no RST yet) blocks `write_all()`/`flush()`
/// forever, unlike the read path's existing `MQTT_READ_TIMEOUT_SECS` protection. Unlike
/// `read_chunk`'s single-step racing (needed for resumability across partial reads), a timed-
/// out write has no partial-progress state worth preserving — the caller treats the whole
/// frame as unsent and fails the operation.
async fn write_frame_with_timer<IO: AsyncIo, T: TimerProvider>(
    stream: &mut IO,
    packet: &[u8],
    timer: &T,
) -> Result<(), Error> {
    if !timer.has_real_clock() {
        return write_frame(stream, packet).await;
    }
    let write_fut = write_frame(stream, packet);
    let sleep_fut = timer.sleep(core::time::Duration::from_secs(MQTT_WRITE_TIMEOUT_SECS));
    match race(write_fut, sleep_fut).await {
        Raced::Left(result) => result,
        Raced::Right(r) => Err(Error::Network(crate::io::deadline_error(r))),
    }
}

/// Reads one packet while the handshake awaits `what`, returning its fixed header and body.
///
/// Unbounded (`DummyTimer`), like the rest of the handshake — see `MqttClient::connect`.
async fn read_handshake_packet<IO: AsyncIo>(
    stream: &mut IO,
    read_state: &mut FrameReadState,
    what: &'static str,
) -> Result<(u8, Vec<u8>), Error> {
    let (header, body) = read_exact_packet(
        stream,
        read_state,
        &DummyTimer,
        MQTT_READ_TIMEOUT_SECS * 1000,
    )
    .await?;
    log::debug!(
        "Received packet type {} ({} bytes) awaiting {what}",
        header >> 4,
        body.len()
    );
    Ok((header, body))
}

/// Checks a handshake packet's type and minimum length.
fn expect_packet(
    header: u8,
    body: &[u8],
    packet_type: u8,
    what: &'static str,
    min_len: usize,
) -> Result<(), Error> {
    if header >> 4 != packet_type {
        return Err(Error::ProtocolViolation(
            format!("expected {what} frame, got packet type {}", header >> 4).into(),
        ));
    }
    if body.len() < min_len {
        return Err(Error::ProtocolViolation(
            format!("short {what} payload ({} bytes)", body.len()).into(),
        ));
    }
    Ok(())
}

impl<IO: AsyncIo> MqttClient<IO> {
    /// Hands out the underlying transport so a teardown path can shut its TLS session down.
    ///
    /// Exists for `PrinterClient::disconnect_mqtt`, which needs `&mut Self::Stream` to call
    /// [`TlsConnector::close`](crate::io::TlsConnector::close) before the client is dropped
    /// (GitHub issue #293). Deliberately `pub(crate)` and deliberately not a general escape
    /// hatch: writing to this stream behind the client's back would desync its frame state.
    pub(crate) fn stream_mut(&mut self) -> &mut IO {
        &mut self.stream
    }

    /// Writes a frame via [`write_frame_with_timer`], poisoning the connection on failure.
    ///
    /// A write timeout or I/O error may already have put a partial frame on the wire, and
    /// unlike a read timeout (safe to retry via `FrameReadState`), a write has no resumable
    /// partial-progress state — once poisoned, every subsequent call fails immediately
    /// without touching the stream again.
    ///
    /// A caller racing this in `select!` can drop it mid-write, which poisons the same way:
    /// `write_unfinished` is set before the write and cleared only on success, so no path out
    /// leaves a stream that may hold half a frame looking usable (#306, #834).
    async fn write_frame_guarded<T: TimerProvider>(
        &mut self,
        packet: &[u8],
        timer: &T,
    ) -> Result<(), Error> {
        if self.write_unfinished {
            log::warn!("an earlier MQTT write failed or was cancelled; refusing to write again");
            return Err(Error::Network(SocketError::ConnectionAborted));
        }
        self.write_unfinished = true;
        write_frame_with_timer(&mut self.stream, packet, timer).await?;
        self.write_unfinished = false;
        // Every outbound frame resets the keepalive clock, not just PINGREQ: the broker
        // deadline is about client-to-broker traffic of any kind, so a client publishing
        // commands steadily never needs to ping at all.
        if timer.has_real_clock() {
            self.last_outbound_ms = Some(timer.now_millis());
        }
        Ok(())
    }

    /// Executes a secure local network connection handshake and subscription loop with the printer.
    ///
    /// **Authentication Note:** If the printer's physical broker rejects credentials due to
    /// an invalid access code, this function returns `Error::AccessDenied`.
    ///
    /// A message the broker publishes before its SUBACK is acknowledged and buffered;
    /// [`poll_telemetry`](Self::poll_telemetry) returns it first.
    ///
    /// **Unbounded by design — callers must supply their own deadline.** The CONNECT/CONNACK
    /// and SUBSCRIBE/SUBACK writes and reads inside this function have no internal timeout
    /// (`DummyTimer` is used throughout, so a stalled peer hangs this call forever). This is
    /// safe for `PrinterClient::ensure_mqtt()`, the sole production call site, because it
    /// wraps the *entire* dial+connect sequence in `race_against_connect_timeout`. A caller
    /// invoking `MqttClient::connect()` directly (bypassing `PrinterClient`) gets no such
    /// bound and must wrap this call in its own timeout (e.g. `tokio::time::timeout`) against
    /// a peer that stalls before CONNACK/SUBACK.
    pub async fn connect(mut stream: IO, serial: &str, access_code: &str) -> Result<Self, Error> {
        let conn_id = CONNECTION_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
        let client_id = format!("bambino_{}_{}", serial, conn_id);
        let connect_pkt = encode_connect(&client_id, crate::identity::LAN_USERNAME, access_code);

        log::debug!(
            "Transmitting CONNECT payload (client_id: '{}', user: 'bblp')",
            client_id
        );

        write_frame(&mut stream, &connect_pkt).await?;

        // Read CONNACK packet. `DummyTimer` (`has_real_clock() == false`) makes
        // `read_exact_packet` fall back to a plain unbounded read here. Deliberately not wired
        // to `PrinterClient`'s configurable `Timer`: `connect()` runs before a `MqttClient`
        // (and thus a persistent `FrameReadState`) exists, and the connect-phase handshake
        // (TCP+TLS dial timeout, `PrinterClient::with_connect_timeout`) is a separate concern
        // from a stall on an already-established connection, mid-`poll_wire()`.
        let mut read_state = FrameReadState::default();

        log::debug!("Awaiting broker CONNACK response packet");

        let (header, payload_buf) =
            read_handshake_packet(&mut stream, &mut read_state, "CONNACK").await?;
        expect_packet(header, &payload_buf, PACKET_TYPE_CONNACK, "CONNACK", 2)?;
        let connack_code = payload_buf[1];

        log::debug!("Connection accepted response byte: {}", connack_code);

        // MQTT v3.1.1 CONNACK codes 1-3 (unacceptable protocol version, identifier
        // rejected, server unavailable) are distinct from 4-5 (bad credentials/not authorized)
        // — only the latter pair is an authorization refusal, matching AccessDenied's own doc
        // comment. Collapsing 1-3 into AccessDenied too would misdiagnose e.g. a transient
        // "server unavailable" as "check your access code."
        //
        // Both 4 and 5 are credential refusals. The usual cause is a rejected or rotated LAN
        // access code (a factory reset regenerates it), though on some firmware it is the
        // serial used as the username that was rejected — bambuddy collapses the two codes into
        // one auth-rejected state for exactly this reason, so a caller surfacing this should
        // name both inputs rather than only the access code.
        //
        // An ha-bambulab field report additionally attributes code 5 to a powered-off or
        // still-booting printer. Neither reference client corroborates that, so it is not
        // asserted here; see Error::AccessDenied's doc comment.
        match connack_code {
            0 => {}
            4 | 5 => {
                log::warn!(
                    "Broker rejected connection with CONNACK return code: {} (access denied)",
                    connack_code
                );
                return Err(Error::AccessDenied);
            }
            other => {
                log::warn!(
                    "Broker rejected connection with CONNACK return code: {} (not an access-code rejection)",
                    other
                );
                return Err(Error::ProtocolViolation(
                    format!("Broker rejected connection with CONNACK return code {other}").into(),
                ));
            }
        }

        // Subscribe to report topic
        let report_topic = report_topic(serial);

        log::debug!(
            "Sending SUBSCRIBE frame targeting topic: '{}' (granted QoS 1)",
            report_topic
        );

        let subscribe_pkt = encode_subscribe(SUBSCRIBE_PACKET_ID, &report_topic);

        write_frame(&mut stream, &subscribe_pkt).await?;

        // The CONNACK read finished its frame, so the client's fresh `read_state` starts the
        // next one.
        let mut client = Self::with_stream(stream, serial);
        log::debug!("Awaiting broker SUBACK verification packet");

        // MQTT 3.1.1 §3.8.4 lets the broker start publishing before it sends the SUBACK (#836).
        let mut early_publishes = 0;
        let payload_buf = loop {
            let (header, body) =
                read_handshake_packet(&mut client.stream, &mut client.read_state, "SUBACK").await?;
            if header >> 4 != PACKET_TYPE_PUBLISH {
                expect_packet(header, &body, PACKET_TYPE_SUBACK, "SUBACK", 3)?;
                break body;
            }
            early_publishes += 1;
            if early_publishes > MQTT_MAX_PUBLISHES_BEFORE_SUBACK {
                return Err(Error::ProtocolViolation(
                    "broker keeps publishing without sending a SUBACK".into(),
                ));
            }
            if let Some(message) = client.handle_packet(header, body, &DummyTimer).await? {
                client.push_pending(message);
            }
            // `handle_packet` only logs a failed PUBACK, but this session is not usable yet.
            if client.is_poisoned() {
                return Err(Error::Network(SocketError::ConnectionAborted));
            }
        };
        // The SUBACK's variable header echoes the SUBSCRIBE packet id. A mismatch means the bytes
        // at [2] are not the return code for the subscription we sent, so validating the code
        // alone would be meaningless.
        let echoed_packet_id = u16::from_be_bytes([payload_buf[0], payload_buf[1]]);
        if echoed_packet_id != SUBSCRIBE_PACKET_ID {
            return Err(Error::ProtocolViolation(
                "SUBACK echoed an unexpected packet id".into(),
            ));
        }

        let return_code = payload_buf[2];

        log::debug!("SUBACK response status granted: 0x{:02X}", return_code);

        // MQTT 3.1.1 §3.9.3 defines exactly four return codes: 0x00/0x01/0x02 granted (max QoS)
        // and 0x80 failure. Rejecting only 0x80 accepted every other byte — a firmware bug, or
        // a byte read at the wrong offset because the SUBACK carried multiple topic results —
        // and returned a client subscribed to nothing, whose failure only surfaced much later
        // as "no telemetry ever arrives".
        if !(0x00..=0x02).contains(&return_code) {
            return Err(Error::ProtocolViolation(
                "Subscription rejected by physical broker".into(),
            ));
        }

        Ok(client)
    }

    /// Wraps a stream the broker has accepted; the one place a client's initial state is written.
    ///
    /// `connect()` calls it once the SUBSCRIBE is out, and unit tests that need a client
    /// without scripting a handshake call it directly.
    fn with_stream(stream: IO, serial: &str) -> Self {
        Self {
            stream,
            request_topic: request_topic(serial),
            serial: serial.to_string(),
            next_packet_id: SUBSCRIBE_PACKET_ID + 1,
            in_flight: BTreeMap::new(),
            pending_messages: VecDeque::new(),
            pending_bytes: 0,
            parked: None,
            write_pending_secs: None,
            write_pending_echo: None,
            last_outbound_ms: None,
            secs_since_last_message: 0,
            read_state: FrameReadState::default(),
            silent_wait_ms: 0,
            write_unfinished: false,
        }
    }

    /// Returns the serial number this client authenticated with.
    pub fn serial(&self) -> &str {
        &self.serial
    }

    /// Submits a serialized JSON command payload to the printer's request channel.
    ///
    /// **In-flight Bounds Verification:**
    /// If the unacknowledged queue size equals or exceeds `MQTT_IN_FLIGHT_LIMIT`, this function
    /// returns [`Error::Backpressure`] without sending, to protect memory space and prevent
    /// packet drift [REF-MQTT-CONN]. A saturated queue is not a timeout — retrying immediately
    /// will not clear it; drain it by servicing PUBACKs (`poll_wire`) or let
    /// `tick_zombie_check` age the entries out.
    ///
    /// Payloads larger than `MQTT_MAX_PAYLOAD_BYTES` are rejected with
    /// [`Error::ProtocolViolation`] rather than encoded, mirroring the read path's own cap.
    ///
    /// `timer` bounds the write (see `write_frame_with_timer`) and stamps the keepalive clock.
    /// Pass a real platform timer: a timer without a real clock
    /// ([`TimerProvider::has_real_clock`]) makes the write unbounded.
    pub async fn publish_command<T: TimerProvider>(
        &mut self,
        payload: &[u8],
        timer: &T,
    ) -> Result<u16, Error> {
        self.publish_keyed(payload, echo_key(payload), timer).await
    }

    /// [`publish_command`](Self::publish_command) for a caller that already read `payload`'s [`EchoKey`].
    ///
    /// `PrinterClient` reads the key once to build its command handle; passing it here spares the
    /// second parse of the same bytes.
    pub(crate) async fn publish_keyed<T: TimerProvider>(
        &mut self,
        payload: &[u8],
        echo: Option<EchoKey>,
        timer: &T,
    ) -> Result<u16, Error> {
        if self.in_flight.len() >= MQTT_IN_FLIGHT_LIMIT {
            log::warn!(
                "In-flight command backlog saturated ({} items)",
                self.in_flight.len()
            );
            // Not `SocketError::TimedOut`: saturation isn't a stall, and reporting it as one
            // invited callers into an infinite retry loop against a queue that only inbound
            // PUBACKs or `tick_zombie_check`'s TTL sweep can drain.
            return Err(Error::Backpressure);
        }

        // Symmetric with the read path's own `MQTT_MAX_PAYLOAD_BYTES` check
        // (`frame.rs::read_exact_packet`). `publish_command` is public and README advertises
        // sending raw payloads through it, so without this an oversized payload reached
        // `encode_remaining_length`, which has no 4-byte varint ceiling of its own, and wrote a
        // malformed frame that desyncs the broker instead of returning an error.
        if payload.len() > MQTT_MAX_PAYLOAD_BYTES {
            log::warn!(
                "Refusing to publish a {}-byte payload; the cap is {} bytes",
                payload.len(),
                MQTT_MAX_PAYLOAD_BYTES
            );
            return Err(Error::ProtocolViolation(
                "MQTT payload exceeds MQTT_MAX_PAYLOAD_BYTES".into(),
            ));
        }

        let packet_id = self.next_packet_id;
        self.next_packet_id = advance_packet_id(self.next_packet_id);

        log::debug!(
            "Publishing QoS 1 command (packet_id: {}) to topic: '{}' (payload length: {} bytes)",
            packet_id,
            self.request_topic,
            payload.len()
        );

        let packet = encode_publish_qos1(packet_id, &self.request_topic, payload);

        self.write_frame_guarded(&packet, timer).await?;

        self.in_flight.insert(packet_id, 0);

        // Arm write-channel zombie detection tracking [REF-MQTT-ZOMBIE] — only on
        // the *first* unanswered command, not unconditionally on every call. Resetting to 0
        // on each publish_command() while an earlier command is still awaiting a response
        // would let a steady stream of new commands mask that earlier one's zombie state
        // indefinitely, since the counter never reaches MQTT_ZOMBIE_TIMEOUT_SECS.
        if self.write_pending_secs.is_none() {
            self.write_pending_secs = Some(0);
            // Only correlate commands with confirmed ack evidence (ACK_CORRELATED_COMMANDS);
            // everything else (including pushall) falls back to clearing on any PUBLISH, same
            // as before this correlation fix existed.
            self.write_pending_echo = echo.filter(|key| command_echoes(&key.command));
        }

        Ok(packet_id)
    }

    /// Returns the next MQTT message, draining any buffered messages first.
    ///
    /// Messages are buffered when request-response methods (e.g. `get_version()`) read
    /// non-matching messages off the wire while waiting for a specific response. This
    /// method drains those buffered messages in FIFO order before reading new packets
    /// from the wire.
    ///
    /// Handles MQTT protocol frames transparently: sends `PUBACK` for incoming QoS 1
    /// publishes, clears matching packet IDs from the in-flight tracker on `PUBACK`,
    /// and acknowledges `PINGRESP` — only application-level `PUBLISH` payloads are
    /// returned.
    ///
    /// A file transfer on the same task keeps the session alive meanwhile and buffers what
    /// arrives, so those messages are returned here afterwards, in order
    /// (`.claude/rules/transfer-keepalive.md`).
    ///
    /// `timer` drives the keepalive PINGREQ the CONNECT keepalive obliges this client to send,
    /// and the 30s limit on a silent link: [`Error::Network`] (`TimedOut`) once calls have waited
    /// that long in total since the last packet, cancelled calls included. Pass a real platform
    /// timer: with one that has no real clock ([`TimerProvider::has_real_clock`]) no keepalive
    /// is sent, so the broker drops the connection after about 45s of outbound silence, and a
    /// stalled read blocks forever.
    pub async fn poll_telemetry<T: TimerProvider>(
        &mut self,
        timer: &T,
    ) -> Result<MqttMessage, Error> {
        if let Some(buffered) = self.take_pending() {
            return Ok(buffered.message);
        }
        // The keepalive lives in `poll_wire` itself, so every read-loop consumer gets it —
        // `PrinterClient::poll_until()` used to miss out because "remember to ping before you
        // read" was enforced only by each call site repeating it.
        self.poll_wire(timer).await
    }

    /// Sends a keepalive PINGREQ if the connection has been silent outbound for
    /// [`MQTT_PING_INTERVAL_SECS`], honoring the keepalive this client advertises in CONNECT.
    ///
    /// Sent *before* each read, and `poll_wire` bounds that read by the time until the next ping
    /// is due (`read_budget_ms`), so a ping is never delayed behind a block of up to
    /// `MQTT_READ_TIMEOUT_SECS` on a link with no inbound telemetry.
    ///
    /// No-op without a real wall-clock (`DummyTimer`), which unit-test clients use.
    pub(crate) async fn send_keepalive_if_due<T: TimerProvider>(
        &mut self,
        timer: &T,
    ) -> Result<(), Error> {
        if !timer.has_real_clock() {
            return Ok(());
        }

        if let Some(last_outbound_ms) = self.last_outbound_ms {
            let idle_ms = timer.now_millis().saturating_sub(last_outbound_ms);
            if idle_ms < MQTT_PING_INTERVAL_SECS * 1000 {
                return Ok(());
            }
            log::trace!("Keepalive due after {}ms of outbound silence", idle_ms);
        }
        // With no stamp the silence can't be measured: `connect()` has no timer, so it may have
        // sent the SUBSCRIBE any time ago. Ping now and measure from that (#835).
        self.send_ping(timer).await
    }

    /// Reads the frames already arriving on the wire into the pending buffer, without waiting for more.
    ///
    /// Built for a long file transfer on the same task (`PrinterClient::upload_file`): the
    /// transfer cannot also be reading MQTT, so this is called between its chunks. Each read has a
    /// [`MQTT_DRAIN_READ_BUDGET_MS`] deadline and the first expiry ends the call, as does
    /// [`MQTT_DRAIN_MAX_FRAMES`] frames. A frame cut short by that deadline is resumed by the next
    /// read through `read_state`. Messages go to the back of the pending buffer, so
    /// [`poll_telemetry`](Self::poll_telemetry) returns them later, in order, after anything
    /// already pending; `PUBACK`s and control frames are handled as [`poll_wire`](Self::poll_wire) does.
    ///
    /// Reading stops without evicting when the buffer is within one worst-case message of
    /// `MQTT_PENDING_BUFFER_MAX_BYTES`: the transfer must not discard telemetry the caller has yet
    /// to poll, and a full buffer leaves the rest in the socket, where TCP flow control holds it.
    ///
    /// No-op without a real clock ([`TimerProvider::has_real_clock`]): without one the read could
    /// block forever, since nothing bounds it.
    ///
    /// # Errors
    ///
    /// A read or `PUBACK`-write failure other than the deadline, or a malformed frame. The session
    /// may be poisoned ([`is_poisoned`](Self::is_poisoned)).
    pub(crate) async fn drain_available<T: TimerProvider>(
        &mut self,
        timer: &T,
    ) -> Result<(), Error> {
        if !timer.has_real_clock() {
            return Ok(());
        }
        self.settle_parked();
        let headroom_limit = pending::MQTT_PENDING_BUFFER_MAX_BYTES
            .saturating_sub(frame::MQTT_MAX_PAYLOAD_BYTES + usize::from(u16::MAX));
        for _ in 0..MQTT_DRAIN_MAX_FRAMES {
            if self.pending_bytes > headroom_limit {
                break;
            }
            let (header, payload_buf) = match read_exact_packet(
                &mut self.stream,
                &mut self.read_state,
                timer,
                MQTT_DRAIN_READ_BUDGET_MS,
            )
            .await
            {
                Ok(packet) => packet,
                Err(SocketError::TimedOut) => break,
                Err(e) => return Err(e.into()),
            };
            if let Some(message) = self.handle_packet(header, payload_buf, timer).await? {
                self.push_pending(message);
            }
        }
        Ok(())
    }

    /// Reads the next message directly from the wire, bypassing the pending buffer.
    ///
    /// For a wait with no deadline of its own; one with a deadline uses
    /// [`poll_wire_until`](Self::poll_wire_until).
    ///
    /// Issues a keepalive first when one is due ([`send_keepalive_if_due`](Self::send_keepalive_if_due)),
    /// so a long wait on a printer sending no QoS1 traffic — whose PUBACKs would otherwise keep
    /// the broker deadline alive incidentally — is not dropped mid-read. This lives here rather
    /// than at each call site because the previous arrangement had exactly one consumer
    /// (`poll_telemetry`) remembering to do it and another (`poll_until`) not.
    ///
    /// Fails with `TimedOut` once reads have waited [`MQTT_READ_TIMEOUT_SECS`] in total since the
    /// last packet, when `timer` has a real wall-clock (see
    /// [`TimerProvider::has_real_clock`]) — closes the "connection stalls with zero
    /// incoming bytes" hang for a caller with no deadline of its own, or one longer than this
    /// (see `read_exact_packet`'s doc comment for the
    /// mechanism, and the resumability invariant that makes retrying after a timeout
    /// safe rather than stream-corrupting). Cancelled calls count towards the total
    /// (`silent_wait_ms`); reporting the error starts it again, so a caller may retry.
    pub(crate) async fn poll_wire<T: TimerProvider>(
        &mut self,
        timer: &T,
    ) -> Result<MqttMessage, Error> {
        loop {
            // Without a wake time it never returns `None`.
            if let Some(message) = self.poll_wire_until(timer, None).await? {
                return Ok(message);
            }
        }
    }

    /// [`poll_wire`](Self::poll_wire) that returns `None` once `timer` reaches `wake_at_ms` with no message read.
    ///
    /// Built for a caller with something to do at a known time: a command's deadline (#900), or the
    /// end of a wait such as `MqttView::poll_until` (#902), which buffers messages itself and must
    /// not be handed back the ones it just pushed.
    ///
    /// Only the read is cut short, as for a due ping; racing the whole call instead could cancel a
    /// PINGREQ or PUBACK write part-way, which poisons the session. A frame already arriving is
    /// kept in `read_state`. Without a real clock `wake_at_ms` has no effect.
    pub(crate) async fn poll_wire_until<T: TimerProvider>(
        &mut self,
        timer: &T,
        wake_at_ms: Option<u64>,
    ) -> Result<Option<MqttMessage>, Error> {
        // A message parked by a cancelled PUBACK write goes behind anything buffered before it.
        self.settle_parked();
        loop {
            // Per iteration, not once per call: a burst of non-message packets can keep this
            // loop spinning past the broker's deadline without ever returning to the caller.
            self.send_keepalive_if_due(timer).await?;
            let budget_ms = self.read_budget_ms(timer, wake_at_ms);
            let read = {
                let _waiting = SilentWait::start(timer, &mut self.silent_wait_ms);
                read_exact_packet(&mut self.stream, &mut self.read_state, timer, budget_ms).await
            };
            match read {
                Ok((header, payload_buf)) => {
                    if let Some(message) = self.handle_packet(header, payload_buf, timer).await? {
                        return Ok(Some(message));
                    }
                }
                Err(SocketError::TimedOut) if timer.has_real_clock() => {
                    // Before the silence check: when both fall due together the caller hears of
                    // its own deadline first, and the next call reports the dead link.
                    if wake_at_ms.is_some_and(|wake_at_ms| timer.now_millis() >= wake_at_ms) {
                        return Ok(None);
                    }
                    if self.silent_wait_ms >= MQTT_READ_TIMEOUT_SECS * 1000 {
                        self.silent_wait_ms = 0;
                        return Err(SocketError::TimedOut.into());
                    }
                    // The read was cut short so a ping could go out. `read_state` keeps any
                    // partial frame; go round and send the ping.
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Returns how long the next read in [`poll_wire_until`](Self::poll_wire_until) may block, in milliseconds.
    ///
    /// The least of what is left of the `MQTT_READ_TIMEOUT_SECS` wait after `silent_wait_ms`, the
    /// time until a keep-alive ping falls due, so a ping is never held back behind a read (#734),
    /// and the time until `wake_at_ms`. At least 1 ms. Without a real clock the value is unused:
    /// the read is unbounded.
    fn read_budget_ms<T: TimerProvider>(&self, timer: &T, wake_at_ms: Option<u64>) -> u64 {
        let now_ms = timer.now_millis();
        let remaining_ms = (MQTT_READ_TIMEOUT_SECS * 1000).saturating_sub(self.silent_wait_ms);
        let until_wake_ms =
            wake_at_ms.map_or(u64::MAX, |wake_at_ms| wake_at_ms.saturating_sub(now_ms));
        let until_ping_ms = match self.last_outbound_ms {
            Some(last_outbound_ms) if timer.has_real_clock() => (MQTT_PING_INTERVAL_SECS * 1000)
                .saturating_sub(now_ms.saturating_sub(last_outbound_ms)),
            _ => u64::MAX,
        };
        remaining_ms.min(until_ping_ms).min(until_wake_ms).max(1)
    }

    /// Handles one complete wire packet, returning the application message it carried, if any.
    ///
    /// The per-packet half of [`poll_wire`](Self::poll_wire), shared with
    /// [`drain_available`](Self::drain_available) so both reply to a QoS 1 `PUBLISH` with a
    /// `PUBACK`, retire a matching `PUBACK` from `in_flight` and clear the zombie timer the same way.
    /// `None` means a control frame (`PUBACK`, `PINGRESP`, anything else) that carries no message.
    async fn handle_packet<T: TimerProvider>(
        &mut self,
        header: u8,
        payload_buf: Vec<u8>,
        timer: &T,
    ) -> Result<Option<MqttMessage>, Error> {
        self.secs_since_last_message = 0;
        self.silent_wait_ms = 0;

        let packet_type = header >> 4;

        log::trace!(
            "Parsed wire packet type: {}, size: {} bytes",
            packet_type,
            payload_buf.len()
        );

        match packet_type {
            PACKET_TYPE_PUBLISH => {
                let qos = codec::qos_of(header);

                if payload_buf.len() < 2 {
                    return Err(Error::ProtocolViolation("Short publish payload".into()));
                }
                let topic_len = u16::from_be_bytes([payload_buf[0], payload_buf[1]]) as usize;
                if payload_buf.len() < 2 + topic_len {
                    return Err(Error::ProtocolViolation(
                        "Invalid topic length bounds".into(),
                    ));
                }

                let topic = core::str::from_utf8(&payload_buf[2..2 + topic_len])
                    .map_err(|_| Error::ProtocolViolation("Non-UTF8 topic name".into()))?
                    .to_string();

                let mut payload_start = 2 + topic_len;
                let mut packet_id = None;
                if qos >= 1 {
                    if payload_buf.len() < payload_start + 2 {
                        return Err(Error::ProtocolViolation(
                            "Missing packet ID in QoS 1+".into(),
                        ));
                    }
                    let id = u16::from_be_bytes([
                        payload_buf[payload_start],
                        payload_buf[payload_start + 1],
                    ]);
                    packet_id = Some(id);
                    payload_start += 2;
                }

                let payload = payload_buf[payload_start..].to_vec();

                log::debug!(
                    "Received PUBLISH frame on topic: '{}', QoS: {}, packet_id: {:?}, payload size: {} bytes",
                    topic,
                    qos,
                    packet_id,
                    payload.len()
                );

                // Reset write channel zombie tracking only when this PUBLISH's echoed
                // command and sequence_id [REF-MQTT-ACK] match the outstanding command's — not
                // on any incoming PUBLISH. Background telemetry (push_status) carries its own
                // independent, low-value sequence_id counter and arrives far more often than
                // MQTT_ZOMBIE_TIMEOUT_SECS, so an unconditional reset here would mask a real
                // zombie episode (broker discarding commands) forever [REF-MQTT-ZOMBIE].
                // A pending command with no known sequence_id (pushall's `pushing` wrapper
                // has no echoed ack, see `ACK_CORRELATED_COMMANDS`) falls back to clearing on any
                // PUBLISH, matching pre-correlation behavior for that case only.
                let should_clear = match &self.write_pending_echo {
                    Some(expected) => echo_key(&payload).as_ref() == Some(expected),
                    None => self.write_pending_secs.is_some(),
                };
                if should_clear {
                    self.write_pending_secs = None;
                    self.write_pending_echo = None;
                }

                let message = MqttMessage { topic, payload };

                // QoS 1 requires PUBACK; QoS 2 requires a PUBREC/PUBREL/PUBCOMP handshake,
                // which this client doesn't implement — Bambu printers never
                // publish above QoS 1 in practice, so this stays a logged, non-fatal gap
                // rather than a full protocol extension for a case never observed against
                // real hardware. A broker that did send genuine QoS 2 would see no PUBREC
                // and may retransmit with DUP set.
                if let (1, Some(id)) = (qos, packet_id) {
                    log::trace!("Sending automatic PUBACK for packet_id: {}", id);

                    // Park the message across the ack write. The frame is already consumed
                    // and `read_state` reset, so if a `select!` drops this future while the
                    // write is pending, the next entry point delivers the message instead of
                    // losing it (#306). A separate slot, not the front of `pending_messages`:
                    // this message is newer than everything buffered, and the front would
                    // deliver it first (#735). Callers settle the slot before reaching here.
                    debug_assert!(self.parked.is_none(), "parked slot not settled");
                    self.parked = Some(message);

                    // Deliver the message even if the ack write fails: the payload is
                    // already off the wire and parsed, and `write_frame_guarded` leaves
                    // `write_unfinished` set, so propagating here would destroy
                    // received data and then reject every subsequent QoS 1 PUBLISH the
                    // same way, silently ending telemetry on a still-readable socket.
                    let ack = encode_puback(id);
                    let ack_result = self.write_frame_guarded(&ack, timer).await;

                    let message = self
                        .parked
                        .take()
                        .expect("message parked above; nothing else runs in between");
                    if let Err(e) = ack_result {
                        log::warn!(
                            "Failed to PUBACK packet_id {}: {:?} (write channel poisoned, \
                             message still delivered)",
                            id,
                            e
                        );
                    }
                    return Ok(Some(message));
                } else if qos >= 2 {
                    log::warn!(
                        "Received QoS {} PUBLISH (packet_id: {:?}) — QoS 2 handshake \
                         (PUBREC/PUBREL/PUBCOMP) is not implemented; broker may retransmit",
                        qos,
                        packet_id
                    );
                }

                return Ok(Some(message));
            }
            PACKET_TYPE_PUBACK => {
                if payload_buf.len() < 2 {
                    return Err(Error::ProtocolViolation("Invalid PUBACK length".into()));
                }
                let ack_id = u16::from_be_bytes([payload_buf[0], payload_buf[1]]);

                log::trace!(
                    "Received PUBACK from broker for outbound packet_id: {}",
                    ack_id
                );

                self.in_flight.remove(&ack_id);
            }
            PACKET_TYPE_PINGRESP => {
                log::trace!("Received keep-alive PINGRESP from broker");
            }
            _ => {
                log::debug!("Ignoring un-handled control frame code: {}", packet_type);
            }
        }
        Ok(None)
    }

    /// Dispatches an asynchronous `PINGREQ` keep-alive frame to maintain socket validity.
    ///
    /// `timer` bounds the write (see `write_frame_with_timer`). `poll_telemetry` already pings
    /// when one is due, so calling this is only needed when not polling.
    pub async fn send_ping<T: TimerProvider>(&mut self, timer: &T) -> Result<(), Error> {
        // No "previous ping unanswered" check. Its PINGRESP may be sitting unread in the socket
        // behind telemetry the caller hasn't polled yet, so failing here — before any read —
        // declared a healthy link dead and kept declaring it on every later poll, since the read
        // that would have cleared it never ran (#305). A dead link sends no bytes at all, which
        // the read deadline (`MQTT_READ_TIMEOUT_SECS`) and `MQTT_STALE_CONNECTION_SECS` catch;
        // one still delivering telemetry is alive whatever it does with PINGREQ.
        log::trace!("Transmitting PINGREQ keep-alive packet");

        let ping = encode_pingreq();
        self.write_frame_guarded(&ping, timer).await
    }

    /// Returns true once either side of the stream is permanently desynced.
    ///
    /// The write side poisons when a write fails, times out or is cancelled part-way (its future
    /// dropped, by a `select!` or a timeout): it may have put a partial frame on the wire and,
    /// unlike a read, has no resumable progress state, so every later `publish_command`,
    /// `send_ping` and automatic PUBACK returns `ConnectionAborted`. The read side poisons on a
    /// malformed length prefix or an oversized frame, after which every read returns
    /// `InvalidInput`. Either way the client can never recover; the correct response is to drop
    /// the connection and reconnect (`PrinterClient::disconnect_mqtt()`), not to retry. Messages
    /// already buffered are still there to take with [`poll_telemetry`](Self::poll_telemetry).
    pub fn is_poisoned(&self) -> bool {
        // A write holds `&mut self`, so a caller sees the flag set only once the write has ended.
        self.write_unfinished || matches!(self.read_state, FrameReadState::Poisoned)
    }

    /// Advances the liveness clocks by `elapsed_secs` and reports the first violated condition.
    ///
    /// Two independent conditions, checked in this order:
    ///
    /// 1. [`Liveness::WriteZombie`]: a published command has gone [`MQTT_ZOMBIE_TIMEOUT_SECS`]
    ///    with no answer [REF-MQTT-ZOMBIE].
    /// 2. [`Liveness::Stale`]: no packets of any kind for `MQTT_STALE_CONNECTION_SECS` (60s),
    ///    a silently dropped connection [REF-MQTT-CONN].
    ///
    /// Both mean the connection should be dropped and re-established.
    pub fn tick_zombie_check(&mut self, elapsed_secs: u32) -> Result<(), Liveness> {
        // Age out unacknowledged QoS 1 entries. Without this, a broker that drops PUBACKs leaks
        // `in_flight` entries with no expiry and no drain, and `publish_command` returns
        // saturation forever — see `MQTT_IN_FLIGHT_TTL_SECS`.
        self.in_flight.retain(|packet_id, age_secs| {
            *age_secs += elapsed_secs;
            if *age_secs >= MQTT_IN_FLIGHT_TTL_SECS {
                log::warn!(
                    "Dropping unacknowledged QoS 1 packet_id {} after {}s with no PUBACK",
                    packet_id,
                    age_secs
                );
                return false;
            }
            true
        });

        if let Some(ref mut secs) = self.write_pending_secs {
            *secs += elapsed_secs;
            if *secs >= MQTT_ZOMBIE_TIMEOUT_SECS {
                log::warn!(
                    "Zombie state detected: command issued but zero telemetry updates received for >= {}s",
                    MQTT_ZOMBIE_TIMEOUT_SECS
                );
                return Err(Liveness::WriteZombie);
            }
        }

        self.secs_since_last_message += elapsed_secs;
        if self.secs_since_last_message >= MQTT_STALE_CONNECTION_SECS {
            log::warn!(
                "Connection stale: no packets received for >= {}s",
                MQTT_STALE_CONNECTION_SECS
            );
            return Err(Liveness::Stale);
        }

        Ok(())
    }

    /// Returns the number of current un-acknowledged QoS 1 packets.
    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_packet_id_advance() {
        for (label, current, expected) in [
            ("Packet ID must skip 0 after wraparound", u16::MAX, 1),
            ("normal increment", 100, 101),
            (
                "ID before MAX should increment normally",
                u16::MAX - 1,
                u16::MAX,
            ),
        ] {
            assert_eq!(advance_packet_id(current), expected, "{label}");
        }
    }

    /// A broker's CONNACK, `publishes` QoS 1 reports numbered from 1, then the SUBACK.
    fn handshake_with_early_publishes(publishes: u16) -> crate::test_support::MockIo {
        let [id_hi, id_lo] = SUBSCRIBE_PACKET_ID.to_be_bytes();
        let mut chunks = vec![vec![0x20, 0x02, 0x00, 0x00]];
        chunks.extend(
            (1..=publishes).map(|id| encode_publish_qos1(id, "report", format!("{id}").as_bytes())),
        );
        chunks.push(vec![0x90, 0x03, id_hi, id_lo, 0x01]);
        let chunks: Vec<&[u8]> = chunks.iter().map(Vec::as_slice).collect();
        crate::test_support::MockIo::with_chunks(&chunks)
    }

    #[tokio::test]
    async fn test_publishes_before_the_suback_are_acknowledged_and_buffered() {
        // Regression (#836): MQTT 3.1.1 §3.8.4 allows this order, and connect() rejected it.
        let mut client = MqttClient::connect(
            handshake_with_early_publishes(2),
            "01P000000000000",
            "12345678",
        )
        .await
        .expect("a PUBLISH before the SUBACK must not fail the handshake");

        // After the CONNECT and SUBSCRIBE frames, one PUBACK each.
        assert_eq!(
            client.stream.writes[2..],
            [encode_puback(1), encode_puback(2)]
        );
        for expected in [b"1", b"2"] {
            let message = client.poll_telemetry(&DummyTimer).await.unwrap();
            assert_eq!(message.payload, expected);
        }
    }

    #[tokio::test]
    async fn test_endless_publishes_without_a_suback_fail_the_handshake() {
        let result = MqttClient::connect(
            handshake_with_early_publishes(MQTT_MAX_PUBLISHES_BEFORE_SUBACK as u16 + 1),
            "01P000000000000",
            "12345678",
        )
        .await;
        assert!(matches!(result.err(), Some(Error::ProtocolViolation(_))));
    }

    #[cfg(feature = "tokio")]
    mod async_tests {
        use super::super::*;
        use crate::io::TokioIo;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        /// Plays the broker's side of the handshake: CONNACK accepted, then a SUBACK granting `suback_code`.
        async fn serve_handshake(server: &mut tokio::io::DuplexStream, suback_code: u8) {
            let mut discard = [0u8; 256];
            let _ = server.read(&mut discard).await;
            server.write_all(&[0x20, 0x02, 0x00, 0x00]).await.unwrap();
            server.flush().await.unwrap();
            let _ = server.read(&mut discard).await;
            let [id_hi, id_lo] = SUBSCRIBE_PACKET_ID.to_be_bytes();
            server
                .write_all(&[0x90, 0x03, id_hi, id_lo, suback_code])
                .await
                .unwrap();
            server.flush().await.unwrap();
        }

        #[tokio::test]
        async fn test_connack_rejection_returns_access_denied() {
            let (client_stream, mut server_stream) = tokio::io::duplex(8192);

            let server_task = tokio::spawn(async move {
                // Read and discard the CONNECT packet
                let mut discard = vec![0u8; 256];
                let _ = server_stream.read(&mut discard).await;

                // Reply with CONNACK: return code 5 (not authorized)
                server_stream
                    .write_all(&[0x20, 0x02, 0x00, 0x05])
                    .await
                    .unwrap();
                server_stream.flush().await.unwrap();
            });

            let result =
                MqttClient::connect(TokioIo::new(client_stream), "01P000000000000", "12345678")
                    .await;
            let err = result.err().expect("Expected error, got Ok");
            assert!(
                matches!(err, crate::error::Error::AccessDenied),
                "Expected AccessDenied, got {:?}",
                err
            );
            server_task.await.unwrap();
        }

        #[tokio::test]
        async fn test_connack_server_unavailable_returns_protocol_violation() {
            // CONNACK codes 1-3 (unacceptable protocol version, identifier rejected,
            // server unavailable) are distinct from 4-5 (bad credentials/not authorized) — only
            // the latter pair means the access code was actually rejected. Code 3 here
            // (server unavailable) must not misdiagnose as AccessDenied.
            let (client_stream, mut server_stream) = tokio::io::duplex(8192);

            let server_task = tokio::spawn(async move {
                let mut discard = vec![0u8; 256];
                let _ = server_stream.read(&mut discard).await;

                // Reply with CONNACK: return code 3 (server unavailable)
                server_stream
                    .write_all(&[0x20, 0x02, 0x00, 0x03])
                    .await
                    .unwrap();
                server_stream.flush().await.unwrap();
            });

            let result =
                MqttClient::connect(TokioIo::new(client_stream), "01P000000000000", "12345678")
                    .await;
            let err = result.err().expect("Expected error, got Ok");
            assert!(
                matches!(err, crate::error::Error::ProtocolViolation(_)),
                "Expected ProtocolViolation, got {:?}",
                err
            );
            server_task.await.unwrap();
        }

        #[tokio::test]
        async fn test_suback_rejection_returns_protocol_violation() {
            let (client_stream, mut server_stream) = tokio::io::duplex(8192);

            let server_task = tokio::spawn(async move {
                // SUBACK return code 0x80: subscription rejected.
                serve_handshake(&mut server_stream, 0x80).await;
            });

            let result =
                MqttClient::connect(TokioIo::new(client_stream), "01P000000000000", "12345678")
                    .await;
            let err = result.err().expect("Expected error, got Ok");
            assert!(
                matches!(err, crate::error::Error::ProtocolViolation(_)),
                "Expected ProtocolViolation for SUBACK rejection, got {:?}",
                err
            );
            server_task.await.unwrap();
        }

        #[tokio::test]
        async fn test_poll_telemetry_resumes_split_frame_through_persistent_client() {
            // The resumable-frame-read invariant (.claude/rules/wire-read-deadline.md)
            // was previously only unit-tested against a bare `FrameReadState`/`read_exact_packet`
            // call (frame.rs) — never through a live, persistent `MqttClient::read_state`
            // field with a real (non-Dummy) timer, the exact combination `PrinterClient` uses via
            // `poll_telemetry`. A regression reconstructing a fresh `FrameReadState`
            // per `poll_wire()` call (instead of reusing `self.read_state`) would go uncaught
            // without this. The first poll must genuinely end mid-frame and a *second* call must
            // resume (#310): the server holds the second half until the first poll is gone.
            let (client_stream, mut server_stream) = tokio::io::duplex(8192);
            let (resume_tx, resume_rx) = tokio::sync::oneshot::channel::<()>();

            let server_task = tokio::spawn(async move {
                serve_handshake(&mut server_stream, 0x01).await;

                // Split a real PUBLISH QoS 1 frame across two writes, releasing the second half
                // only after the client's first poll has read the first half and been dropped.
                let frame =
                    encode_publish_qos1(1, "device/01P000000000000/report", b"{\"print\":{}}");
                let split = frame.len() / 2;
                server_stream.write_all(&frame[..split]).await.unwrap();
                server_stream.flush().await.unwrap();
                resume_rx.await.unwrap();
                server_stream.write_all(&frame[split..]).await.unwrap();
                server_stream.flush().await.unwrap();

                // Drain the automatic PUBACK the client sends back for the QoS 1 PUBLISH.
                let _ = server_stream.read(&mut [0u8; 256]).await;
            });

            let mut client =
                MqttClient::connect(TokioIo::new(client_stream), "01P000000000000", "12345678")
                    .await
                    .expect("connect should succeed");

            let timer = crate::io::tokio::TokioTimer::new();
            let first = tokio::time::timeout(
                core::time::Duration::from_millis(200),
                client.poll_telemetry(&timer),
            )
            .await;
            assert!(
                first.is_err(),
                "the first poll must end with only half a frame read"
            );
            assert!(
                !matches!(client.read_state, FrameReadState::Idle),
                "the partial frame must be held in the persistent read_state"
            );
            resume_tx.send(()).unwrap();

            let msg = tokio::time::timeout(
                core::time::Duration::from_secs(5),
                client.poll_telemetry(&timer),
            )
            .await
            .expect("poll_telemetry hung past the meta-safety timeout")
            .expect("split PUBLISH frame should reassemble successfully");

            assert_eq!(msg.topic, "device/01P000000000000/report");
            assert_eq!(msg.payload, b"{\"print\":{}}");

            server_task.await.unwrap();
        }

        const DRAIN_TOPIC: &str = "device/01P000000000000/report";

        /// A client handshaken against a broker task, and the broker's stream afterwards.
        async fn drain_fixture() -> (
            MqttClient<TokioIo<tokio::io::DuplexStream>>,
            tokio::io::DuplexStream,
        ) {
            let (client_stream, mut server_stream) = tokio::io::duplex(65536);
            let handshake = tokio::spawn(async move {
                serve_handshake(&mut server_stream, 0x01).await;
                server_stream
            });
            let client =
                MqttClient::connect(TokioIo::new(client_stream), "01P000000000000", "12345678")
                    .await
                    .unwrap();
            (client, handshake.await.unwrap())
        }

        #[tokio::test]
        async fn test_drain_available_buffers_frames_in_order_and_acknowledges_them() {
            let (mut client, mut server) = drain_fixture().await;
            for (id, body) in [(1u16, &b"one"[..]), (2, b"two")] {
                server
                    .write_all(&encode_publish_qos1(id, DRAIN_TOPIC, body))
                    .await
                    .unwrap();
            }
            // A frame already pending was buffered earlier: the drained ones go after it.
            client.push_pending(MqttMessage {
                topic: "earlier".into(),
                payload: b"zero".to_vec(),
            });
            let timer = crate::io::tokio::TokioTimer::new();

            // Nothing more arrives after two frames, so the third read hits its deadline:
            // that is the normal end of a drain, not an error.
            client.drain_available(&timer).await.unwrap();

            let payloads: Vec<Vec<u8>> = core::iter::from_fn(|| client.take_pending())
                .map(|m| m.message.payload)
                .collect();
            assert_eq!(
                payloads,
                vec![b"zero".to_vec(), b"one".to_vec(), b"two".to_vec()]
            );
            let mut acks = [0u8; 8];
            server.read_exact(&mut acks).await.unwrap();
            assert_eq!(acks, [0x40, 0x02, 0, 1, 0x40, 0x02, 0, 2]);
        }

        #[tokio::test]
        async fn test_drain_available_stops_after_its_frame_limit() {
            let (mut client, mut server) = drain_fixture().await;
            let sent = MQTT_DRAIN_MAX_FRAMES + 4;
            for id in 1..=sent as u16 {
                server
                    .write_all(&encode_publish_qos1(id, DRAIN_TOPIC, b"x"))
                    .await
                    .unwrap();
            }
            let timer = crate::io::tokio::TokioTimer::new();

            client.drain_available(&timer).await.unwrap();
            assert_eq!(client.pending_messages.len(), MQTT_DRAIN_MAX_FRAMES);

            // The rest is still on the wire, and the next call carries on in order.
            client.drain_available(&timer).await.unwrap();
            assert_eq!(client.pending_messages.len(), sent);
        }

        #[tokio::test]
        async fn test_drain_available_resumes_a_frame_its_deadline_cut_short() {
            let (mut client, mut server) = drain_fixture().await;
            let frame = encode_publish_qos1(1, DRAIN_TOPIC, b"{\"print\":{}}");
            let split = frame.len() / 2;
            server.write_all(&frame[..split]).await.unwrap();
            let timer = crate::io::tokio::TokioTimer::new();

            client.drain_available(&timer).await.unwrap();
            assert!(
                client.pending_messages.is_empty(),
                "half a frame is no message"
            );

            server.write_all(&frame[split..]).await.unwrap();
            client.drain_available(&timer).await.unwrap();
            let message = client.take_pending().expect("the completed frame").message;
            assert_eq!(message.payload, b"{\"print\":{}}");
        }

        #[tokio::test]
        async fn test_drain_available_does_nothing_without_a_real_clock() {
            let (mut client, mut server) = drain_fixture().await;
            server
                .write_all(&encode_publish_qos1(1, DRAIN_TOPIC, b"x"))
                .await
                .unwrap();

            client.drain_available(&DummyTimer).await.unwrap();

            assert!(
                client.pending_messages.is_empty(),
                "an unbounded read would hang a transfer on a quiet broker"
            );
        }

        #[tokio::test]
        async fn test_drain_available_does_not_evict_a_full_buffer() {
            let (mut client, mut server) = drain_fixture().await;
            client.push_pending(MqttMessage {
                topic: "old".into(),
                payload: vec![0; pending::MQTT_PENDING_BUFFER_MAX_BYTES - 1000],
            });
            server
                .write_all(&encode_publish_qos1(1, DRAIN_TOPIC, b"new"))
                .await
                .unwrap();
            let timer = crate::io::tokio::TokioTimer::new();

            client.drain_available(&timer).await.unwrap();

            // The new frame stays in the socket for `poll_telemetry` to read later.
            assert_eq!(client.pending_messages.len(), 1);
            assert_eq!(client.pending_messages[0].message.topic, "old");
        }

        #[tokio::test]
        async fn test_qos1_publish_delivered_when_puback_write_fails() {
            // A failed automatic PUBACK used to `?` out of poll_wire *after* the PUBLISH had
            // already been read off the wire and parsed, destroying the payload. Because
            // write_frame_guarded poisons the write channel on failure and rejects every
            // later write up front, every subsequent QoS 1 telemetry PUBLISH died the same
            // way — telemetry stopped entirely on a socket that was still producing frames.
            // Pre-poisoning the write channel is the deterministic stand-in for the real
            // trigger (a stalled or reset TCP write).
            let (client_stream, mut server_stream) = tokio::io::duplex(8192);

            let server_task = tokio::spawn(async move {
                serve_handshake(&mut server_stream, 0x01).await;

                let frame =
                    encode_publish_qos1(1, "device/01P000000000000/report", b"{\"print\":{}}");
                server_stream.write_all(&frame).await.unwrap();
                server_stream.flush().await.unwrap();

                // Keep the server side alive so the duplex doesn't close under the client.
                tokio::time::sleep(core::time::Duration::from_millis(500)).await;
            });

            let mut client =
                MqttClient::connect(TokioIo::new(client_stream), "01P000000000000", "12345678")
                    .await
                    .expect("connect should succeed");

            // Poison the write channel so the automatic PUBACK write fails.
            client.write_unfinished = true;
            // Stamped, so the poll reads instead of failing on a keepalive ping first.
            client.last_outbound_ms = Some(0);

            let timer = crate::io::tokio::TokioTimer::new();
            let msg = tokio::time::timeout(
                core::time::Duration::from_secs(5),
                client.poll_telemetry(&timer),
            )
            .await
            .expect("poll_telemetry hung past the meta-safety timeout")
            .expect("PUBLISH must still be delivered when its PUBACK write fails");

            assert_eq!(msg.topic, "device/01P000000000000/report");
            assert_eq!(msg.payload, b"{\"print\":{}}");

            server_task.abort();
        }

        #[tokio::test]
        async fn test_publish_survives_poll_dropped_during_puback_and_write_poisons() {
            // Regression (#306): dropping poll_wire while its PUBACK write was pending lost the
            // already-parsed PUBLISH, and left a possibly half-written frame unpoisoned since
            // inspect_err never runs on a drop. The client->server direction is filled first so
            // the PUBACK write blocks, and a timeout drops the poll the way a select! loser is.
            const CAPACITY: usize = 64;
            let (client_stream, mut server_stream) = tokio::io::duplex(CAPACITY);

            let server_task = tokio::spawn(async move {
                serve_handshake(&mut server_stream, 0x01).await;
                let frame =
                    encode_publish_qos1(1, "device/01P000000000000/report", b"{\"print\":{}}");
                server_stream.write_all(&frame).await.unwrap();
                // Never read again, so the client's writes back up; stay alive meanwhile.
                tokio::time::sleep(core::time::Duration::from_secs(5)).await;
            });

            let mut client =
                MqttClient::connect(TokioIo::new(client_stream), "01P000000000000", "12345678")
                    .await
                    .expect("connect should succeed");

            client
                .stream
                .get_mut()
                .write_all(&[0u8; CAPACITY])
                .await
                .expect("fill the client->server buffer");

            let dropped = tokio::time::timeout(
                core::time::Duration::from_millis(200),
                client.poll_telemetry(&DummyTimer),
            )
            .await;
            assert!(dropped.is_err(), "the PUBACK write must have been pending");
            // Before any further call: `ensure_mqtt()` asks first, and must redial now rather
            // than let one more command fail (#834).
            assert!(
                client.is_poisoned(),
                "a write dropped mid-frame must poison"
            );

            let msg = client
                .poll_telemetry(&DummyTimer)
                .await
                .expect("the parsed PUBLISH must be delivered from the pending buffer");
            assert_eq!(msg.payload, b"{\"print\":{}}");

            assert!(matches!(
                client.send_ping(&DummyTimer).await,
                Err(Error::Network(SocketError::ConnectionAborted))
            ));

            server_task.abort();
        }

        #[tokio::test]
        async fn test_parked_publish_is_delivered_after_older_buffered_messages() {
            // Regression (#735): the message parked across a cancelled PUBACK write used to sit
            // at the front of `pending_messages`, so the next poll returned it ahead of older
            // messages already buffered (by `poll_until`'s stash or `drain_available`).
            const CAPACITY: usize = 64;
            let (client_stream, mut server_stream) = tokio::io::duplex(CAPACITY);

            let server_task = tokio::spawn(async move {
                serve_handshake(&mut server_stream, 0x01).await;
                let frame = encode_publish_qos1(1, DRAIN_TOPIC, b"newest");
                server_stream.write_all(&frame).await.unwrap();
                tokio::time::sleep(core::time::Duration::from_secs(5)).await;
            });

            let mut client =
                MqttClient::connect(TokioIo::new(client_stream), "01P000000000000", "12345678")
                    .await
                    .expect("connect should succeed");
            for payload in [&b"older-1"[..], b"older-2"] {
                client.push_pending(MqttMessage {
                    topic: "earlier".into(),
                    payload: payload.to_vec(),
                });
            }
            // Read through `poll_wire`, as `poll_until` does, so the buffer stays as it is.
            client
                .stream
                .get_mut()
                .write_all(&[0u8; CAPACITY])
                .await
                .expect("fill the client->server buffer");
            let dropped = tokio::time::timeout(
                core::time::Duration::from_millis(200),
                client.poll_wire(&DummyTimer),
            )
            .await;
            assert!(dropped.is_err(), "the PUBACK write must have been pending");

            let mut payloads = Vec::new();
            for _ in 0..3 {
                payloads.push(client.poll_telemetry(&DummyTimer).await.unwrap().payload);
            }
            assert_eq!(
                payloads,
                vec![b"older-1".to_vec(), b"older-2".to_vec(), b"newest".to_vec()]
            );
            assert_eq!(client.pending_bytes, 0);
            assert!(client.pending_messages.is_empty() && client.parked.is_none());

            server_task.abort();
        }

        /// A clock that only moves when a `sleep` completes, by the slept duration.
        ///
        /// Against a stream that is `Pending` this turns every read deadline into an instant,
        /// deterministic expiry that advances time by exactly the deadline, so a test can run a
        /// 30 s wait without waiting. It yields once before completing, so a write that is ready
        /// wins its race against the write deadline.
        struct VirtualClock {
            now_ms: core::cell::Cell<u64>,
        }

        impl crate::io::TimerProvider for VirtualClock {
            async fn sleep(
                &self,
                duration: core::time::Duration,
            ) -> Result<(), crate::io::TimerError> {
                let mut yielded = false;
                core::future::poll_fn(|cx| {
                    if yielded {
                        core::task::Poll::Ready(())
                    } else {
                        yielded = true;
                        cx.waker().wake_by_ref();
                        core::task::Poll::Pending
                    }
                })
                .await;
                self.now_ms
                    .set(self.now_ms.get() + duration.as_millis() as u64);
                Ok(())
            }
            fn now_millis(&self) -> u64 {
                self.now_ms.get()
            }
        }

        #[tokio::test]
        async fn test_stalled_write_times_out_and_poisons() {
            // The peer never reads, so a frame larger than the buffer can't be written whole and
            // the write must end at MQTT_WRITE_TIMEOUT_SECS (#837).
            let (client_stream, _server_stream) = tokio::io::duplex(16);
            let mut client =
                MqttClient::with_stream(TokioIo::new(client_stream), "01P000000000000");
            let clock = VirtualClock {
                now_ms: core::cell::Cell::new(0),
            };

            let result = tokio::time::timeout(
                core::time::Duration::from_secs(5),
                client.publish_command(&[b' '; 64], &clock),
            )
            .await
            .expect("the write must end at its own deadline");

            assert!(matches!(result, Err(Error::Network(SocketError::TimedOut))));
            assert_eq!(clock.now_ms.get(), MQTT_WRITE_TIMEOUT_SECS * 1000);
            assert!(client.is_poisoned());
            assert_eq!(client.in_flight_count(), 0);
            assert!(matches!(
                client.send_ping(&clock).await,
                Err(Error::Network(SocketError::ConnectionAborted))
            ));
        }

        /// One step of a [`ScriptedIo`] read side.
        enum Step {
            /// Bytes delivered by as many reads as the caller needs to take them.
            Bytes(Vec<u8>),
            /// One read that never completes, so its deadline fires.
            Silence,
        }

        /// A stream that replays [`Step`]s on read and records every write with the virtual time it happened at.
        struct ScriptedIo<'a> {
            steps: std::collections::VecDeque<Step>,
            clock: &'a VirtualClock,
            writes: Vec<(u64, Vec<u8>)>,
        }

        impl embedded_io_async::ErrorType for ScriptedIo<'_> {
            type Error = embedded_io_async::ErrorKind;
        }

        impl embedded_io_async::Read for ScriptedIo<'_> {
            async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
                match self.steps.pop_front() {
                    Some(Step::Bytes(mut bytes)) => {
                        let n = bytes.len().min(buf.len());
                        buf[..n].copy_from_slice(&bytes[..n]);
                        if n < bytes.len() {
                            bytes.drain(..n);
                            self.steps.push_front(Step::Bytes(bytes));
                        }
                        Ok(n)
                    }
                    Some(Step::Silence) | None => core::future::pending().await,
                }
            }
        }

        impl embedded_io_async::Write for ScriptedIo<'_> {
            async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
                self.writes.push((self.clock.now_ms.get(), buf.to_vec()));
                Ok(buf.len())
            }
            async fn flush(&mut self) -> Result<(), Self::Error> {
                Ok(())
            }
        }

        #[tokio::test]
        async fn test_ping_goes_out_before_the_broker_deadline_on_a_silent_link() {
            // Regression (#734): a poll starting 19 s after the last outbound frame used to
            // block for the full 30 s read before the ping check ran again, which left 49 s of
            // outbound silence against a 45 s broker deadline.
            let clock = VirtualClock {
                now_ms: core::cell::Cell::new(19_000),
            };
            let io = ScriptedIo {
                steps: std::collections::VecDeque::new(),
                clock: &clock,
                writes: Vec::new(),
            };
            let mut client = MqttClient::with_stream(io, "01P000000000000");
            client.last_outbound_ms = Some(0);

            let result = client.poll_wire(&clock).await;

            // The caller still sees the full 30 s wait, not a shortened one.
            assert!(matches!(result, Err(Error::Network(SocketError::TimedOut))));
            assert_eq!(clock.now_ms.get(), 19_000 + MQTT_READ_TIMEOUT_SECS * 1000);

            let ping_times: Vec<u64> = client
                .stream
                .writes
                .iter()
                .inspect(|(_, bytes)| assert_eq!(bytes, &encode_pingreq()))
                .map(|(at_ms, _)| *at_ms)
                .collect();
            assert_eq!(ping_times, vec![20_000, 40_000]);
            // Outbound silence never reached the 45 s the broker allows.
            let mut last_ms = 0;
            for at_ms in ping_times {
                assert!(at_ms - last_ms < 45_000);
                last_ms = at_ms;
            }
        }

        #[tokio::test]
        async fn test_wake_time_ends_the_read_without_restarting_the_silence_limit() {
            // #900: a wake cuts the read short, and the waiting done before it still counts
            // towards the 30 s after which the link is reported dead.
            let clock = VirtualClock {
                now_ms: core::cell::Cell::new(0),
            };
            let io = ScriptedIo {
                steps: std::collections::VecDeque::new(),
                clock: &clock,
                writes: Vec::new(),
            };
            let mut client = MqttClient::with_stream(io, "01P000000000000");
            client.last_outbound_ms = Some(0);

            for wake_at_ms in [10_000, 25_000] {
                let woken = client.poll_wire_until(&clock, Some(wake_at_ms)).await;
                assert!(matches!(woken, Ok(None)), "got {woken:?}");
                assert_eq!(clock.now_ms.get(), wake_at_ms);
            }
            let limit_ms = MQTT_READ_TIMEOUT_SECS * 1000;
            // Both due at once: the wake first, the dead link on the next call.
            let woken = client.poll_wire_until(&clock, Some(limit_ms)).await;
            assert!(matches!(woken, Ok(None)), "got {woken:?}");
            assert_eq!(clock.now_ms.get(), limit_ms);

            let dead = client.poll_wire(&clock).await;
            assert!(matches!(dead, Err(Error::Network(SocketError::TimedOut))));
            // The least a read waits, not another 30 s.
            assert_eq!(clock.now_ms.get(), limit_ms + 1);

            // Reporting it starts the count again, so a retry gets a full wait.
            let dead = client.poll_wire(&clock).await;
            assert!(matches!(dead, Err(Error::Network(SocketError::TimedOut))));
            assert_eq!(clock.now_ms.get(), 2 * limit_ms + 1);
        }

        #[tokio::test]
        async fn test_frame_split_across_a_ping_shortened_read_still_decodes() {
            // The read is cut short for the ping while half the frame is in `read_state`; the
            // other half arrives after, and the message must come out whole.
            let clock = VirtualClock {
                now_ms: core::cell::Cell::new(19_000),
            };
            let payload = b"{\"print\":{}}";
            let mut frame = vec![0x30];
            let body_len = 2 + DRAIN_TOPIC.len() + payload.len();
            frame.push(body_len as u8);
            frame.extend_from_slice(&(DRAIN_TOPIC.len() as u16).to_be_bytes());
            frame.extend_from_slice(DRAIN_TOPIC.as_bytes());
            frame.extend_from_slice(payload);
            let split = frame.len() / 2;
            let io = ScriptedIo {
                steps: [
                    Step::Bytes(frame[..split].to_vec()),
                    Step::Silence,
                    Step::Bytes(frame[split..].to_vec()),
                ]
                .into(),
                clock: &clock,
                writes: Vec::new(),
            };
            let mut client = MqttClient::with_stream(io, "01P000000000000");
            client.last_outbound_ms = Some(0);

            let message = client.poll_wire(&clock).await.expect("whole frame");

            assert_eq!(message.topic, DRAIN_TOPIC);
            assert_eq!(message.payload, payload);
            assert_eq!(client.stream.writes.len(), 1);
            assert_eq!(client.stream.writes[0], (20_000, encode_pingreq()));
        }

        #[tokio::test]
        async fn test_publish_command_does_not_reset_zombie_timer_while_pending() {
            // publish_command() used to unconditionally set write_pending_secs to
            // Some(0) on every call, even while an earlier command's response was still
            // outstanding. A steady stream of new commands would then mask that earlier
            // command's zombie state forever, since the counter never reached
            // MQTT_ZOMBIE_TIMEOUT_SECS. It must only arm on the *first* unanswered command.
            //
            // Constructs the client directly (bypassing the CONNECT/SUBSCRIBE handshake
            // entirely, permitted since this test lives in the same module as the private
            // fields) rather than draining publish_command's writes with hand-rolled
            // one-shot `.read()` calls on a mock server: two publish_command calls in a row
            // have no read round-trip between them (unlike CONNECT->SUBSCRIBE, which the
            // client's own handshake await naturally serializes), so both writes can land in
            // the duplex buffer before a mock reader ever polls it — coalescing into a single
            // `.read()` and leaving a second one-shot `.read()` blocked forever. Just holding
            // `_server_stream` open (never reading it) sidesteps that hazard entirely.
            let (client_stream, _server_stream) = tokio::io::duplex(8192);
            let mut client =
                MqttClient::with_stream(TokioIo::new(client_stream), "01P000000000000");

            client
                .publish_command(b"{}", &DummyTimer)
                .await
                .expect("first publish failed");
            assert_eq!(client.write_pending_secs, Some(0));

            client.tick_zombie_check(5).expect("tick should not error");
            assert_eq!(client.write_pending_secs, Some(5));

            client
                .publish_command(b"{}", &DummyTimer)
                .await
                .expect("second publish failed");
            assert_eq!(
                client.write_pending_secs,
                Some(5),
                "a second publish while the first is still unanswered must not reset the zombie timer"
            );
        }

        #[tokio::test]
        async fn test_keepalive_ping_fires_only_once_the_interval_has_elapsed() {
            // Regression (issue #113): CONNECT advertises MQTT_KEEP_ALIVE_SECS, obliging this
            // client to send traffic within 45s, but nothing in the library did — a consumer
            // polling telemetry in a loop sent zero bytes and was dropped by the broker.
            //
            // Drives a controllable clock rather than TokioTimer: the interval under test is
            // 20s, and TokioTimer measures from its own construction, so a real-clock test would
            // have to either sleep 20s or backdate into a saturating_sub floor of 0.
            struct FakeClock {
                now_ms: core::cell::Cell<u64>,
            }
            impl crate::io::TimerProvider for FakeClock {
                async fn sleep(
                    &self,
                    _duration: core::time::Duration,
                ) -> Result<(), crate::io::TimerError> {
                    // Never completes, so write_frame_with_timer's write-vs-deadline race is
                    // always won by the write. A sleep that returned instantly would make every
                    // write look like a timeout.
                    core::future::pending().await
                }
                fn now_millis(&self) -> u64 {
                    self.now_ms.get()
                }
            }

            let timer = FakeClock {
                now_ms: core::cell::Cell::new(1_000),
            };
            let (client_stream, mut server_stream) = tokio::io::duplex(8192);
            let mut client =
                MqttClient::with_stream(TokioIo::new(client_stream), "01P000000000000");

            // `connect()` has no timer, so the first check can't tell how long ago the SUBSCRIBE
            // went out. It must ping; stamping the clock instead let a client idle for 30 s
            // after connecting pass the broker's 45 s limit (#835).
            client
                .send_keepalive_if_due(&timer)
                .await
                .expect("the first ping should send");
            let mut ping = [0u8; 2];
            tokio::time::timeout(
                core::time::Duration::from_secs(5),
                server_stream.read_exact(&mut ping),
            )
            .await
            .expect("the first check must ping")
            .unwrap();
            assert_eq!(ping[..], encode_pingreq());
            assert_eq!(client.last_outbound_ms, Some(1_000));

            // Inside the interval: no ping.
            timer.now_ms.set(2_000);
            client
                .send_keepalive_if_due(&timer)
                .await
                .expect("in-interval call should not error");
            assert_eq!(
                client.last_outbound_ms,
                Some(1_000),
                "no ping is due while the connection has recent outbound traffic"
            );

            // Advance past the interval; the ping must now fire without any caller action — in
            // particular without the caller having driven tick_zombie_check, which is what the
            // pre-existing secs_since_last_message counter would have required.
            timer
                .now_ms
                .set(timer.now_ms.get() + (MQTT_PING_INTERVAL_SECS + 1) * 1000);
            client
                .send_keepalive_if_due(&timer)
                .await
                .expect("keepalive ping should send");
            assert_eq!(
                client.last_outbound_ms,
                Some(timer.now_ms.get()),
                "a ping must be sent once the outbound-silence interval has elapsed"
            );

            // Regression (#305): a second ping falling due before the first PINGRESP has been
            // read — the caller simply hasn't polled — used to return Timeout before any read,
            // on every later poll, wedging a healthy link. It must just ping again.
            timer
                .now_ms
                .set(timer.now_ms.get() + (MQTT_PING_INTERVAL_SECS + 1) * 1000);
            client
                .send_keepalive_if_due(&timer)
                .await
                .expect("an unread PINGRESP must not fail the next keepalive");
            assert_eq!(client.last_outbound_ms, Some(timer.now_ms.get()));
        }

        #[tokio::test]
        async fn test_saturated_in_flight_queue_reports_backpressure_and_drains_on_tick() {
            // Regression: in_flight entries were removed only by a matching PUBACK, so a broker
            // that dropped acks leaked them permanently and every later publish_command returned
            // SocketError::TimedOut forever — inviting a caller's retry-on-timeout policy into an
            // infinite loop against a condition that was neither a timeout nor self-clearing.
            let (client_stream, _server_stream) = tokio::io::duplex(64 * 1024);
            let mut client =
                MqttClient::with_stream(TokioIo::new(client_stream), "01P000000000000");
            client.in_flight = (0..MQTT_IN_FLIGHT_LIMIT as u16)
                .map(|id| (id + 1, 0))
                .collect();

            let result = client.publish_command(b"{}", &DummyTimer).await;
            assert!(
                matches!(result, Err(Error::Backpressure)),
                "saturation must report Backpressure, not a timeout, got {:?}",
                result
            );

            // A tick below the TTL leaves the queue saturated; crossing it drains it. Ages are
            // set directly and `secs_since_last_message` reset before each tick, so the
            // independent 60s stale-connection valve doesn't fire first and mask what's being
            // tested (it would, on any single tick large enough to reach the TTL).
            client.secs_since_last_message = 0;
            client.tick_zombie_check(1).expect("tick should not error");
            assert_eq!(client.in_flight_count(), MQTT_IN_FLIGHT_LIMIT);

            for age in client.in_flight.values_mut() {
                *age = MQTT_IN_FLIGHT_TTL_SECS - 1;
            }
            client.secs_since_last_message = 0;
            client.tick_zombie_check(1).expect("tick should not error");
            assert_eq!(client.in_flight_count(), 0);
            client
                .publish_command(b"{}", &DummyTimer)
                .await
                .expect("publish must succeed once the leaked entries aged out");
        }

        #[tokio::test]
        async fn test_poll_wire_only_clears_zombie_timer_on_matching_sequence_id() {
            // Regression for the bug this issue tracks: poll_wire's PUBLISH arm used to reset
            // write_pending_secs unconditionally on any incoming PUBLISH. Background telemetry
            // (push_status) arrives far more often than MQTT_ZOMBIE_TIMEOUT_SECS and carries its
            // own independent sequence_id, so that reset masked a real zombie episode (broker
            // silently discarding commands) forever. It must only clear on a PUBLISH whose
            // sequence_id matches the outstanding command's.
            let (client_stream, mut server_stream) = tokio::io::duplex(8192);
            let mut client =
                MqttClient::with_stream(TokioIo::new(client_stream), "01P000000000000");
            client.write_pending_secs = Some(0);
            client.write_pending_echo = Some(EchoKey {
                command: "gcode_line".to_string(),
                sequence_id: 100002,
            });

            // Unrelated telemetry with its own low-value sequence_id must not clear the timer.
            let telemetry = encode_publish_qos1(
                1,
                "device/01P000000000000/report",
                b"{\"print\":{\"sequence_id\":\"1\"}}",
            );
            server_stream.write_all(&telemetry).await.unwrap();
            server_stream.flush().await.unwrap();

            let timer = crate::client::dummy::DummyTimer;
            client
                .poll_wire(&timer)
                .await
                .expect("telemetry PUBLISH should parse");
            assert_eq!(
                client.write_pending_secs,
                Some(0),
                "unrelated telemetry must not clear the write-zombie timer"
            );

            // A frame carrying the same number under a different command — the printer's own
            // push_status counter, or another client's echo on the shared report topic — is not
            // this command's ack either.
            let collision = encode_publish_qos1(
                3,
                "device/01P000000000000/report",
                b"{\"print\":{\"command\":\"push_status\",\"sequence_id\":\"100002\"}}",
            );
            server_stream.write_all(&collision).await.unwrap();
            server_stream.flush().await.unwrap();
            client
                .poll_wire(&timer)
                .await
                .expect("colliding PUBLISH should parse");
            assert_eq!(
                client.write_pending_secs,
                Some(0),
                "a sequence_id match under a different command must not clear the timer"
            );

            // The matching ack must clear it.
            let ack = encode_publish_qos1(
                2,
                "device/01P000000000000/report",
                b"{\"print\":{\"command\":\"gcode_line\",\"sequence_id\":\"100002\",\"result\":\"success\"}}",
            );
            server_stream.write_all(&ack).await.unwrap();
            server_stream.flush().await.unwrap();

            client
                .poll_wire(&timer)
                .await
                .expect("matching ack PUBLISH should parse");
            assert_eq!(
                client.write_pending_secs, None,
                "a PUBLISH echoing the outstanding command's sequence_id must clear the timer"
            );
            assert_eq!(client.write_pending_echo, None);
        }

        #[tokio::test]
        async fn test_pushall_zombie_timer_clears_on_any_publish_since_it_has_no_echoed_ack() {
            // Regression: bambino-cli's monitor sends exactly one command at startup —
            // request_pushall() — then only pings. pushall (`pushing` wrapper) triggers an
            // unlabeled push_status stream [REF-MQTT-LIFECYCLE], not an echoed ack, so its
            // sequence_id can never match an incoming PUBLISH. Requiring strict correlation for
            // it (like print/system commands get) left write_pending_secs armed forever and
            // fired a false zombie timeout against real hardware within MQTT_ZOMBIE_TIMEOUT_SECS.
            let (client_stream, mut server_stream) = tokio::io::duplex(8192);
            let mut client =
                MqttClient::with_stream(TokioIo::new(client_stream), "01P000000000000");

            client
                .publish_command(
                    b"{\"pushing\":{\"command\":\"pushall\",\"sequence_id\":\"20001\"}}",
                    &DummyTimer,
                )
                .await
                .expect("pushall publish failed");
            assert_eq!(client.write_pending_secs, Some(0));
            assert_eq!(
                client.write_pending_echo, None,
                "pushall has no echoed ack to correlate against"
            );

            // An ordinary push_status update carrying the printer's own unrelated sequence_id
            // must still clear the timer, since pushall has nothing to correlate against.
            let telemetry = encode_publish_qos1(
                1,
                "device/01P000000000000/report",
                b"{\"print\":{\"sequence_id\":\"1\"}}",
            );
            server_stream.write_all(&telemetry).await.unwrap();
            server_stream.flush().await.unwrap();

            let timer = crate::client::dummy::DummyTimer;
            client
                .poll_wire(&timer)
                .await
                .expect("telemetry PUBLISH should parse");
            assert_eq!(client.write_pending_secs, None);
            assert_eq!(client.write_pending_echo, None);
        }
    }
}
