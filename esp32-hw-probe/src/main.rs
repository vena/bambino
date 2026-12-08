//! Current investigation: one read of a `.3mf` on the card for a print dialog, as an ESP32 consumer runs it (GitHub issue #724).
//!
//! `PrinterClient::read_print_dialog` streams a printer-side `.3mf` over FTPS once, keeps the
//! members a print dialog needs in the caller's buffer, and stops the transfer with an RST once
//! the last one is complete. `read_gcode_plates` and `read_plate_images` moved from the one-shot
//! `download_prefix` read onto the same streaming path, which stops in the file's front
//! section. Mock tests can't show how the printer answers either stop, how long the read takes
//! at the device's throughput, or what it costs in memory, so this probe runs it on an ESP32 on
//! Wi-Fi against the printer, MQTT and FTPS on one `PrinterClient`. In order:
//!
//! 1. MQTT connect and `request_pushall()`, then telemetry read until quiet.
//! 2. `list_files(Model)` to find `PROBE_FTPS_PATH`.
//! 3. **Dialog read**: `read_print_dialog` into a buffer sized from the free heap (at most
//!    `DIALOG_BUF_MAX`), with a `request_version()` published just before so its echo arrives
//!    mid-read. Logs the plates with G-code, the sliced-for model id, and per plate its bed
//!    type, filaments and `plate_<N>.png` size; then reads telemetry back and checks the MQTT
//!    session with `get_version`.
//! 4. **Reconnect**: whether FTPS is still connected (it should not be after the RST stop), then
//!    a second `list_files`, which has to redial.
//! 5. **Front-only reads**: `read_gcode_plates`, then `read_plate_images(file, None, buf)`, each
//!    timed and followed by the FTPS-connected check.
//! 6. **Too small a buffer**: `read_print_dialog` into `SMALL_BUF`, which should fail with
//!    `InvalidArgument` naming the part that didn't fit, and publish nothing.
//!
//! `bambino::mqtt::client` logs at trace, so "Transmitting PINGREQ keep-alive packet" and
//! "Received keep-alive PINGRESP from broker" show during the dialog read (one about every 20 s
//! on a read longer than that). The MQTT connector counts its TLS handshakes; one in all means
//! the session was never redialed.
//!
//! **Passes when** the dialog read returns every G-code plate with its filaments, the model id
//! and bed types match what Bambu Studio shows for the same file, the images are PNGs (they
//! start with `89 50 4E 47`), PINGREQs are answered during the read, MQTT dials stay at 1, the
//! watched echo resolves as answered, FTPS reports disconnected after each stopped read and the
//! next call redials, the front-only reads take well under the dialog read's time, and step 6
//! fails with `InvalidArgument`. Use a file with two or more plates, then repeat with a
//! single-plate file (step 5's `read_plate_images(None)` returns images only for one plate).
//!
//! **Running it.** Set `PROBE_ACCESS_CODE` and `PROBE_FTPS_PATH` (the card path, such as
//! `/job.gcode.3mf`) in `.env`, close other FTPS clients, then:
//!
//! ```sh
//! cd esp32-hw-probe && cargo build --release && espflash flash --flash-size 4mb \
//!     --partition-table partitions.csv --monitor \
//!     target/riscv32imac-esp-espidf/release/esp32-hw-probe 2>&1 | tee 724-test1.log
//! ```
//!
//! Or unattended: `./run-probe.sh 724-test1.log /job.gcode.3mf` builds, flashes, monitors until
//! the closing banner, and scrubs the credentials and the path from the transcript.
//!
//! The transcript never logs the file's name or path, the serial or the access code.
//!
//! Prior investigations are recoverable via `git log -- esp32-hw-probe/src/main.rs`.

use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;
use std::time::Instant;

use bambino::PrinterIdentity;
use bambino::client::{
    CommandHandle, DummyFactory, DummyRawIo, DummyTls, FileKind, PrinterClient, PrinterFile,
    TelemetryEvent,
};
use bambino::ftps::project::{ImageKind, ProjectRead};
use bambino::io::esp_idf::{
    EspIdfRawStreamFactory, EspIdfTcpStream, EspIdfTimer, EspIdfTlsConnector,
};
use bambino::io::{SocketError, TimerProvider, TlsConnector, TlsVersion};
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
const FTPS_PATH: Option<&str> = option_env!("PROBE_FTPS_PATH");

/// The largest dialog buffer the probe asks for: `read_print_dialog`'s doc says 256 KiB holds a file of a few plates.
const DIALOG_BUF_MAX: usize = 256 * 1024;
/// Heap left free beside the dialog buffer, for the FTPS data channel's TLS session and the inflater.
///
/// The #724 run 1 transcript measured the read itself at about 45 KB of heap (free 190 KB
/// before, lowest 110 KB during, with a 36 KB buffer); 56 KB leaves about 10 KB of margin.
const HEAP_HEADROOM: usize = 56 * 1024;
/// A buffer too small for the 32 KiB window the bed-type scan of `project_settings.config` needs, for step 6.
const SMALL_BUF: usize = 16 * 1024;
/// A telemetry read ends after this long with no event, or after `DRAIN_CAP` in all.
const QUIET: Duration = Duration::from_secs(3);
const DRAIN_CAP: Duration = Duration::from_secs(20);
/// The client runs on its own thread: the main task's 8 KB stack (`sdkconfig.defaults`) is too
/// small for a `PrinterClient` (`.claude/rules/io-esp-idf.md`). The run future itself is boxed.
const WORKER_STACK: usize = 48 * 1024;
/// The first bytes of every PNG.
const PNG_MAGIC: [u8; 4] = [0x89, b'P', b'N', b'G'];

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

/// The allocator's counters: free now, lowest ever, largest free block.
fn heap_counters() -> (u32, u32, usize) {
    // SAFETY: plain reads of the allocator's counters.
    unsafe {
        (
            sys::esp_get_free_heap_size(),
            sys::esp_get_minimum_free_heap_size(),
            sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT),
        )
    }
}

fn heap(label: &str) {
    let (free, min, largest) = heap_counters();
    log::info!("heap {label}: free {free} B, lowest ever {min} B, largest block {largest} B");
}

fn dials() -> u32 {
    MQTT_DIALS.load(Ordering::Relaxed)
}

/// A zeroed buffer of `len` bytes, or why it couldn't be had.
fn buffer(len: usize) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    buf.try_reserve_exact(len)
        .map_err(|e| format!("could not allocate a {len}-byte buffer: {e}"))?;
    buf.resize(len, 0);
    Ok(buf)
}

/// How an image looks: its size and whether it starts like a PNG.
fn describe_image(bytes: Option<&[u8]>) -> String {
    match bytes {
        None => String::from("none"),
        Some(b) if b.starts_with(&PNG_MAGIC) => format!("{} B PNG", b.len()),
        Some(b) => format!("{} B, NOT a PNG ({:02x?})", b.len(), &b[..b.len().min(4)]),
    }
}

/// Logs what a dialog read returned and gives a one-line summary.
fn report_dialog(read: &ProjectRead<'_>) -> String {
    let plates = read.gcode_plates.clone().unwrap_or_default();
    let sliced_for = match read.sliced_for() {
        Ok(id) => format!("{id:?}"),
        Err(e) => format!("FAILED {e:?}"),
    };
    log::info!("  plates with G-code: {plates:?}");
    log::info!("  sliced for: {sliced_for}");
    let mut images = 0usize;
    let mut image_bytes = 0usize;
    let mut problems = 0u32;
    for &plate in &plates {
        let bed = read.bed_type(plate);
        let image = read.image(plate, ImageKind::Small);
        if let Some(bytes) = image {
            images += 1;
            image_bytes += bytes.len();
            if !bytes.starts_with(&PNG_MAGIC) {
                problems += 1;
            }
        }
        log::info!(
            "  plate {plate}: bed type {bed:?}, small image {}",
            describe_image(image)
        );
        match read.plate_filaments(plate) {
            Ok(filaments) => {
                for f in &filaments.filaments {
                    log::info!(
                        "    filament {}: {} {} preset {:?}",
                        f.id,
                        f.filament_type,
                        f.color,
                        f.tray_info_idx
                    );
                }
            }
            Err(e) => {
                problems += 1;
                log::warn!("    filaments FAILED: {e:?}");
            }
        }
    }
    let slice_info = read.slice_info_text().map_or(0, str::len);
    format!(
        "{} plate(s) {plates:?}, sliced for {sliced_for}, {images} small image(s) ({image_bytes} B), \
         slice_info {slice_info} B, {problems} problem(s)",
        plates.len()
    )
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

/// Lists the card's print files and returns the one at `path`, with how long the listing took.
async fn find_file(printer: &mut Client, path: &str) -> Result<(PrinterFile, Duration), String> {
    let started = Instant::now();
    let listing = printer
        .list_files(FileKind::Model)
        .await
        .map_err(|e| format!("list_files failed: {e:?}"))?;
    let took = started.elapsed();
    let count = listing.files.len();
    // The path is the user's data: log only whether it was found.
    let file = listing
        .files
        .into_iter()
        .find(|f| f.path() == path)
        .ok_or_else(|| format!("PROBE_FTPS_PATH is not among the {count} print files listed"))?;
    log::info!(
        "list_files: {count} print files in {} ms; the probe file is {} B",
        took.as_millis(),
        file.size
    );
    Ok((file, took))
}

async fn run(
    access_code: &str,
    path: &str,
    results: &mut Vec<(String, String)>,
) -> Result<(), String> {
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

    // 1. MQTT.
    heap("before MQTT connect");
    printer
        .connect_mqtt()
        .await
        .map_err(|e| format!("connect_mqtt: {e:?}"))?;
    printer
        .request_pushall()
        .await
        .map_err(|e| format!("request_pushall: {e:?}"))?;
    drain(&mut printer, &timer, "after connect", None).await;

    // 2. The file.
    let (file, _) = find_file(&mut printer, path).await?;

    // 3. Dialog read, sized from what the heap can spare.
    heap("before the dialog buffer");
    let (_, _, largest) = heap_counters();
    let len = DIALOG_BUF_MAX.min(largest.saturating_sub(HEAP_HEADROOM));
    let mut buf = buffer(len)?;
    log::info!("dialog buffer: {len} B");
    let watch = printer
        .request_version()
        .await
        .map_err(|e| format!("request_version failed: {e:?}"))?;
    log::info!(
        "dialog read: watching get_version seq {}",
        watch.sequence_id()
    );
    let dials_before = dials();
    let started = Instant::now();
    let dialog = match printer.read_print_dialog(&file, &mut buf).await {
        Ok(read) => {
            let took = started.elapsed();
            log::info!("dialog read: returned in {} ms", took.as_millis());
            let summary = report_dialog(&read);
            format!(
                "{} ms ({:.1} KiB/s over the file), {summary}",
                took.as_millis(),
                file.size as f64 / 1024.0 / took.as_secs_f64().max(0.001)
            )
        }
        Err(e) => format!("FAILED after {} ms: {e:?}", started.elapsed().as_millis()),
    };
    heap("after the dialog read");
    results.push((format!("dialog read ({len} B buffer)"), dialog));
    let ftps_after_dialog = printer.is_ftps_connected();
    let read = drain(&mut printer, &timer, "after the dialog read", Some(&watch)).await;
    let version = match printer.get_version().await {
        Ok(_) => String::from("answered"),
        Err(e) => format!("FAILED {e:?}"),
    };
    results.push((
        String::from("dialog read: MQTT"),
        format!(
            "dials {dials_before} -> {}, watched echo {}, {} events after ({} reports, {} out of order), get_version {version}",
            dials(),
            read.watched.as_deref().unwrap_or("NOT SEEN"),
            read.events,
            read.reports,
            read.out_of_order,
        ),
    ));

    // 4. Reconnect after the stop.
    let relist = match find_file(&mut printer, path).await {
        Ok((_, took)) => format!("ok in {} ms", took.as_millis()),
        Err(e) => format!("FAILED {e}"),
    };
    results.push((
        String::from("reconnect"),
        format!("FTPS connected after the dialog read: {ftps_after_dialog} (expect false); next list_files {relist}"),
    ));

    // 5. Front-only reads.
    let started = Instant::now();
    let plates = match printer.read_gcode_plates(&file).await {
        Ok(plates) => format!("{plates:?}"),
        Err(e) => format!("FAILED {e:?}"),
    };
    results.push((
        String::from("read_gcode_plates"),
        format!(
            "{plates} in {} ms; FTPS connected after: {}",
            started.elapsed().as_millis(),
            printer.is_ftps_connected()
        ),
    ));
    let started = Instant::now();
    let images = match printer.read_plate_images(&file, None, &mut buf).await {
        Ok(images) => format!(
            "plate {:?} (from the file: {}), list {:?}, plate image {}, small {}, pick {}",
            images.plate,
            images.from_file,
            images.gcode_plates,
            describe_image(images.plate_image),
            describe_image(images.small_image),
            describe_image(images.pick_image),
        ),
        Err(e) => format!("FAILED {e:?}"),
    };
    results.push((
        String::from("read_plate_images(None)"),
        format!(
            "{images} in {} ms; FTPS connected after: {}",
            started.elapsed().as_millis(),
            printer.is_ftps_connected()
        ),
    ));
    drop(buf);

    // 6. Too small a buffer.
    let mut small = buffer(SMALL_BUF)?;
    let started = Instant::now();
    let refused = match printer.read_print_dialog(&file, &mut small).await {
        Ok(_) => String::from("UNEXPECTEDLY SUCCEEDED"),
        Err(e) => format!("{e:?}"),
    };
    results.push((
        format!("dialog read into {SMALL_BUF} B"),
        format!(
            "{refused} after {} ms (expect InvalidArgument naming a part)",
            started.elapsed().as_millis()
        ),
    ));

    results.push((
        String::from("MQTT TLS handshakes"),
        format!("{} in all (1 = never redialed)", dials()),
    ));
    heap("at the end");
    printer.disconnect_ftps().await;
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

    log::info!("esp32-hw-probe: one read of a .3mf for a print dialog (#724)");

    let (Some(access_code), Some(path)) = (ACCESS_CODE, FTPS_PATH) else {
        log::error!(
            "STOPPED: set PROBE_ACCESS_CODE and PROBE_FTPS_PATH in esp32-hw-probe/.env, rebuild and flash."
        );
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
            if let Err(e) = block_on(Box::pin(run(access_code, path, &mut results))) {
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

    log::info!("============ one read of a .3mf for a print dialog (#724) ============");
    for (step, result) in &results {
        log::info!("  {step}: {result}");
    }
    log::info!("=======================================================================");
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
