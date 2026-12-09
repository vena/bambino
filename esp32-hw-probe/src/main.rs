//! Current investigation: whether ping-bounded MQTT reads keep an idle session alive on an ESP32 (GitHub issue #763).
//!
//! #734 changed how `MqttClient::poll_wire` reads. It used to check the keep-alive once, then
//! read for up to `MQTT_READ_TIMEOUT_SECS` (30 s), so a poll that started 15-20 s after the last
//! outbound frame on a link with nothing inbound left the client silent past the broker's 45 s
//! deadline (1.5 x `MQTT_KEEP_ALIVE_SECS`). Now each read is bounded by the time until the next
//! ping falls due (`MQTT_PING_INTERVAL_SECS`, 20 s), the ping goes out, and the read resumes with
//! any partial frame kept. That changes read granularity on a working wire path, which
//! `.claude/rules/wire-framing-hardware-verification.md` says only hardware can confirm.
//!
//! The client doesn't expose its keep-alive clock, so the MQTT TLS stream is wrapped in a tap
//! (`Tap`) that follows the MQTT framing of the bytes in each direction and time-stamps every
//! frame it completes. PINGREQ, PINGRESP and every other outbound frame are logged with the gap
//! since the previous outbound frame. In order:
//!
//! 1. MQTT only (`connect_mqtt`, then `request_pushall`), with a real `EspIdfTimer`, and
//!    telemetry read until quiet.
//! 2. **Stage A, the #734 case**, `STAGE_A_RUNS` times: poll until the last outbound frame is a
//!    target age old (15.0 s rising to 18.6 s across the runs), then one `poll_telemetry` call,
//!    not raced against anything. Logs the age it started at, what it returned and after how
//!    long, and every PINGREQ and PINGRESP during it.
//! 3. **Stage B, idle soak**: `poll_telemetry` continuously for `STAGE_B_SECS` with no
//!    commands. Logs the largest outbound and inbound gaps and the ping counts.
//! 4. A summary, then the closing banner.
//!
//! A Stage A run **hit the #734 case** when the poll started 15-20 s after the last outbound
//! frame and returned nothing until the start age plus the time to its first message (or its
//! `TimedOut`) reached 45 s: the old code would have left the client silent past the broker's
//! deadline there. The summary counts such runs. None means this printer's telemetry never left
//! the link quiet long enough, and the run is weaker evidence.
//!
//! **Passes when** the largest outbound gap is under 25 s, every PINGREQ is answered, no
//! reconnect happens (MQTT TLS handshakes stay at 1), every Stage A ping goes out at about 20 s
//! of outbound silence, a poll that receives nothing returns `TimedOut` at about 30 s, and no
//! poll returns a decode error.
//!
//! **Running it.** Set `PROBE_ACCESS_CODE` in `.env`, leave the printer idle with no AMS activity
//! (no other client sending it commands), then:
//!
//! ```sh
//! cd esp32-hw-probe && PROBE_TIMEOUT=1500 ./run-probe.sh 763-test1.log
//! ```
//!
//! The transcript never logs the serial or the access code.
//!
//! Prior investigations are recoverable via `git log -- esp32-hw-probe/src/main.rs`.

use core::time::Duration;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use bambino::client::{PrinterClient, TelemetryEvent};
use bambino::io::esp_idf::{
    EspIdfRawStreamFactory, EspIdfTcpStream, EspIdfTimer, EspIdfTlsConnector,
};
use bambino::io::{SocketError, TimerProvider, TlsConnector, TlsVersion};
use bambino::{Error, PrinterIdentity};
use embassy_futures::select::{Either, select};

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::task::block_on;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::sys;
use esp_idf_svc::wifi::{AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi};

const WIFI_SSID: &str = env!("PROBE_WIFI_SSID");
const WIFI_PASS: &str = env!("PROBE_WIFI_PASS");
const PRINTER_IP: &str = env!("PROBE_PRINTER_IP");
const PRINTER_SERIAL: &str = env!("PROBE_SERIAL");
const ACCESS_CODE: Option<&str> = option_env!("PROBE_ACCESS_CODE");
/// `1` to run only the silent-link stage: polls go on while the printer is switched off.
const SILENT: Option<&str> = option_env!("PROBE_SILENT");
/// The silent stage ends after this many `TimedOut` returns, or `SILENT_CAP`.
const SILENT_TIMEOUTS: usize = 3;
const SILENT_CAP: Duration = Duration::from_secs(10 * 60);

/// Stage A runs, each starting its poll at a different outbound age.
const STAGE_A_RUNS: u32 = 10;
/// The first run's target outbound age; each later run adds `STAGE_A_STEP_MS`, so the last is 18.6 s.
const STAGE_A_FIRST_AGE_MS: u64 = 15_000;
const STAGE_A_STEP_MS: u64 = 400;
/// How far past its target a run's start may be; an age beyond it waits for the next ping instead.
const STAGE_A_TOLERANCE_MS: u64 = 500;
/// How long Stage B polls.
const STAGE_B_SECS: u64 = 300;
/// The broker drops a client silent outbound for longer than this: 1.5 x the 30 s keep-alive.
const BROKER_DEADLINE_MS: u64 = 45_000;
/// The #734 fix makes a ping go out at this much outbound silence.
const PING_INTERVAL_MS: u64 = 20_000;
/// The caller-visible read timeout, `MQTT_READ_TIMEOUT_SECS`.
const READ_TIMEOUT_MS: u64 = 30_000;
/// The pass bar for the largest outbound gap.
const OUTBOUND_GAP_BAR_MS: u64 = 25_000;
/// The settle read after connect ends after this long with no event, or after `DRAIN_CAP` in all.
const QUIET: Duration = Duration::from_secs(3);
const DRAIN_CAP: Duration = Duration::from_secs(20);
/// The client runs on its own thread: the main task's 8 KB stack (`sdkconfig.defaults`) is too
/// small for a `PrinterClient` (`.claude/rules/io-esp-idf.md`). The run future itself is boxed.
const WORKER_STACK: usize = 48 * 1024;

/// MQTT control packet types, from the high nibble of a frame's first byte.
const CONNECT: u8 = 1;
const PUBLISH: u8 = 3;
const PINGREQ: u8 = 12;
const PINGRESP: u8 = 13;

fn packet_name(ty: u8) -> &'static str {
    match ty {
        1 => "CONNECT",
        2 => "CONNACK",
        3 => "PUBLISH",
        4 => "PUBACK",
        8 => "SUBSCRIBE",
        9 => "SUBACK",
        12 => "PINGREQ",
        13 => "PINGRESP",
        14 => "DISCONNECT",
        _ => "other",
    }
}

/// Milliseconds since the probe first asked.
fn now_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Follows MQTT framing over the bytes of one direction, whatever the read or write sizes.
#[derive(Clone, Copy)]
enum Framer {
    Header,
    Length {
        ty: u8,
        value: usize,
        multiplier: usize,
    },
    Payload {
        ty: u8,
        left: usize,
    },
}

impl Framer {
    /// Consumes `bytes` and calls `done` with the type of each frame they complete.
    fn feed(&mut self, mut bytes: &[u8], desyncs: &mut u32, mut done: impl FnMut(u8)) {
        while !bytes.is_empty() {
            *self = match *self {
                Framer::Header => {
                    let ty = bytes[0] >> 4;
                    bytes = &bytes[1..];
                    Framer::Length {
                        ty,
                        value: 0,
                        multiplier: 1,
                    }
                }
                Framer::Length {
                    ty,
                    value,
                    multiplier,
                } => {
                    let b = bytes[0];
                    bytes = &bytes[1..];
                    let value = value + usize::from(b & 127) * multiplier;
                    if b & 128 != 0 {
                        if multiplier >= 128 * 128 * 128 {
                            *desyncs += 1;
                            Framer::Header
                        } else {
                            Framer::Length {
                                ty,
                                value,
                                multiplier: multiplier * 128,
                            }
                        }
                    } else if value == 0 {
                        done(ty);
                        Framer::Header
                    } else {
                        Framer::Payload { ty, left: value }
                    }
                }
                Framer::Payload { ty, left } => {
                    let take = left.min(bytes.len());
                    bytes = &bytes[take..];
                    if take == left {
                        done(ty);
                        Framer::Header
                    } else {
                        Framer::Payload {
                            ty,
                            left: left - take,
                        }
                    }
                }
            };
        }
    }
}

/// Per-stage figures the tap collects.
#[derive(Clone, Default)]
struct Stats {
    max_out_gap_ms: u64,
    max_in_gap_ms: u64,
    /// The outbound gap before each PINGREQ.
    ping_gaps_ms: Vec<u64>,
    /// How long each PINGRESP took after its PINGREQ.
    pong_delays_ms: Vec<u64>,
    in_publishes: u32,
}

/// What the tap knows about the current MQTT connection.
struct TapState {
    out: Framer,
    inb: Framer,
    last_out_ms: Option<u64>,
    last_in_ms: Option<u64>,
    last_ping_ms: Option<u64>,
    desyncs: u32,
    stats: Stats,
}

static TAP: Mutex<TapState> = Mutex::new(TapState {
    out: Framer::Header,
    inb: Framer::Header,
    last_out_ms: None,
    last_in_ms: None,
    last_ping_ms: None,
    desyncs: 0,
    stats: Stats {
        max_out_gap_ms: 0,
        max_in_gap_ms: 0,
        ping_gaps_ms: Vec::new(),
        pong_delays_ms: Vec::new(),
        in_publishes: 0,
    },
});

fn tap() -> std::sync::MutexGuard<'static, TapState> {
    TAP.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl TapState {
    fn outbound(&mut self, bytes: &[u8]) {
        let mut framer = self.out;
        let mut done = Vec::new();
        framer.feed(bytes, &mut self.desyncs, |ty| done.push(ty));
        self.out = framer;
        for ty in done {
            let now = now_ms();
            let gap = self.last_out_ms.map(|last| now - last);
            if let Some(gap) = gap {
                self.stats.max_out_gap_ms = self.stats.max_out_gap_ms.max(gap);
            }
            if ty == PINGREQ {
                self.last_ping_ms = Some(now);
                if let Some(gap) = gap {
                    self.stats.ping_gaps_ms.push(gap);
                }
            }
            if ty != PUBLISH || gap.is_none_or(|g| g >= 1000) {
                log::info!(
                    "tap: {} out at +{now} ms, {} after the previous outbound frame",
                    packet_name(ty),
                    gap.map_or(String::from("first"), |g| format!("{g} ms"))
                );
            }
            self.last_out_ms = Some(now);
        }
    }

    fn inbound(&mut self, bytes: &[u8]) {
        let mut framer = self.inb;
        let mut done = Vec::new();
        framer.feed(bytes, &mut self.desyncs, |ty| done.push(ty));
        self.inb = framer;
        for ty in done {
            let now = now_ms();
            if let Some(last) = self.last_in_ms {
                self.stats.max_in_gap_ms = self.stats.max_in_gap_ms.max(now - last);
            }
            self.last_in_ms = Some(now);
            match ty {
                PUBLISH => self.stats.in_publishes += 1,
                PINGRESP => {
                    let delay = self.last_ping_ms.take().map(|ping| now - ping);
                    if let Some(delay) = delay {
                        self.stats.pong_delays_ms.push(delay);
                    }
                    log::info!(
                        "tap: PINGRESP in at +{now} ms, {} after the PINGREQ",
                        delay.map_or(String::from("no PINGREQ pending"), |d| format!("{d} ms"))
                    );
                }
                CONNECT..=2 | 9 => log::info!("tap: {} in at +{now} ms", packet_name(ty)),
                _ => {}
            }
        }
    }

    /// Starts a stage: clears the figures, keeping the connection's clocks.
    fn begin_stage(&mut self) {
        self.stats = Stats::default();
    }

    /// Ends a stage, counting the gaps still open now.
    fn end_stage(&mut self) -> Stats {
        let now = now_ms();
        let mut stats = core::mem::take(&mut self.stats);
        if let Some(last) = self.last_out_ms {
            stats.max_out_gap_ms = stats.max_out_gap_ms.max(now - last);
        }
        if let Some(last) = self.last_in_ms {
            stats.max_in_gap_ms = stats.max_in_gap_ms.max(now - last);
        }
        stats
    }
}

/// How long ago the last outbound MQTT frame was written, if one has been.
fn outbound_age_ms() -> Option<u64> {
    tap().last_out_ms.map(|last| now_ms() - last)
}

/// The MQTT TLS stream, with every byte read or written passed to `TAP`.
struct Tap<S>(S);

impl<S: embedded_io_async::ErrorType> embedded_io_async::ErrorType for Tap<S> {
    type Error = S::Error;
}

impl<S: embedded_io_async::Read> embedded_io_async::Read for Tap<S> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        let n = self.0.read(buf).await?;
        tap().inbound(&buf[..n]);
        Ok(n)
    }
}

impl<S: embedded_io_async::Write> embedded_io_async::Write for Tap<S> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        let n = self.0.write(buf).await?;
        tap().outbound(&buf[..n]);
        Ok(n)
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        self.0.flush().await
    }
}

/// MQTT TLS handshakes so far; more than one means the session was redialed.
static MQTT_DIALS: Mutex<u32> = Mutex::new(0);

fn dials() -> u32 {
    *MQTT_DIALS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `EspIdfTlsConnector` whose streams are tapped, with every `connect` counted.
struct TappingTls(EspIdfTlsConnector);

type TlsStream = <EspIdfTlsConnector as TlsConnector<EspIdfTcpStream>>::Stream;

impl TlsConnector<EspIdfTcpStream> for TappingTls {
    type Stream = Tap<TlsStream>;

    async fn connect(
        &self,
        host: &str,
        raw: EspIdfTcpStream,
    ) -> Result<Tap<TlsStream>, SocketError> {
        let n = {
            let mut dials = MQTT_DIALS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *dials += 1;
            *dials
        };
        log::info!("MQTT TLS handshake #{n}");
        {
            // A new connection starts a new byte stream; gaps aren't measured across it.
            let mut t = tap();
            t.out = Framer::Header;
            t.inb = Framer::Header;
            t.last_out_ms = None;
            t.last_in_ms = None;
            t.last_ping_ms = None;
        }
        self.0.connect(host, raw).await.map(Tap)
    }

    async fn close(&self, stream: &mut Tap<TlsStream>) -> Result<(), SocketError> {
        self.0.close(&mut stream.0).await
    }

    fn negotiated_version(&self, stream: &Tap<TlsStream>) -> Option<TlsVersion> {
        self.0.negotiated_version(&stream.0)
    }

    fn peer_chain_der(&self, stream: &Tap<TlsStream>) -> Option<Vec<Vec<u8>>> {
        self.0.peer_chain_der(&stream.0)
    }

    fn raw_stream_mut<'s>(
        &self,
        stream: &'s mut Tap<TlsStream>,
    ) -> Option<&'s mut EspIdfTcpStream> {
        self.0.raw_stream_mut(&mut stream.0)
    }
}

/// MQTT only: the FTPS and camera slots keep their dummy defaults.
type Client = PrinterClient<EspIdfTcpStream, TappingTls, EspIdfRawStreamFactory, EspIdfTimer>;

fn heap(label: &str) {
    // SAFETY: plain reads of the allocator's counters.
    let (free, min) = unsafe {
        (
            sys::esp_get_free_heap_size(),
            sys::esp_get_minimum_free_heap_size(),
        )
    };
    log::info!("heap {label}: free {free} B, lowest ever {min} B");
}

/// What the polls of a stage returned.
#[derive(Default)]
struct Polls {
    reports: u32,
    commands: u32,
    unknown: u32,
    /// Elapsed time of each `TimedOut` return.
    timed_out_ms: Vec<u64>,
    /// Every other error, as text.
    errors: Vec<String>,
}

impl Polls {
    fn count(&mut self, event: &TelemetryEvent) {
        match event {
            TelemetryEvent::Report(..) => self.reports += 1,
            TelemetryEvent::Command(..) => self.commands += 1,
            TelemetryEvent::Unknown(_) => self.unknown += 1,
        }
    }

    /// Records a failed poll; `true` for a plain `TimedOut`.
    fn fail(&mut self, e: Error, elapsed_ms: u64) -> bool {
        if matches!(e, Error::Network(SocketError::TimedOut)) {
            log::info!("poll_telemetry: TimedOut after {elapsed_ms} ms");
            self.timed_out_ms.push(elapsed_ms);
            true
        } else {
            log::warn!("poll_telemetry FAILED after {elapsed_ms} ms: {e:?}");
            self.errors.push(format!("{e:?} after {elapsed_ms} ms"));
            false
        }
    }

    fn line(&self) -> String {
        format!(
            "{} reports, {} command outcomes, {} unknown; TimedOut {} {:?} ms; {} other errors {:?}",
            self.reports,
            self.commands,
            self.unknown,
            self.timed_out_ms.len(),
            self.timed_out_ms,
            self.errors.len(),
            self.errors
        )
    }
}

/// Reads telemetry until `QUIET` passes with no event, or `DRAIN_CAP`.
async fn settle(printer: &mut Client, timer: &EspIdfTimer, polls: &mut Polls) {
    let started = Instant::now();
    while started.elapsed() < DRAIN_CAP {
        match select(
            Box::pin(printer.poll_telemetry()),
            Box::pin(timer.sleep(QUIET)),
        )
        .await
        {
            Either::First(Ok(event)) => polls.count(&event),
            Either::First(Err(e)) => {
                polls.fail(e, started.elapsed().as_millis() as u64);
                break;
            }
            Either::Second(_) => break,
        }
    }
}

/// One Stage A run's result.
struct RunA {
    target_ms: u64,
    start_age_ms: u64,
    elapsed_ms: u64,
    outcome: String,
    ping_gaps_ms: Vec<u64>,
    pong_delays_ms: Vec<u64>,
    hit: bool,
}

/// Polls, consuming telemetry and sending nothing of its own, until the outbound age is within `STAGE_A_TOLERANCE_MS` past `target_ms`.
///
/// Below the target the poll is raced against a sleep to the target: no ping can be due
/// before 20 s, so the cancelled poll is never mid-write. Past the window it polls without a
/// race, and the ping it sends at 20 s restarts the age.
async fn wait_for_age(
    printer: &mut Client,
    timer: &EspIdfTimer,
    target_ms: u64,
    polls: &mut Polls,
) -> Result<u64, String> {
    let started = Instant::now();
    loop {
        if started.elapsed() > Duration::from_secs(120) {
            return Err(format!(
                "outbound age never reached {target_ms} ms in 120 s"
            ));
        }
        let Some(age) = outbound_age_ms() else {
            return Err(String::from("no outbound frame recorded"));
        };
        if age >= target_ms && age < target_ms + STAGE_A_TOLERANCE_MS {
            return Ok(age);
        }
        let t0 = now_ms();
        if age < target_ms {
            let wait = Duration::from_millis(target_ms - age);
            match select(
                Box::pin(printer.poll_telemetry()),
                Box::pin(timer.sleep(wait)),
            )
            .await
            {
                Either::First(Ok(event)) => polls.count(&event),
                Either::First(Err(e)) => {
                    polls.fail(e, now_ms() - t0);
                }
                Either::Second(_) => {}
            }
        } else {
            match printer.poll_telemetry().await {
                Ok(event) => polls.count(&event),
                Err(e) => {
                    polls.fail(e, now_ms() - t0);
                }
            }
        }
    }
}

async fn stage_a(
    printer: &mut Client,
    timer: &EspIdfTimer,
    runs: &mut Vec<RunA>,
    polls: &mut Polls,
) -> Result<Stats, String> {
    tap().begin_stage();
    for i in 0..STAGE_A_RUNS {
        let target_ms = STAGE_A_FIRST_AGE_MS + u64::from(i) * STAGE_A_STEP_MS;
        let mut wait_polls = Polls::default();
        let start_age_ms = wait_for_age(printer, timer, target_ms, &mut wait_polls).await?;
        polls.reports += wait_polls.reports;
        polls.commands += wait_polls.commands;
        polls.unknown += wait_polls.unknown;
        polls.errors.append(&mut wait_polls.errors);

        let (gaps_before, pongs_before) = {
            let t = tap();
            (t.stats.ping_gaps_ms.len(), t.stats.pong_delays_ms.len())
        };
        log::info!(
            "Stage A run {}/{STAGE_A_RUNS}: poll starts at outbound age {start_age_ms} ms (target {target_ms} ms)",
            i + 1
        );
        let t0 = now_ms();
        let result = printer.poll_telemetry().await;
        let elapsed_ms = now_ms() - t0;
        let outcome = match result {
            Ok(event) => {
                polls.count(&event);
                let kind = match &event {
                    TelemetryEvent::Report(..) => "report",
                    TelemetryEvent::Command(..) => "command outcome",
                    TelemetryEvent::Unknown(_) => "unknown message",
                };
                format!("{kind} after {elapsed_ms} ms")
            }
            Err(e) => {
                if polls.fail(e.clone(), elapsed_ms) {
                    format!("TimedOut after {elapsed_ms} ms")
                } else {
                    format!("FAILED {e:?} after {elapsed_ms} ms")
                }
            }
        };
        // The ping the poll's own wait sends lands in the stage figures; a PINGRESP read by a
        // later poll is still counted in the stage totals.
        let (ping_gaps_ms, pong_delays_ms) = {
            let t = tap();
            (
                t.stats.ping_gaps_ms[gaps_before..].to_vec(),
                t.stats.pong_delays_ms[pongs_before..].to_vec(),
            )
        };
        let hit = (15_000..=20_000).contains(&start_age_ms)
            && start_age_ms + elapsed_ms.min(READ_TIMEOUT_MS) >= BROKER_DEADLINE_MS;
        log::info!(
            "Stage A run {}: {outcome}; PINGREQ gaps {ping_gaps_ms:?} ms, PINGRESP delays {pong_delays_ms:?} ms; #734 case {}",
            i + 1,
            if hit { "HIT" } else { "not hit" }
        );
        runs.push(RunA {
            target_ms,
            start_age_ms,
            elapsed_ms,
            outcome,
            ping_gaps_ms,
            pong_delays_ms,
            hit,
        });
    }
    Ok(tap().end_stage())
}

async fn stage_b(printer: &mut Client, timer: &EspIdfTimer, polls: &mut Polls) -> Stats {
    tap().begin_stage();
    let started = Instant::now();
    let mut last_progress = 0u64;
    while started.elapsed() < Duration::from_secs(STAGE_B_SECS) {
        let t0 = now_ms();
        match printer.poll_telemetry().await {
            Ok(event) => polls.count(&event),
            Err(e) => {
                if !polls.fail(e, now_ms() - t0) {
                    // Don't spin on a dead link; the next poll redials.
                    let _ = timer.sleep(Duration::from_secs(1)).await;
                }
            }
        }
        let secs = started.elapsed().as_secs();
        if secs >= last_progress + 30 {
            last_progress = secs;
            log::info!(
                "Stage B: {secs} s, {} reports so far, MQTT dials {}",
                polls.reports,
                dials()
            );
        }
    }
    tap().end_stage()
}

/// Polls without a race while the printer is switched off, logging what each poll returns and every ping during it.
///
/// With the printer off nothing comes back: each poll should return `TimedOut` about 30 s after
/// it starts, with a PINGREQ written at about 20 s of outbound silence in the middle of that
/// read, and never a PINGRESP. Ends after `SILENT_TIMEOUTS` timeouts, any other error (the link
/// failing at the TCP level once retransmits give up), or `SILENT_CAP`.
async fn stage_silent(printer: &mut Client, results: &mut Vec<(String, String)>) -> Stats {
    tap().begin_stage();
    // Dashes, not `=`: run-probe.sh ends the run at a line of 40 or more `=`.
    log::warn!("------------ SWITCH THE PRINTER OFF NOW ------------");
    let started = Instant::now();
    let mut reports = 0u32;
    let mut timeouts = 0usize;
    while timeouts < SILENT_TIMEOUTS && started.elapsed() < SILENT_CAP {
        let (gaps_before, pongs_before) = {
            let t = tap();
            (t.stats.ping_gaps_ms.len(), t.stats.pong_delays_ms.len())
        };
        let start_age = outbound_age_ms();
        let t0 = now_ms();
        let result = printer.poll_telemetry().await;
        let elapsed = now_ms() - t0;
        let (pings, pongs) = {
            let t = tap();
            (
                t.stats.ping_gaps_ms[gaps_before..].to_vec(),
                t.stats.pong_delays_ms[pongs_before..].to_vec(),
            )
        };
        match result {
            Ok(_) => reports += 1,
            Err(Error::Network(SocketError::TimedOut)) => {
                timeouts += 1;
                let line = format!(
                    "TimedOut after {elapsed} ms; started at outbound age {start_age:?} ms; PINGREQ gaps during it {pings:?} ms; PINGRESP {pongs:?}"
                );
                log::info!("silent poll {timeouts}: {line}");
                results.push((format!("silent poll {timeouts}"), line));
            }
            Err(e) => {
                let line = format!(
                    "{e:?} after {elapsed} ms; PINGREQ gaps during it {pings:?} ms; PINGRESP {pongs:?}"
                );
                log::warn!("silent stage ended: {line}");
                results.push((String::from("silent stage ended by"), line));
                break;
            }
        }
    }
    results.push((
        String::from("silent stage"),
        format!(
            "{reports} reports before the link went quiet, {timeouts} TimedOut, {} s in all, MQTT dials {}",
            started.elapsed().as_secs(),
            dials()
        ),
    ));
    tap().end_stage()
}

fn stats_line(s: &Stats) -> String {
    let unanswered = s.ping_gaps_ms.len().saturating_sub(s.pong_delays_ms.len());
    format!(
        "largest outbound gap {} ms, largest inbound gap {} ms, {} PINGREQ (gaps {:?} ms), {} PINGRESP (delays {:?} ms), {unanswered} unanswered, {} inbound PUBLISH",
        s.max_out_gap_ms,
        s.max_in_gap_ms,
        s.ping_gaps_ms.len(),
        s.ping_gaps_ms,
        s.pong_delays_ms.len(),
        s.pong_delays_ms,
        s.in_publishes
    )
}

async fn run(access_code: &str, results: &mut Vec<(String, String)>) -> Result<(), String> {
    let timer = EspIdfTimer::new().map_err(|e| format!("timer: {e:?}"))?;
    let client_timer = EspIdfTimer::new().map_err(|e| format!("timer: {e:?}"))?;
    let identity = PrinterIdentity::new(PRINTER_IP, PRINTER_SERIAL, access_code);
    log::info!("model resolved from the serial: {:?}", identity.model);
    let mut printer: Client = PrinterClient::new(
        TappingTls(EspIdfTlsConnector::unverified()),
        EspIdfRawStreamFactory,
        identity,
    )
    .with_timer(client_timer);

    heap("before MQTT connect");
    printer
        .connect_mqtt()
        .await
        .map_err(|e| format!("connect_mqtt: {e:?}"))?;
    printer
        .request_pushall()
        .await
        .map_err(|e| format!("request_pushall: {e:?}"))?;
    let mut settle_polls = Polls::default();
    settle(&mut printer, &timer, &mut settle_polls).await;
    log::info!("after connect: {}", settle_polls.line());

    if SILENT == Some("1") {
        let stats = stage_silent(&mut printer, results).await;
        results.push((String::from("silent stage wire"), stats_line(&stats)));
        return Ok(());
    }

    // Stage A.
    let mut runs = Vec::new();
    let mut polls_a = Polls::default();
    let dials_a = dials();
    let stats_a = stage_a(&mut printer, &timer, &mut runs, &mut polls_a).await;
    for (i, r) in runs.iter().enumerate() {
        results.push((
            format!("A{} target {} ms", i + 1, r.target_ms),
            format!(
                "start age {} ms, {} (elapsed {} ms), PINGREQ gaps {:?} ms, PINGRESP delays {:?} ms, #734 case {}",
                r.start_age_ms,
                r.outcome,
                r.elapsed_ms,
                r.ping_gaps_ms,
                r.pong_delays_ms,
                if r.hit { "HIT" } else { "not hit" }
            ),
        ));
    }
    let stats_a = match stats_a {
        Ok(stats) => stats,
        Err(e) => {
            results.push((String::from("Stage A"), format!("STOPPED: {e}")));
            tap().end_stage()
        }
    };
    let hits = runs.iter().filter(|r| r.hit).count();
    results.push((String::from("Stage A wire"), stats_line(&stats_a)));
    results.push((String::from("Stage A polls"), polls_a.line()));
    results.push((
        String::from("Stage A #734 case"),
        if hits == 0 {
            format!(
                "hit in 0 of {} runs: telemetry never left the link quiet long enough, so this run is WEAKER evidence",
                runs.len()
            )
        } else {
            format!("hit in {hits} of {} runs", runs.len())
        },
    ));
    results.push((
        String::from("Stage A reconnects"),
        format!("{}", dials() - dials_a),
    ));

    // Stage B.
    let mut polls_b = Polls::default();
    let dials_b = dials();
    let stats_b = stage_b(&mut printer, &timer, &mut polls_b).await;
    results.push((
        format!("Stage B wire ({STAGE_B_SECS} s idle)"),
        stats_line(&stats_b),
    ));
    results.push((String::from("Stage B polls"), polls_b.line()));
    results.push((
        String::from("Stage B reconnects"),
        format!("{}", dials() - dials_b),
    ));

    // Verdict inputs.
    let max_out = stats_a.max_out_gap_ms.max(stats_b.max_out_gap_ms);
    let pings = stats_a.ping_gaps_ms.len() + stats_b.ping_gaps_ms.len();
    let pongs = stats_a.pong_delays_ms.len() + stats_b.pong_delays_ms.len();
    let late_pings: Vec<u64> = stats_a
        .ping_gaps_ms
        .iter()
        .chain(&stats_b.ping_gaps_ms)
        .copied()
        .filter(|&g| g > PING_INTERVAL_MS + 2_000)
        .collect();
    let decode_errors = polls_a.errors.len() + polls_b.errors.len();
    let desyncs = tap().desyncs;
    results.push((
        String::from("largest outbound gap"),
        format!(
            "{max_out} ms (bar {OUTBOUND_GAP_BAR_MS} ms, broker deadline {BROKER_DEADLINE_MS} ms): {}",
            if max_out < OUTBOUND_GAP_BAR_MS { "ok" } else { "OVER" }
        ),
    ));
    results.push((
        String::from("PINGREQ / PINGRESP"),
        format!(
            "{pings} / {pongs}; pings sent later than {} ms of silence: {late_pings:?}",
            PING_INTERVAL_MS + 2_000
        ),
    ));
    results.push((
        String::from("MQTT TLS handshakes"),
        format!("{} in all (1 = never reconnected)", dials()),
    ));
    results.push((
        String::from("poll errors other than TimedOut"),
        format!("{decode_errors}; tap framing desyncs {desyncs}"),
    ));
    heap("at the end");
    printer.disconnect_mqtt().await;
    Ok(())
}

fn main() {
    sys::link_patches();

    let logger = esp_idf_svc::log::init_from_esp_idf();
    // `init_from_esp_idf` caps the `log` crate at CONFIG_LOG_MAXIMUM_LEVEL (debug); lift it so
    // the one tag below can pass trace. Every other tag stays at ESP-IDF's default level. Exact
    // tag: ESP-IDF matches a tag whole, not by prefix.
    log::set_max_level(log::LevelFilter::Trace);
    if let Err(e) = logger
        .filter()
        .set_target_level("bambino::mqtt::client", log::LevelFilter::Trace)
    {
        log::warn!("could not raise bambino::mqtt::client to trace: {e:?}");
    }

    log::info!("esp32-hw-probe: ping-bounded MQTT reads on an idle session (#763)");

    let Some(access_code) = ACCESS_CODE else {
        log::error!("STOPPED: set PROBE_ACCESS_CODE in esp32-hw-probe/.env, rebuild and flash.");
        park();
    };

    let peripherals = Peripherals::take().unwrap_or_else(|e| fail_setup("Peripherals", e));
    let sysloop = EspSystemEventLoop::take().unwrap_or_else(|e| fail_setup("event loop", e));
    let nvs_part = EspDefaultNvsPartition::take().unwrap_or_else(|e| fail_setup("NVS", e));
    // Held for the whole run: dropping it tears down Wi-Fi.
    let _wifi = match connect_wifi(peripherals.modem, sysloop, nvs_part) {
        Ok(wifi) => wifi,
        Err(e) => fail_setup("Wi-Fi", e),
    };
    heap("after Wi-Fi");

    let worker = std::thread::Builder::new()
        .stack_size(WORKER_STACK)
        .spawn(move || {
            let mut results = Vec::new();
            if let Err(e) = block_on(Box::pin(run(access_code, &mut results))) {
                log::error!("STOPPED: {e}");
                results.push((String::from("STOPPED"), e));
            }
            results
        });
    let results = match worker.map(|handle| handle.join()) {
        Ok(Ok(results)) => results,
        Ok(Err(_)) => vec![(String::from("worker"), String::from("PANICKED"))],
        Err(e) => vec![(String::from("worker"), format!("could not start: {e}"))],
    };

    log::info!("============ ping-bounded MQTT reads on an idle session (#763) ============");
    for (step, result) in &results {
        log::info!("  {step}: {result}");
    }
    log::info!("============================================================================");
    park();
}

fn connect_wifi(
    modem: esp_idf_svc::hal::modem::Modem<'static>,
    sysloop: EspSystemEventLoop,
    nvs: EspDefaultNvsPartition,
) -> Result<BlockingWifi<EspWifi<'static>>, sys::EspError> {
    let mut wifi = BlockingWifi::wrap(EspWifi::new(modem, sysloop.clone(), Some(nvs))?, sysloop)?;

    wifi.set_configuration(&Configuration::Client(ClientConfiguration {
        ssid: WIFI_SSID.try_into().expect("PROBE_WIFI_SSID too long"),
        password: WIFI_PASS.try_into().expect("PROBE_WIFI_PASS too long"),
        auth_method: AuthMethod::WPA2Personal,
        ..Default::default()
    }))?;

    wifi.start()?;
    wifi.connect()?;
    wifi.wait_netif_up()?;

    let ip = wifi.wifi().sta_netif().get_ip_info()?;
    // SSID deliberately not logged: the run transcript gets pasted into an issue.
    log::info!("Wi-Fi associated, got IP {:?}", ip.ip);

    Ok(wifi)
}

fn fail_setup(what: &str, e: sys::EspError) -> ! {
    log::error!("FAIL setup: {what}: {e:?}");
    park();
}

/// ESP-IDF `main` is not meant to return; park so the monitor keeps the transcript on screen.
fn park() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}
