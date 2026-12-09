//! Current investigation: a dial cancelled inside the socket pool's RST flush recovers its slot (GitHub issue #762).
//!
//! #729 made `EmbassySocketPool::send_rst` and `drain` hold the socket they take out of its slot in
//! a `TakenSocket` guard. If the dial running them is dropped at an await, the guard puts the
//! socket back, so `TcpSocket::drop` (which removes the socket from the stack) never runs. After
//! a cancelled `send_rst` the slot is `Aborting` again, so the next settle pass calls `abort()`
//! again and flushes the RST before the slot is leased. The host test
//! `dial_cancelled_inside_rst_flush_returns_its_socket` shows the bookkeeping; this probe runs it
//! on a real embassy-net stack against a printer.
//!
//! | Stage | What it does | Passes when |
//! |---|---|---|
//! | R, cancel in the RST flush (`R_ITERATIONS` times) | dial 8883, mark the stream `abort_on_drop`, drop it; dial again raced against a future that is already ready, so the dial is dropped after its first poll; dial a third time under `DIAL_BOUND`, then drop that stream normally | every third dial succeeds with no wait in `lease`, its stream closes with a FIN, the cancel landed in the RST flush, and the heap is stable |
//! | 1, FIN check (one round) | one zero-byte drop on 990 on a fresh connection, then every port checked at each of `CHECKPOINTS` after it | every port accepts at every check |
//! | H, real flows | `PrinterClient`: MQTT connect + a telemetry report; FTPS connect + list `/`, `H_FTPS_CONNECTS` times; `connect_all`; then `H_DROPS` times a dropped live MQTT client followed by a fresh one | every step succeeds |
//!
//! All ports are checked after each stage. If one stops accepting connections, the probe says
//! so, rechecks it with no time limit, and runs nothing further.
//!
//! **Where the cancel lands.** Dropping the `abort_on_drop` stream marks its slot `Aborting` and
//! wakes the pool task, but that task can't run until this one yields. The second dial's first
//! poll therefore runs `lease`'s settle pass, which reaches `send_rst`: `abort()`, then a
//! `flush()` that stays pending until the network task has sent the RST. The race drops the dial
//! there. The probe confirms it from the pool's own trace lines, which `ProbeLogger` counts: no
//! `aborted with an RST` line between the drop and the cancel means the cancel landed before the
//! RST was confirmed, which is inside the flush. If the RST were confirmed on the first poll the
//! cancel would land later, in the dial's connect; the summary reports that as a finding, not a
//! pass.
//!
//! **How long each closing connection took** comes from bambino's `trace` log for
//! `bambino::io::embassy`: `embassy socket N closed M ms after its stream was dropped` (a FIN
//! close), `leased after N ms` (a dial that waited for a closing socket), `aborted with an RST`,
//! and a `warn` if a FIN close needed an RST. `ProbeLogger` prints every line and counts those.
//!
//! **Control build** (`--features control`): stage 1 only, with the drop done the way
//! embassy-net's `TcpClient` does it (`close()`, then the socket removed before the FIN is sent).
//!
//! **Running it.** Start with nothing else connected to the printer's FTPS service or camera:
//!
//! ```sh
//! cd embassy-hw-probe && ./run-probe.sh 762-test1.log
//! ```
//!
//! The probe writes nothing to the printer's card.
//!
//! Prior investigations are recoverable via `git log -- embassy-hw-probe/src/main.rs`; the full
//! socket teardown check is commit `a079eaf` (README, "Re-running the socket teardown check").

#![no_std]
#![no_main]
// The control build runs only stage 1, so the other stages' helpers go unused there.
#![cfg_attr(feature = "control", allow(dead_code, unused_imports, unused_macros))]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

use bambino::PrinterIdentity;
use bambino::client::{PrinterClient, TelemetryEvent};
use bambino::ftps::CurrentDateTime;
use bambino::io::RawStreamFactory;
use bambino::io::embassy::{
    EmbassyRawStreamFactory, EmbassySocketBuffers, EmbassySocketPool, EmbassyTcpStream,
    EmbassyTimer, EmbassyTlsConnector,
};

use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_net::tcp::TcpSocket;
use embassy_net::{Runner, Stack, StackResources};
use embassy_time::{Duration, Instant, Timer};

use esp_hal::clock::CpuClock;
use esp_hal::interrupt::software::SoftwareInterruptControl;
use esp_hal::ram;
use esp_hal::rng::{Rng, Trng, TrngSource};
use esp_hal::timer::timg::{MwdtStage, TimerGroup, Wdt};

use esp_radio::wifi::sta::StationConfig;
use esp_radio::wifi::{Config as WifiConfig, ControllerConfig, Interface, WifiController};

use static_cell::StaticCell;

// Linked for their side effects only: `esp-backtrace` supplies the `#[panic_handler]` (and
// prints a symbolized backtrace through `esp-println`), `esp-alloc` the global allocator the
// `heap_allocator!` invocations below fill in.
use esp_alloc as _;
use esp_backtrace as _;
// Provides `memchr` for MbedTLS's X.509 code; nothing in this file calls it.
use tinyrlibc as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// Compiled in from `.env` by `build.rs` — never committed. See `.env.example`.
const WIFI_SSID: &str = env!("PROBE_WIFI_SSID");
const WIFI_PASS: &str = env!("PROBE_WIFI_PASS");
const PRINTER_IP: &str = env!("PROBE_PRINTER_IP");
const PRINTER_SERIAL: &str = env!("PROBE_SERIAL");
const ACCESS_CODE: &str = env!("PROBE_ACCESS_CODE");

const MQTT_PORT: u16 = 8883;
const FTPS_PORT: u16 = 990;
const CAMERA_PORT: u16 = 6000;

const TX_SZ: usize = 2048;
const RX_SZ: usize = 2048;
/// The pool's sockets: stage H's `connect_all` holds MQTT plus an FTPS control and data channel.
const POOL_N: usize = 4;

/// Stage R: iterations. Twenty reuse every one of the `POOL_N` slots several times.
const R_ITERATIONS: usize = 20;
/// Stage R: the port dialed. The broker shrugs off a connection reset before any byte; the
/// FTPS port is left to stage 1, which checks its own closes.
const R_PORT: u16 = MQTT_PORT;
/// Stage R: how long to wait for the third dial's stream to report its FIN close.
const R_CLOSE_WAIT: Duration = Duration::from_secs(5);
/// Stage R: a dial that waited longer than this in `lease` counts as a stall.
const R_LEASE_STALL_MS: u32 = 100;

/// Stage 1: when the ports are checked, in seconds after the drop.
const CHECKPOINTS: [u64; 6] = [3, 30, 60, 120, 150, 180];
/// Stage 1: dial bound for the drop.
const REPLAY_DIAL_BOUND: Duration = Duration::from_secs(60);

/// Stage H: FTPS connects, telemetry events read looking for a report, live MQTT clients
/// dropped.
const H_FTPS_CONNECTS: usize = 4;
const H_EVENTS: usize = 10;
const H_DROPS: usize = 3;

/// The connect timeout a dial must finish well within.
const DIAL_BOUND: Duration = Duration::from_secs(10);
/// Bound on one bambino call. Its own timeouts are shorter or equal, so this only catches a hang.
const CALL_BOUND: Duration = Duration::from_secs(60);
/// Bound on one port check's dial.
const PREFLIGHT_BOUND: Duration = Duration::from_secs(10);
/// Bound on waiting for a port check's FIN to be acked.
const TEARDOWN_BOUND: Duration = Duration::from_secs(5);

/// Watch: recheck interval while a port is down, fast at first, then slow for the long tail.
const WATCH_FAST: Duration = Duration::from_secs(60);
const WATCH_FAST_FOR: Duration = Duration::from_secs(15 * 60);
const WATCH_SLOW: Duration = Duration::from_secs(5 * 60);
/// Longest single step between watchdog feeds with margin; sleeps are fed in `FEED_STEP` chunks.
const WATCHDOG_SECS: u64 = 180;
const FEED_STEP: Duration = Duration::from_secs(60);

macro_rules! mk_static {
    ($t:ty, $val:expr) => {{
        static STATIC_CELL: StaticCell<$t> = StaticCell::new();
        STATIC_CELL.uninit().write($val)
    }};
}

/// Called by `esp-backtrace` (feature `custom-halt`) after it has printed a panic. This probe
/// keeps no state across resets, so resetting just reruns it from the start.
#[unsafe(no_mangle)]
fn custom_halt() -> ! {
    esp_hal::system::software_reset()
}

/// The chip TRNG, presented as the `CryptoRng` that `mbedtls_rs::Tls::new` demands.
///
/// esp-hal's `Trng` already implements rand_core 0.10's `TryRng`, so this wrapper exists only
/// to assert `TryCryptoRng`, the marker that promises the stream is fit for key material.
struct HwRng(Trng);

impl rand_core::TryRng for HwRng {
    type Error = core::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        Ok(self.0.random())
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        Ok((self.0.random() as u64) << 32 | self.0.random() as u64)
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        self.0.read(dst);
        Ok(())
    }
}

// Safety of this marker is the hardware's: entropy comes from the chip's true RNG with the
// radio active, not from a PRNG seeded at boot.
impl rand_core::TryCryptoRng for HwRng {}

// ---------------------------------------------------------------------------------------------
// Logger: prints like `ESP_LOG = "info,bambino=debug,bambino::io::embassy=trace"` did, and counts
// the pool's trace lines so the probe can read what the pool did without an inspection API.

/// `embassy socket N aborted with an RST`: an RST flushed by a settle pass.
static RST_SENT: AtomicU32 = AtomicU32::new(0);
/// `RST not confirmed sent within`: a flush that ran out its bound.
static RST_UNCONFIRMED: AtomicU32 = AtomicU32::new(0);
/// `closed N ms after its stream was dropped`: a FIN close settled.
static FIN_CLOSED: AtomicU32 = AtomicU32::new(0);
/// The N of the last FIN close.
static LAST_CLOSE_MS: AtomicU32 = AtomicU32::new(0);
/// `still ... sending RST`: a FIN close that needed an RST after all.
static FIN_RESET: AtomicU32 = AtomicU32::new(0);
/// `leased after N ms`: a dial that took a socket.
static LEASES: AtomicU32 = AtomicU32::new(0);
/// The N of the last lease.
static LAST_LEASE_MS: AtomicU32 = AtomicU32::new(0);

struct ProbeLogger;

static LOGGER: ProbeLogger = ProbeLogger;

/// The number after `marker` in `msg`.
fn number_after(msg: &str, marker: &str) -> Option<u32> {
    let rest = &msg[msg.find(marker)? + marker.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

impl log::Log for ProbeLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        let target = metadata.target();
        let max = if target.starts_with("bambino::io::embassy") {
            log::Level::Trace
        } else if target.starts_with("bambino") {
            log::Level::Debug
        } else {
            log::Level::Info
        };
        metadata.level() <= max
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let msg = alloc::format!("{}", record.args());
        if record.target().starts_with("bambino::io::embassy") {
            if msg.contains("aborted with an RST") {
                RST_SENT.fetch_add(1, Ordering::Relaxed);
            } else if msg.contains("RST not confirmed sent") {
                RST_UNCONFIRMED.fetch_add(1, Ordering::Relaxed);
            } else if msg.contains("after its stream was dropped; sending RST") {
                FIN_RESET.fetch_add(1, Ordering::Relaxed);
            } else if let Some(ms) = number_after(&msg, " closed ") {
                LAST_CLOSE_MS.store(ms, Ordering::Relaxed);
                FIN_CLOSED.fetch_add(1, Ordering::Relaxed);
            } else if let Some(ms) = number_after(&msg, "leased after ") {
                LAST_LEASE_MS.store(ms, Ordering::Relaxed);
                LEASES.fetch_add(1, Ordering::Relaxed);
            }
        }
        esp_println::println!("{} - {}", record.level(), msg);
    }

    fn flush(&self) {}
}

fn count(counter: &AtomicU32) -> u32 {
    counter.load(Ordering::Relaxed)
}

type Watchdog = Wdt<esp_hal::peripherals::TIMG1<'static>>;
type Tls = EmbassyTlsConnector<'static>;

/// What the probe needs for every step.
struct Ctx {
    stack: Stack<'static>,
    factory: EmbassyRawStreamFactory,
    tls: &'static mbedtls_rs::Tls<'static>,
    rx: &'static mut [u8; RX_SZ],
    tx: &'static mut [u8; TX_SZ],
    wdt: Watchdog,
}

impl Ctx {
    fn connector(&self) -> Tls {
        EmbassyTlsConnector::unverified(self.tls.reference())
    }
}

/// A `PrinterClient` with MQTT and FTPS both dialing through the pool.
macro_rules! printer {
    ($ctx:expr) => {
        PrinterClient::new($ctx.connector(), $ctx.factory, identity())
            .with_timer(EmbassyTimer)
            .with_ftps($ctx.connector(), $ctx.factory, EmbassyTimer)
    };
}

fn identity() -> PrinterIdentity {
    PrinterIdentity::new(PRINTER_IP, PRINTER_SERIAL, ACCESS_CODE)
}

fn printer_addr(port: u16) -> core::net::SocketAddrV4 {
    let ip: core::net::Ipv4Addr = PRINTER_IP
        .parse()
        .expect("PROBE_PRINTER_IP is an IPv4 address");
    core::net::SocketAddrV4::new(ip, port)
}

/// Board uptime, for lining log lines up with checks made from a computer.
fn uptime() -> String {
    let s = Instant::now().as_secs();
    alloc::format!("[up {}h{:02}m{:02}s]", s / 3600, s / 60 % 60, s % 60)
}

fn minutes(d: Duration) -> String {
    let s = d.as_secs();
    alloc::format!("{}m{:02}s", s / 60, s % 60)
}

fn heap() -> String {
    alloc::format!("heap free {} B", esp_alloc::HEAP.free())
}

/// Sleeps `d`, feeding the watchdog every `FEED_STEP`.
async fn sleep_fed(d: Duration, wdt: &mut Watchdog) {
    let until = Instant::now() + d;
    loop {
        wdt.feed();
        let now = Instant::now();
        if now >= until {
            return;
        }
        Timer::after((until - now).min(FEED_STEP)).await;
    }
}

/// Runs one bambino call under `CALL_BOUND`, logging how long it took.
async fn call<T>(
    label: &str,
    fut: impl core::future::Future<Output = Result<T, bambino::Error>>,
) -> Result<T, String> {
    let started = Instant::now();
    let result = match embassy_time::with_timeout(CALL_BOUND, fut).await {
        Err(_) => Err(alloc::format!(
            "{label}: no result in {}s",
            CALL_BOUND.as_secs()
        )),
        Ok(Err(e)) => Err(alloc::format!("{label}: {e:?}")),
        Ok(Ok(v)) => Ok(v),
    };
    match &result {
        Ok(_) => log::info!("    {label}: ok, {} ms", started.elapsed().as_millis()),
        Err(e) => log::warn!("    {e}"),
    }
    result
}

/// Runs one infallible bambino call under `CALL_BOUND`.
async fn call_unit(label: &str, fut: impl core::future::Future<Output = ()>) -> Result<(), String> {
    call(label, async {
        fut.await;
        Ok(())
    })
    .await
}

/// Dials `port` through the pool under `bound`; `Err` says why it failed.
async fn dial(ctx: &Ctx, port: u16, bound: Duration) -> Result<EmbassyTcpStream, String> {
    let started = Instant::now();
    match embassy_time::with_timeout(bound, ctx.factory.dial(PRINTER_IP, port)).await {
        Err(_) => Err(alloc::format!(":{port} dial >{}s", bound.as_secs())),
        Ok(Err(e)) => Err(alloc::format!(":{port} dial failed {e:?}")),
        Ok(Ok(stream)) => {
            log::info!("    :{port} dial {} ms", started.elapsed().as_millis());
            Ok(stream)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Port checks

/// Checks that each port accepts a TCP connection, closing each one cleanly. Returns the ports
/// that did not. Uses the probe's own socket, not the pool.
async fn preflight(ctx: &mut Ctx) -> Vec<u16> {
    let mut unreachable = Vec::new();
    for port in [MQTT_PORT, FTPS_PORT, CAMERA_PORT] {
        ctx.wdt.feed();
        let mut socket = TcpSocket::new(ctx.stack, &mut ctx.rx[..], &mut ctx.tx[..]);
        match embassy_time::with_timeout(PREFLIGHT_BOUND, socket.connect(printer_addr(port))).await
        {
            Ok(Ok(())) => {
                socket.close();
                let _ = embassy_time::with_timeout(TEARDOWN_BOUND, socket.flush()).await;
            }
            Ok(Err(e)) => {
                log::warn!("    {port} refused: {e:?}");
                unreachable.push(port);
            }
            Err(_) => {
                log::warn!("    {port} did not answer within {PREFLIGHT_BOUND:?}");
                unreachable.push(port);
            }
        }
    }
    unreachable
}

/// Rechecks every port until all answer again, with no time limit. Returns how long they were
/// down, counted from `since`.
async fn watch(ctx: &mut Ctx, since: Instant) -> Duration {
    log::warn!(
        "{} WATCH: a port is not answering; rechecking every {}s for {} min, then every {} min, \
         with no limit",
        uptime(),
        WATCH_FAST.as_secs(),
        WATCH_FAST_FOR.as_secs() / 60,
        WATCH_SLOW.as_secs() / 60
    );
    loop {
        let wait = if since.elapsed() < WATCH_FAST_FOR {
            WATCH_FAST
        } else {
            WATCH_SLOW
        };
        sleep_fed(wait, &mut ctx.wdt).await;
        let unreachable = preflight(ctx).await;
        let down = since.elapsed();
        if unreachable.is_empty() {
            log::warn!(
                "{} WATCH: all ports answering again, {} after they went down",
                uptime(),
                minutes(down)
            );
            return down;
        }
        log::warn!(
            "{} WATCH: still down {unreachable:?}, {}",
            uptime(),
            minutes(down)
        );
    }
}

/// Checks all ports after a stage. If any is down, logs it, watches it, and returns `false`.
async fn check_ports(ctx: &mut Ctx, after: &str) -> bool {
    let checked = Instant::now();
    let unreachable = preflight(ctx).await;
    log::info!(
        "{}   after {after}: ports down {unreachable:?}; {}",
        uptime(),
        heap()
    );
    if unreachable.is_empty() {
        return true;
    }
    log::error!(
        "{} STOPPED after {after}: ports down {unreachable:?}",
        uptime()
    );
    watch(ctx, checked).await;
    false
}

// ---------------------------------------------------------------------------------------------
// Stage R: a dial cancelled inside the RST flush

/// Where one iteration's second dial ended.
enum Cancel {
    /// Dropped before any RST was confirmed: inside `send_rst`'s flush.
    InFlush,
    /// Dropped after the RST was confirmed on its first poll: later, in the dial itself.
    AfterRst,
    /// The dial finished on its first poll, so nothing was cancelled.
    NotCancelled,
    /// The dial failed on its first poll.
    Failed(String),
}

/// One stage R iteration's figures.
struct RunR {
    cancel: Cancel,
    /// RSTs confirmed by the end of the third dial, counted from the drop.
    rsts: u32,
    third_dial: Result<u64, String>,
    /// The third dial's wait in `lease`, if it logged one.
    lease_ms: Option<u32>,
    /// The third stream's close: `Ok(ms)` for a FIN close, `Err` otherwise.
    close: Result<u32, String>,
    heap_free: usize,
}

async fn stage_r_once(ctx: &mut Ctx) -> Result<RunR, String> {
    // 1. A connection marked for an RST, dropped: its slot is now `Aborting`.
    let mut first = dial(ctx, R_PORT, DIAL_BOUND).await?;
    ctx.factory.abort_on_drop(&mut first);
    let rst_before = count(&RST_SENT);
    drop(first);

    // 2. The next dial, dropped after its first poll. Nothing has yielded since the drop, so the
    //    pool task hasn't run: this poll's settle pass is the one that reaches `send_rst`.
    let raced = select(
        ctx.factory.dial(PRINTER_IP, R_PORT),
        core::future::ready(()),
    )
    .await;
    let rst_at_cancel = count(&RST_SENT) - rst_before;
    let cancel = match raced {
        Either::First(Ok(stream)) => {
            drop(stream);
            Cancel::NotCancelled
        }
        Either::First(Err(e)) => Cancel::Failed(alloc::format!("{e:?}")),
        Either::Second(()) if rst_at_cancel == 0 => Cancel::InFlush,
        Either::Second(()) => Cancel::AfterRst,
    };
    log::info!(
        "    second dial: {}; RSTs confirmed by then: {rst_at_cancel}",
        match &cancel {
            Cancel::InFlush =>
                String::from("cancelled before the RST was confirmed (in the flush)"),
            Cancel::AfterRst => String::from("cancelled AFTER the RST was confirmed"),
            Cancel::NotCancelled => String::from("COMPLETED on its first poll"),
            Cancel::Failed(e) => alloc::format!("FAILED on its first poll: {e}"),
        }
    );

    // 3. A third dial under the connect timeout; then a normal drop, which must close with a FIN.
    let leases_before = count(&LEASES);
    let started = Instant::now();
    let third = dial(ctx, R_PORT, DIAL_BOUND).await;
    let third_dial = third
        .as_ref()
        .map(|_| started.elapsed().as_millis())
        .map_err(Clone::clone);
    let lease_ms = (count(&LEASES) != leases_before).then(|| count(&LAST_LEASE_MS));
    let rsts = count(&RST_SENT) - rst_before;
    let close = match third {
        Ok(stream) => {
            let closes_before = count(&FIN_CLOSED);
            let resets_before = count(&FIN_RESET);
            drop(stream);
            let waited = Instant::now();
            loop {
                if count(&FIN_CLOSED) != closes_before {
                    break Ok(count(&LAST_CLOSE_MS));
                }
                if count(&FIN_RESET) != resets_before {
                    break Err(String::from("needed an RST"));
                }
                if waited.elapsed() > R_CLOSE_WAIT {
                    break Err(alloc::format!(
                        "no close logged in {} s",
                        R_CLOSE_WAIT.as_secs()
                    ));
                }
                Timer::after_millis(10).await;
            }
        }
        Err(_) => Err(String::from("no stream")),
    };
    Ok(RunR {
        cancel,
        rsts,
        third_dial,
        lease_ms,
        close,
        heap_free: esp_alloc::HEAP.free(),
    })
}

async fn stage_r(ctx: &mut Ctx) -> Result<String, String> {
    let unconfirmed_before = count(&RST_UNCONFIRMED);
    let heap_start = esp_alloc::HEAP.free();
    let mut runs: Vec<RunR> = Vec::new();
    for n in 1..=R_ITERATIONS {
        ctx.wdt.feed();
        log::info!("{}   R {n}/{R_ITERATIONS}", uptime());
        let run = stage_r_once(ctx).await?;
        log::info!(
            "    R {n}: third dial {:?} ms, lease wait {:?} ms, RSTs {} , close {:?}, {}",
            run.third_dial,
            run.lease_ms,
            run.rsts,
            run.close,
            heap()
        );
        runs.push(run);
    }
    let in_flush = runs
        .iter()
        .filter(|r| matches!(r.cancel, Cancel::InFlush))
        .count();
    let after_rst = runs
        .iter()
        .filter(|r| matches!(r.cancel, Cancel::AfterRst))
        .count();
    let not_cancelled = runs
        .iter()
        .filter(|r| matches!(r.cancel, Cancel::NotCancelled))
        .count();
    let failed: Vec<&String> = runs
        .iter()
        .filter_map(|r| match &r.cancel {
            Cancel::Failed(e) => Some(e),
            _ => None,
        })
        .collect();
    let dials_ok = runs.iter().filter(|r| r.third_dial.is_ok()).count();
    let slowest_dial = runs
        .iter()
        .filter_map(|r| r.third_dial.as_ref().ok().copied())
        .max();
    let lease_waits: Vec<u32> = runs.iter().filter_map(|r| r.lease_ms).collect();
    let stalls = lease_waits
        .iter()
        .filter(|&&ms| ms > R_LEASE_STALL_MS)
        .count();
    let reflushed = runs.iter().filter(|r| r.rsts >= 1).count();
    let fins = runs.iter().filter(|r| r.close.is_ok()).count();
    let slowest_close = runs
        .iter()
        .filter_map(|r| r.close.as_ref().ok().copied())
        .max();
    let heap_min = runs.iter().map(|r| r.heap_free).min().unwrap_or(heap_start);
    let heap_max = runs.iter().map(|r| r.heap_free).max().unwrap_or(heap_start);
    Ok(alloc::format!(
        "cancel landed in the RST flush {in_flush}/{R_ITERATIONS}, after the RST {after_rst}, \
         not cancelled {not_cancelled}, failed {failed:?}; third dial ok {dials_ok}/{R_ITERATIONS} \
         (slowest {slowest_dial:?} ms, bound {} ms), lease waits {lease_waits:?} ms ({stalls} over \
         {R_LEASE_STALL_MS} ms); the RST flushed by the third dial in {reflushed}/{R_ITERATIONS}; \
         FIN closes {fins}/{R_ITERATIONS} (slowest {slowest_close:?} ms); RSTs not confirmed in \
         their bound {}; heap free {heap_start} B at start, {heap_min}..{heap_max} B after each \
         iteration",
        DIAL_BOUND.as_millis(),
        count(&RST_UNCONFIRMED) - unconfirmed_before,
    ))
}

// ---------------------------------------------------------------------------------------------
// Stage 1: a zero-byte drop on 990

/// Dials 990 and drops the connection without sending a byte: what bambino does when FTPS's
/// `Session::new` fails. Returns whether the dial completed.
#[cfg(not(feature = "control"))]
async fn drop_raw(ctx: &mut Ctx) -> bool {
    match dial(ctx, FTPS_PORT, REPLAY_DIAL_BOUND).await {
        Ok(stream) => {
            drop(stream);
            true
        }
        Err(e) => {
            log::warn!("    {e}");
            false
        }
    }
}

/// The control: dials 990 on the probe's own socket and ends it the way embassy-net's
/// `TcpClient` does, `close()` and then the socket removed from the stack before the FIN is
/// sent. Returns whether the dial completed.
#[cfg(feature = "control")]
async fn drop_raw(ctx: &mut Ctx) -> bool {
    let mut socket = TcpSocket::new(ctx.stack, &mut ctx.rx[..], &mut ctx.tx[..]);
    match embassy_time::with_timeout(REPLAY_DIAL_BOUND, socket.connect(printer_addr(FTPS_PORT)))
        .await
    {
        Ok(Ok(())) => {
            socket.close();
            drop(socket);
            true
        }
        Ok(Err(e)) => {
            log::warn!("    990 control dial failed {e:?}");
            false
        }
        Err(_) => {
            log::warn!("    990 control dial >{}s", REPLAY_DIAL_BOUND.as_secs());
            false
        }
    }
}

/// How stage 1 ended.
enum Outcome {
    /// Every port accepted connections at every check.
    Survived,
    /// The drop's own dial did not complete: 990 was not accepting before this round.
    AlreadyDown,
    /// A port stopped accepting at the check `at`, and accepted again after `down`.
    Died { at: String, down: Duration },
}

impl Outcome {
    fn describe(&self) -> String {
        match self {
            Outcome::Survived => String::from("every port kept accepting"),
            Outcome::AlreadyDown => {
                String::from("990 was not accepting before the drop (dial did not complete)")
            }
            Outcome::Died { at, down } => alloc::format!(
                "A PORT STOPPED ACCEPTING ({at}), accepting again {} later",
                minutes(*down)
            ),
        }
    }
}

/// Stage 1: one zero-byte drop, then a port check at each of `CHECKPOINTS`.
async fn single_round(ctx: &mut Ctx) -> Outcome {
    let dropped = Instant::now();
    ctx.wdt.feed();
    let closes_before = count(&FIN_CLOSED);
    if !drop_raw(ctx).await {
        watch(ctx, dropped).await;
        return Outcome::AlreadyDown;
    }
    log::info!("{}   dropped one zero-byte connection to 990", uptime());
    for cp in CHECKPOINTS {
        let until = dropped + Duration::from_secs(cp);
        sleep_fed(
            until.saturating_duration_since(Instant::now()),
            &mut ctx.wdt,
        )
        .await;
        let unreachable = preflight(ctx).await;
        log::info!(
            "{}   +{cp}s after the drop: ports down {unreachable:?}; FIN closes logged since the drop {}",
            uptime(),
            count(&FIN_CLOSED) - closes_before
        );
        if !unreachable.is_empty() {
            let down = watch(ctx, dropped).await;
            return Outcome::Died {
                at: alloc::format!("first seen at the +{cp}s check"),
                down,
            };
        }
    }
    Outcome::Survived
}

// ---------------------------------------------------------------------------------------------
// Stage H: real `PrinterClient` flows

fn listing_time() -> CurrentDateTime {
    CurrentDateTime {
        year: 2026,
        month: 12,
        day: 9,
        hour: 12,
        minute: 0,
    }
}

#[cfg(not(feature = "control"))]
async fn stage_h(ctx: &mut Ctx) -> Result<String, String> {
    // MQTT, then FTPS, one at a time: MQTT + FTPS control + FTPS data is three TLS sessions,
    // more than a C6's heap holds (see the root `Cargo.toml`).
    ctx.wdt.feed();
    let mut p = printer!(ctx);
    call("connect_mqtt", p.connect_mqtt()).await?;
    let mut report = false;
    for n in 1..=H_EVENTS {
        ctx.wdt.feed();
        if let TelemetryEvent::Report(..) =
            call(&alloc::format!("telemetry event {n}"), p.poll_telemetry()).await?
        {
            report = true;
            break;
        }
    }
    call_unit("disconnect_mqtt", p.disconnect_mqtt()).await?;
    drop(p);
    let mut entries = 0;
    for n in 1..=H_FTPS_CONNECTS {
        ctx.wdt.feed();
        let mut p = printer!(ctx);
        {
            let ftps = call(&alloc::format!("FTPS connect {n}"), p.ftps()).await?;
            entries = call(
                &alloc::format!("list / {n}"),
                ftps.list_directory("/", listing_time()),
            )
            .await?
            .len();
        }
        call_unit(&alloc::format!("disconnect_ftps {n}"), p.disconnect_ftps()).await?;
    }

    ctx.wdt.feed();
    let mut p = printer!(ctx);
    let started = Instant::now();
    let outcome = embassy_time::with_timeout(CALL_BOUND, p.connect_all())
        .await
        .map_err(|_| String::from("connect_all: no result"))?;
    log::info!(
        "    connect_all: {} ms, mqtt {:?}, ftps {:?}, camera {:?}",
        started.elapsed().as_millis(),
        outcome.mqtt,
        outcome.ftps,
        outcome.camera
    );
    let all_ok = matches!(outcome.mqtt, Some(Ok(()))) && matches!(outcome.ftps, Some(Ok(())));
    let _ = call_unit("disconnect_ftps", p.disconnect_ftps()).await;
    let _ = call_unit("disconnect_mqtt", p.disconnect_mqtt()).await;
    drop(p);

    let mut reconnects: Vec<u64> = Vec::new();
    for n in 1..=H_DROPS {
        ctx.wdt.feed();
        let mut p = printer!(ctx);
        call(&alloc::format!("drop {n}: connect_mqtt"), p.connect_mqtt()).await?;
        call(&alloc::format!("drop {n}: telemetry"), p.poll_telemetry()).await?;
        log::info!("    drop {n}: dropping the live client without disconnecting");
        drop(p);
        let mut p = printer!(ctx);
        let started = Instant::now();
        call(&alloc::format!("drop {n}: reconnect"), p.connect_mqtt()).await?;
        reconnects.push(started.elapsed().as_millis());
        call(
            &alloc::format!("drop {n}: telemetry after reconnect"),
            p.poll_telemetry(),
        )
        .await?;
        let _ = call_unit("disconnect_mqtt", p.disconnect_mqtt()).await;
    }

    Ok(alloc::format!(
        "MQTT ok, telemetry report {}; {H_FTPS_CONNECTS} FTPS connects ok, `/` has {entries} \
         entries; connect_all {}; reconnect after a dropped live client {reconnects:?} ms",
        if report { "seen" } else { "NOT SEEN" },
        if all_ok { "ok" } else { "FAILED (see log)" }
    ))
}

// ---------------------------------------------------------------------------------------------
// Sequencing

/// The default build: stages R, 1, H, each followed by a port check, stopping at the first port
/// that stops answering.
#[cfg(not(feature = "control"))]
async fn run(ctx: &mut Ctx) -> Vec<(String, String)> {
    let mut results: Vec<(String, String)> = Vec::new();

    macro_rules! stage {
        ($name:literal, $title:literal, $body:expr) => {
            log::info!("{} --- stage {}: {} ---", uptime(), $name, $title);
            let result: Result<String, String> = $body;
            results.push((
                String::from($name),
                match result {
                    Ok(r) => r,
                    Err(e) => alloc::format!("FAILED: {e}"),
                },
            ));
            if !check_ports(ctx, concat!("stage ", $name)).await {
                results.push((
                    String::from($name),
                    String::from("A PORT STOPPED ACCEPTING (see above)"),
                ));
                return results;
            }
        };
    }
    stage!(
        "R",
        "dial cancelled inside the RST flush",
        stage_r(ctx).await
    );

    log::info!(
        "{} --- stage 1: FIN check, one zero-byte drop ---",
        uptime()
    );
    let outcome = single_round(ctx).await;
    log::info!("{}   stage 1: {}", uptime(), outcome.describe());
    let died = !matches!(outcome, Outcome::Survived);
    results.push((String::from("1"), outcome.describe()));
    if died {
        return results;
    }

    stage!("H", "real PrinterClient flows", stage_h(ctx).await);
    results.push((
        String::from("pool totals"),
        alloc::format!(
            "FIN closes {}, FIN closes that needed an RST {}, RSTs flushed {}, RSTs not confirmed {}",
            count(&FIN_CLOSED),
            count(&FIN_RESET),
            count(&RST_SENT),
            count(&RST_UNCONFIRMED)
        ),
    ));
    results
}

/// The control build: stage 1 only, with the drop done the way `TcpClient` does it.
#[cfg(feature = "control")]
async fn run(ctx: &mut Ctx) -> Vec<(String, String)> {
    log::info!(
        "{} --- CONTROL: stage 1, one drop that removes the socket before its FIN ---",
        uptime()
    );
    let outcome = single_round(ctx).await;
    log::info!("{}   control: {}", uptime(), outcome.describe());
    alloc::vec![(String::from("control"), outcome.describe())]
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    // SAFETY: called once, before anything logs and before any other task exists.
    unsafe {
        log::set_logger_racy(&LOGGER).expect("logger set once");
    }
    log::set_max_level(log::LevelFilter::Trace);

    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));

    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 110 * 1024);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    let sw_int = SoftwareInterruptControl::new(peripherals.SW_INTERRUPT);
    esp_rtos::start(timg0.timer0, sw_int.software_interrupt0);

    log::info!(
        "embassy-hw-probe: a dial cancelled inside the RST flush (#762) ({})",
        if cfg!(feature = "control") {
            "CONTROL build: silent drop"
        } else {
            "stages R, 1, H"
        }
    );

    let station_config = WifiConfig::Station(
        StationConfig::default()
            .with_ssid(WIFI_SSID)
            .with_password(WIFI_PASS.into()),
    );
    let (controller, interfaces) = esp_radio::wifi::new(
        peripherals.WIFI,
        ControllerConfig::default().with_initial_config(station_config),
    )
    .expect("esp-radio wifi init");

    // The stack seed only needs to be unpredictable, not cryptographic.
    let seed_rng = Rng::new();
    let seed = (seed_rng.random() as u64) << 32 | seed_rng.random() as u64;

    // Sockets: the pool's `POOL_N` (registered for good), the probe's own `TcpSocket`, DHCP,
    // DNS, and spares.
    let (stack, runner) = embassy_net::new(
        interfaces.station,
        embassy_net::Config::dhcpv4(Default::default()),
        mk_static!(StackResources<10>, StackResources::<10>::new()),
        seed,
    );
    spawner.spawn(wifi_task(controller).expect("wifi task token"));
    spawner.spawn(net_task(runner).expect("net task token"));

    stack.wait_config_up().await;
    match stack.config_v4() {
        Some(config) => log::info!("DHCP lease {}", config.address),
        None => panic!("stack up but no IPv4 config"),
    }

    // `TrngSource` owns ADC1 for as long as it lives; it must outlive every TLS session.
    let _trng_source: &'static mut TrngSource<'static> = mk_static!(
        TrngSource<'static>,
        TrngSource::new(peripherals.RNG, peripherals.ADC1)
    );
    let rng: &'static mut HwRng = mk_static!(HwRng, HwRng(Trng::try_new().expect("TRNG source")));
    // Shared, not unique: every connection takes its own `TlsReference` from it.
    let tls: &'static mbedtls_rs::Tls<'static> = mk_static!(
        mbedtls_rs::Tls<'static>,
        mbedtls_rs::Tls::new(rng).expect("only one Tls instance may exist program-wide")
    );
    // A `ConstStaticCell`, not `mk_static!`: the buffers are const-initialized in place, where
    // `mk_static!` would build them on the main task's stack before moving them.
    let pool: &'static EmbassySocketPool = {
        static BUFS: static_cell::ConstStaticCell<EmbassySocketBuffers<POOL_N, TX_SZ, RX_SZ>> =
            static_cell::ConstStaticCell::new(EmbassySocketBuffers::new());
        EmbassySocketPool::new(stack, BUFS.take())
    };
    spawner.spawn(socket_pool_task(pool).expect("socket pool task token"));

    // Armed after bring-up, which can legitimately take longer than one step.
    let mut wdt: Watchdog = TimerGroup::new(peripherals.TIMG1).wdt;
    wdt.set_timeout(
        MwdtStage::Stage0,
        esp_hal::time::Duration::from_secs(WATCHDOG_SECS),
    );
    wdt.enable();

    let mut ctx = Ctx {
        stack,
        factory: EmbassyRawStreamFactory::new(pool),
        tls,
        rx: mk_static!([u8; RX_SZ], [0; RX_SZ]),
        tx: mk_static!([u8; TX_SZ], [0; TX_SZ]),
        wdt,
    };

    // A port already down would make every stage measure nothing.
    let unreachable = preflight(&mut ctx).await;
    if !unreachable.is_empty() {
        log::error!(
            "STOPPED: the printer does not accept connections on {unreachable:?}. Check it from a \
             computer (`nc -z -G 5 <printer-ip> <port>`), then reset the board."
        );
        ctx.wdt.disable();
        loop {
            Timer::after(Duration::from_secs(60)).await;
        }
    }
    log::info!("{} all ports accepting at startup; {}", uptime(), heap());

    let results = run(&mut ctx).await;
    ctx.wdt.disable();

    log::info!("================ a dial cancelled inside the RST flush (#762) ================");
    for (stage, result) in &results {
        log::info!("  {stage}: {result}");
    }
    log::info!("==============================================================================");

    loop {
        Timer::after(Duration::from_secs(60)).await;
    }
}

/// Settles the pool's closing connections in the background.
#[embassy_executor::task]
async fn socket_pool_task(pool: &'static EmbassySocketPool) -> ! {
    pool.run().await
}

/// Keeps the station associated, reconnecting after a drop.
#[embassy_executor::task]
async fn wifi_task(mut controller: WifiController<'static>) {
    loop {
        match controller.connect_async().await {
            Ok(info) => {
                log::info!("wifi: connected {info:?}");
                let info = controller.wait_for_disconnect_async().await.ok();
                log::warn!("wifi: disconnected {info:?}");
            }
            Err(e) => log::warn!("wifi: connect failed: {e:?}"),
        }
        Timer::after(Duration::from_secs(5)).await;
    }
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface<'static>>) {
    runner.run().await
}
