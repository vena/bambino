//! Current investigation: a long file transfer keeps the MQTT session alive (GitHub issue #716).
//!
//! `PrinterClient::upload_file` and `download_file` call a hook between chunks that sends the
//! MQTT keep-alive when due and buffers inbound frames for `poll_telemetry()`. Mock tests prove
//! the calls happen; only the printer's broker can show that the session survives and that the
//! servicing doesn't slow the transfer. This probe runs it the way vena/boo will: one task, an
//! ESP32 on Wi-Fi, MQTT and FTPS on one `PrinterClient`.
//!
//! The file is synthetic filler (`Filler`), so no SD card is needed. In order:
//!
//! 1. **Calibration**: a short upload with MQTT never connected, to measure throughput. The
//!    main transfers are sized from it to carry about `TARGET_DATA_SECS` of data.
//! 2. **Control**: an upload and a download of that size, MQTT still never connected.
//! 3. MQTT connect and `request_pushall()`, then telemetry read until quiet.
//! 4. **Upload with MQTT**: `request_version()` is published without waiting just before the
//!    transfer, so its echo arrives mid-transfer. Telemetry is then read until quiet, which
//!    should first return what the hook buffered, then `get_version()` checks the session.
//! 5. **Download with MQTT**, the same way, with a sink that counts bytes and checks the filler
//!    pattern.
//! 6. **Control download 2**, MQTT disconnected, to tell a slow MQTT download from a change in
//!    Wi-Fi conditions over the run.
//! 7. `delete_file`.
//!
//! Every transfer logs its rate every `PROGRESS_EVERY`, and each gap between chunks over its
//! stall threshold as it happens, so a stall can be lined up with the MQTT lines around it.
//!
//! The MQTT connector is wrapped in `CountingTls`, so every MQTT TLS handshake is counted: one
//! means the session was never redialed. `bambino::mqtt::client` logs at trace, so
//! "Transmitting PINGREQ keep-alive packet" and "Received keep-alive PINGRESP from broker"
//! appear with the ESP-IDF timestamp.
//!
//! **Passes when** PINGREQs go out about every 20 s during both MQTT transfers, MQTT dials stay
//! at 1, no "MQTT servicing during a file transfer failed" warning appears, the watched
//! `get_version` echo resolves as answered (not `TimedOut` or `ConnectionLost`), telemetry
//! from during the transfer comes back in order, and the throughput is within a few percent
//! of the control. "last data → return" is the unserviced wait after the last chunk (plus the
//! `MDTM` query on an upload); over about 25 s, file the known gap from #716 as its own issue.
//!
//! **Running it.** Set `PROBE_ACCESS_CODE` in `.env`, close other FTPS clients, then:
//!
//! ```sh
//! cd esp32-hw-probe && cargo build --release && espflash flash --flash-size 4mb \
//!     --partition-table partitions.csv --monitor \
//!     target/riscv32imac-esp-espidf/release/esp32-hw-probe 2>&1 | tee 716-test1.log
//! ```
//!
//! Prior investigations are recoverable via `git log -- esp32-hw-probe/src/main.rs`.

use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;
use std::time::Instant;

use bambino::client::{
    CommandHandle, DummyFactory, DummyRawIo, DummyTls, ModelCheck, PrinterClient, PrinterFile,
    StorageKind, TelemetryEvent, UploadSource,
};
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

/// The card-root file every transfer writes and reads; deleted at the end.
const FILE_NAME: &str = "bambino-716-probe.3mf";
/// The calibration upload's size.
const CALIBRATION_BYTES: u64 = 512 * 1024;
/// Seconds of data each main transfer is sized to carry: well past the ~45 s the broker allows.
const TARGET_DATA_SECS: u64 = 90;
/// Bounds and rounding for the computed transfer size.
const MIN_TRANSFER_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TRANSFER_BYTES: u64 = 128 * 1024 * 1024;
const SIZE_STEP: u64 = 64 * 1024;
/// A telemetry read ends after this long with no event, or after `DRAIN_CAP` in all.
const QUIET: Duration = Duration::from_secs(3);
const DRAIN_CAP: Duration = Duration::from_secs(20);
/// The client runs on its own thread: the main task's 8 KB stack (`sdkconfig.defaults`) is too
/// small for a `PrinterClient` (`.claude/rules/io-esp-idf.md`). The run future itself is boxed.
const WORKER_STACK: usize = 48 * 1024;

/// MQTT TLS handshakes so far, counted by `CountingTls`.
static MQTT_DIALS: AtomicU32 = AtomicU32::new(0);

/// `EspIdfTlsConnector` with every `connect` counted in `MQTT_DIALS`.
struct CountingTls(EspIdfTlsConnector);

type TlsStream = <EspIdfTlsConnector as TlsConnector<EspIdfTcpStream>>::Stream;

impl TlsConnector<EspIdfTcpStream> for CountingTls {
    type Stream = TlsStream;

    async fn connect(&self, host: &str, raw: EspIdfTcpStream) -> Result<TlsStream, SocketError> {
        let n = MQTT_DIALS.fetch_add(1, Ordering::Relaxed) + 1;
        log::info!("MQTT TLS handshake #{n}");
        self.0.connect(host, raw).await
    }

    async fn close(&self, stream: &mut TlsStream) -> Result<(), SocketError> {
        self.0.close(stream).await
    }

    fn negotiated_version(&self, stream: &TlsStream) -> Option<TlsVersion> {
        self.0.negotiated_version(stream)
    }

    fn peer_chain_der(&self, stream: &TlsStream) -> Option<Vec<Vec<u8>>> {
        self.0.peer_chain_der(stream)
    }

    fn raw_stream_mut<'s>(&self, stream: &'s mut TlsStream) -> Option<&'s mut EspIdfTcpStream> {
        self.0.raw_stream_mut(stream)
    }
}

type Client = PrinterClient<
    EspIdfTcpStream,
    CountingTls,
    EspIdfRawStreamFactory,
    EspIdfTimer,
    EspIdfTcpStream,
    EspIdfTlsConnector,
    EspIdfRawStreamFactory,
    EspIdfTimer,
    DummyRawIo,
    DummyTls,
    DummyFactory,
>;

/// The filler byte at `offset`; a download checks every byte against it.
fn pattern(offset: u64) -> u8 {
    (offset as u8) ^ ((offset >> 8) as u8).rotate_left(3) ^ ((offset >> 16) as u8) ^ 0xA5
}

/// When a transfer's data moved: first and last chunk, and the longest gap between two chunks.
#[derive(Clone, Copy)]
struct Pace {
    start: Option<Instant>,
    end: Option<Instant>,
    prev: Option<Instant>,
    max_gap: Duration,
    max_gap_at: u64,
    chunks: u32,
    /// A gap between chunks longer than this is logged as it happens.
    stall: Duration,
    /// Start of the current `PROGRESS_EVERY` window, and the byte count at that point.
    window: Option<(Instant, u64)>,
}

/// How often a transfer logs its progress and the rate over the last window.
const PROGRESS_EVERY: Duration = Duration::from_secs(5);
/// Stall thresholds. An upload chunk is 64 KiB (~280 ms of writing at ~230 KiB/s between two
/// reads of the source); a download sink call is one 4 KiB read (~20 ms).
const UPLOAD_STALL: Duration = Duration::from_millis(1000);
const DOWNLOAD_STALL: Duration = Duration::from_millis(250);

impl Pace {
    const fn new(stall: Duration) -> Self {
        Self {
            start: None,
            end: None,
            prev: None,
            max_gap: Duration::ZERO,
            max_gap_at: 0,
            chunks: 0,
            stall,
            window: None,
        }
    }

    /// Records a chunk of `n` bytes at `offset` of a `total`-byte transfer.
    fn mark(&mut self, offset: u64, n: u64, total: u64) {
        let now = Instant::now();
        if offset == 0 {
            *self = Self::new(self.stall);
            self.start = Some(now);
            self.window = Some((now, 0));
        } else if let Some(prev) = self.prev {
            let gap = now - prev;
            if gap > self.max_gap {
                self.max_gap = gap;
                self.max_gap_at = offset;
            }
            if gap > self.stall {
                log::info!("    stall: {} ms before byte {offset}", gap.as_millis());
            }
        }
        if let Some((since, at)) = self.window {
            if now - since >= PROGRESS_EVERY {
                let done = offset + n;
                log::info!(
                    "    progress: {done} of {total} B, {:.1} KiB/s over the last {} ms",
                    kib_per_s(done - at, now - since),
                    (now - since).as_millis()
                );
                self.window = Some((now, done));
            }
        }
        self.prev = Some(now);
        self.chunks += 1;
        if offset + n == total {
            self.end = Some(now);
        }
    }

    fn data_span(&self) -> Option<Duration> {
        Some(self.end? - self.start?)
    }
}

/// A synthetic upload source of `len` filler bytes.
///
/// Only reads that continue the previous one (or start at 0) are paced: `upload_file`'s model
/// check reads the tail first, looking for a ZIP directory that isn't there.
struct Filler {
    len: u64,
    next: u64,
    pace: Pace,
}

impl Filler {
    fn new(len: u64) -> Self {
        Self {
            len,
            next: 0,
            pace: Pace::new(UPLOAD_STALL),
        }
    }
}

impl UploadSource for Filler {
    fn len(&self) -> u64 {
        self.len
    }

    async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
        if offset >= self.len {
            return Ok(0);
        }
        let n = (buf.len() as u64).min(self.len - offset) as usize;
        for (i, b) in buf[..n].iter_mut().enumerate() {
            *b = pattern(offset + i as u64);
        }
        if offset == 0 || offset == self.next {
            self.pace.mark(offset, n as u64, self.len);
        }
        self.next = offset + n as u64;
        Ok(n)
    }
}

fn kib_per_s(bytes: u64, span: Duration) -> f64 {
    bytes as f64 / 1024.0 / span.as_secs_f64().max(0.001)
}

fn heap(label: &str) {
    // SAFETY: plain reads of the allocator's counters.
    let (free, min, largest) = unsafe {
        (
            sys::esp_get_free_heap_size(),
            sys::esp_get_minimum_free_heap_size(),
            sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT),
        )
    };
    log::info!("heap {label}: free {free} B, lowest ever {min} B, largest block {largest} B");
}

fn dials() -> u32 {
    MQTT_DIALS.load(Ordering::Relaxed)
}

/// One finished transfer's measurements.
struct Transfer {
    total: Duration,
    rate: f64,
    tail: Duration,
    pace: Pace,
}

impl Transfer {
    fn line(&self) -> String {
        format!(
            "total {} ms, data {:.1} KiB/s, last data -> return {} ms, {} chunks, longest gap {} ms (at byte {})",
            self.total.as_millis(),
            self.rate,
            self.tail.as_millis(),
            self.pace.chunks,
            self.pace.max_gap.as_millis(),
            self.pace.max_gap_at,
        )
    }
}

fn measure(size: u64, started: Instant, returned: Instant, pace: Pace) -> Transfer {
    let total = returned - started;
    let span = pace.data_span().unwrap_or(total);
    Transfer {
        total,
        rate: kib_per_s(size, span),
        tail: pace.end.map_or(Duration::ZERO, |end| returned - end),
        pace,
    }
}

async fn upload(
    printer: &mut Client,
    size: u64,
    label: &str,
) -> Result<(PrinterFile, Transfer), String> {
    heap(&format!("before {label}"));
    log::info!("{label}: uploading {size} B as /{FILE_NAME}");
    let mut source = Filler::new(size);
    let started = Instant::now();
    let result = printer
        .upload_file(
            StorageKind::External,
            FILE_NAME,
            &mut source,
            ModelCheck::Skip,
        )
        .await;
    let returned = Instant::now();
    heap(&format!("after {label}"));
    let file = result.map_err(|e| format!("{label}: upload_file failed: {e:?}"))?;
    let t = measure(size, started, returned, source.pace);
    log::info!("{label}: done, {}", t.line());
    Ok((file, t))
}

async fn download(
    printer: &mut Client,
    file: &PrinterFile,
    label: &str,
) -> Result<Transfer, String> {
    heap(&format!("before {label}"));
    log::info!("{label}: downloading {} ({} B)", file.path(), file.size);
    let size = file.size;
    let mut pace = Pace::new(DOWNLOAD_STALL);
    let mut got: u64 = 0;
    let mut wrong: u64 = 0;
    let started = Instant::now();
    let result = printer
        .download_file(file, |chunk| {
            for (i, b) in chunk.iter().enumerate() {
                if *b != pattern(got + i as u64) {
                    wrong += 1;
                }
            }
            pace.mark(got, chunk.len() as u64, size);
            got += chunk.len() as u64;
            Ok(())
        })
        .await;
    let returned = Instant::now();
    heap(&format!("after {label}"));
    let n = result.map_err(|e| format!("{label}: download_file failed after {got} B: {e:?}"))?;
    if n != size || got != size || wrong != 0 {
        return Err(format!(
            "{label}: returned {n} B, sink got {got} B of {size}, {wrong} bytes differ from the filler"
        ));
    }
    let t = measure(size, started, returned, pace);
    log::info!("{label}: done, all {size} B match the filler, {}", t.line());
    Ok(t)
}

/// A JSON field's value from a raw payload, as text; good enough to log `sequence_id`/`command`.
fn json_field<'a>(payload: &'a [u8], key: &str) -> Option<&'a str> {
    let s = core::str::from_utf8(payload).ok()?;
    let pat = format!("\"{key}\":");
    let rest = s[s.find(&pat)? + pat.len()..].trim_start();
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => rest.split(|c: char| !c.is_ascii_digit()).next(),
    }
}

/// What a telemetry read returned.
struct Drained {
    events: u32,
    reports: u32,
    out_of_order: u32,
    watched: Option<String>,
}

/// Reads `poll_telemetry()` until `QUIET` passes with no event (or `DRAIN_CAP`), logging each.
///
/// Events the transfer hook buffered come back within milliseconds; live ones about a second
/// apart. `watch` is a command whose resolution is reported.
async fn drain(
    printer: &mut Client,
    timer: &EspIdfTimer,
    label: &str,
    watch: Option<&CommandHandle>,
) -> Drained {
    log::info!(
        "{label}: reading telemetry until {} s quiet",
        QUIET.as_secs()
    );
    let started = Instant::now();
    let mut out = Drained {
        events: 0,
        reports: 0,
        out_of_order: 0,
        watched: None,
    };
    let mut last_seq: Option<u64> = None;
    while started.elapsed() < DRAIN_CAP {
        let raced = select(
            Box::pin(printer.poll_telemetry()),
            Box::pin(timer.sleep(QUIET)),
        )
        .await;
        let event = match raced {
            Either::First(Ok(event)) => event,
            Either::First(Err(e)) => {
                log::warn!("{label}: poll_telemetry failed: {e:?}");
                break;
            }
            Either::Second(_) => break,
        };
        out.events += 1;
        let at = started.elapsed().as_millis();
        let payload = event
            .raw()
            .map(|m| m.payload.as_slice())
            .unwrap_or_default();
        let command = json_field(payload, "command").unwrap_or("-");
        let seq = json_field(payload, "sequence_id").unwrap_or("-");
        match &event {
            TelemetryEvent::Report(..) => {
                out.reports += 1;
                if let Ok(n) = seq.parse::<u64>() {
                    if last_seq.is_some_and(|last| n <= last) {
                        out.out_of_order += 1;
                    }
                    last_seq = Some(n);
                }
                log::info!("  [{}] +{at} ms report {command} seq {seq}", out.events);
            }
            TelemetryEvent::Command(res, _) => {
                log::info!(
                    "  [{}] +{at} ms command {} seq {} -> {:?}",
                    out.events,
                    res.handle.command(),
                    res.handle.sequence_id(),
                    res.outcome
                );
                if watch.is_some_and(|w| *w == res.handle) {
                    out.watched = Some(format!("{:?}", res.outcome));
                }
            }
            TelemetryEvent::Unknown(_) => {
                log::info!("  [{}] +{at} ms unknown {command} seq {seq}", out.events);
            }
        }
    }
    log::info!(
        "{label}: {} events ({} reports, {} out of order) in {} ms",
        out.events,
        out.reports,
        out.out_of_order,
        started.elapsed().as_millis()
    );
    out
}

/// One transfer with MQTT connected: publish a watched `request_version`, transfer, read the
/// telemetry back, then check the session with a blocking `get_version`.
async fn with_mqtt<T>(
    printer: &mut Client,
    timer: &EspIdfTimer,
    label: &str,
    results: &mut Vec<(String, String)>,
    transfer: impl AsyncFnOnce(&mut Client) -> Result<T, String>,
) -> Result<T, String> {
    let watch = printer
        .request_version()
        .await
        .map_err(|e| format!("{label}: request_version failed: {e:?}"))?;
    log::info!("{label}: watching get_version seq {}", watch.sequence_id());
    let dials_before = dials();
    let outcome = transfer(printer).await;
    let read = drain(printer, timer, &format!("after {label}"), Some(&watch)).await;
    let version = match printer.get_version().await {
        Ok(_) => String::from("answered"),
        Err(e) => format!("FAILED {e:?}"),
    };
    results.push((
        format!("{label}: MQTT"),
        format!(
            "dials {} -> {}, watched echo {}, {} events after ({} reports, {} out of order), get_version {version}",
            dials_before,
            dials(),
            read.watched.as_deref().unwrap_or("NOT SEEN"),
            read.events,
            read.reports,
            read.out_of_order,
        ),
    ));
    outcome
}

async fn run(access_code: &str, results: &mut Vec<(String, String)>) -> Result<(), String> {
    let timer = EspIdfTimer::new().map_err(|e| format!("timer: {e:?}"))?;
    let client_timer = EspIdfTimer::new().map_err(|e| format!("timer: {e:?}"))?;
    let ftps_timer = EspIdfTimer::new().map_err(|e| format!("timer: {e:?}"))?;
    let identity = PrinterIdentity::new(PRINTER_IP, PRINTER_SERIAL, access_code);
    log::info!("model resolved from the serial: {:?}", identity.model);
    let mut printer: Client = PrinterClient::new(
        CountingTls(EspIdfTlsConnector::unverified()),
        EspIdfRawStreamFactory,
        identity,
    )
    .with_timer(client_timer)
    .with_ftps(
        EspIdfTlsConnector::unverified(),
        EspIdfRawStreamFactory,
        ftps_timer,
    );

    // 1. Calibration, MQTT never connected.
    let (_, cal) = upload(&mut printer, CALIBRATION_BYTES, "calibration").await?;
    printer.disconnect_ftps().await;
    let size = ((cal.rate * 1024.0) as u64 * TARGET_DATA_SECS / SIZE_STEP * SIZE_STEP)
        .clamp(MIN_TRANSFER_BYTES, MAX_TRANSFER_BYTES);
    log::info!(
        "calibration: {:.1} KiB/s; main transfers are {size} B (~{TARGET_DATA_SECS} s)",
        cal.rate
    );
    results.push((String::from("calibration"), cal.line()));

    // 2. Control, MQTT never connected.
    let (file, up) = upload(&mut printer, size, "control upload").await?;
    printer.disconnect_ftps().await;
    results.push((String::from("control upload"), up.line()));
    let down = download(&mut printer, &file, "control download").await?;
    printer.disconnect_ftps().await;
    results.push((String::from("control download"), down.line()));
    if dials() != 0 || printer.is_mqtt_connected() {
        return Err(String::from("MQTT connected during the control run"));
    }

    // 3. MQTT.
    heap("before MQTT connect");
    let started = Instant::now();
    printer
        .connect_mqtt()
        .await
        .map_err(|e| format!("connect_mqtt: {e:?}"))?;
    log::info!("connect_mqtt: {} ms", started.elapsed().as_millis());
    heap("after MQTT connect");
    printer
        .request_pushall()
        .await
        .map_err(|e| format!("request_pushall: {e:?}"))?;
    drain(&mut printer, &timer, "after connect", None).await;

    // 4. Upload with MQTT.
    let mqtt_up = with_mqtt(&mut printer, &timer, "MQTT upload", results, async |p| {
        upload(p, size, "MQTT upload").await
    })
    .await;
    printer.disconnect_ftps().await;
    let file = match mqtt_up {
        Ok((file, t)) => {
            results.push((
                String::from("MQTT upload"),
                format!("{}; {:.1}% of control", t.line(), t.rate / up.rate * 100.0),
            ));
            file
        }
        Err(e) => {
            results.push((String::from("MQTT upload"), format!("FAILED: {e}")));
            file
        }
    };

    // 5. Download with MQTT.
    let mqtt_down = with_mqtt(&mut printer, &timer, "MQTT download", results, async |p| {
        download(p, &file, "MQTT download").await
    })
    .await;
    printer.disconnect_ftps().await;
    results.push((
        String::from("MQTT download"),
        match mqtt_down {
            Ok(t) => format!(
                "{}; {:.1}% of control",
                t.line(),
                t.rate / down.rate * 100.0
            ),
            Err(e) => format!("FAILED: {e}"),
        },
    ));

    // 6. A second control download, MQTT disconnected, to tell a slow MQTT download from a
    // change in Wi-Fi conditions over the run.
    let dials_at_end = dials();
    printer.disconnect_mqtt().await;
    results.push((
        String::from("control download 2"),
        match download(&mut printer, &file, "control download 2").await {
            Ok(t) => format!(
                "{}; {:.1}% of the first control",
                t.line(),
                t.rate / down.rate * 100.0
            ),
            Err(e) => format!("FAILED: {e}"),
        },
    ));
    printer.disconnect_ftps().await;

    // 7. Clean up.
    let deleted = match printer.delete_file(&file).await {
        Ok(()) => String::from("ok"),
        Err(e) => format!("FAILED {e:?}"),
    };
    results.push((String::from("delete"), deleted));
    results.push((
        String::from("MQTT TLS handshakes"),
        format!(
            "{dials_at_end} during the MQTT phase (1 = never redialed), {} in all",
            dials()
        ),
    ));
    printer.disconnect_ftps().await;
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

    log::info!("esp32-hw-probe: MQTT keep-alive during file transfers (#716)");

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

    log::info!("============ MQTT keep-alive during transfers (#716) ============");
    for (step, result) in &results {
        log::info!("  {step}: {result}");
    }
    log::info!("=================================================================");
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
