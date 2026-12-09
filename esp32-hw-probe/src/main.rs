//! Current investigation: whether a P1S starts a listed file from a subfolder of its card (GitHub issue #765).
//!
//! `PrintJobConfig::for_file` (#727) starts a file `PrinterClient::list_files` listed. For a file
//! listed over FTPS it sends `url: "ftp://<card path without its leading />"` and `file: <base
//! name>`, so `/cache/x.gcode.3mf` goes out as `ftp://cache/x.gcode.3mf` (`PrinterFile::job_target`,
//! `ProjectFileRequest::from_config`). No capture shows a P1 or A1 accepting a subfolder in the
//! url: every earlier start used a file at the card root. `start_print` on a P1S also streams the
//! file over FTPS to read the model it was sliced for, and for a `for_file` config it reads the
//! listed path, so this run exercises that read of `/cache/...` too.
//!
//! **This probe prints for real.** The card holds two different sliced files with the same name:
//! a two-plate file in `/cache/` (`PROBE_FTPS_PATH`) and a one-plate file at the card root. The
//! probe starts **plate 2** of the `/cache` file. The root file has no plate 2, so only the right
//! file can run it. In order:
//!
//! 1. MQTT connect and `request_pushall()`, then telemetry read until quiet. Refuses to go on
//!    unless `gcode_state` is IDLE, FINISH or FAILED; an unknown or missing state refuses too.
//! 2. `list_files(Model)`: the `/cache` row and the root row with the same name. Stops if either
//!    is missing.
//! 3. `read_print_dialog` of the `/cache` file: its G-code plates (plate 2 must be among them)
//!    and plate 2's filaments, mapped to the loaded AMS trays with `derive_ams_mapping` (or the
//!    external spool with `PROBE_EXTERNAL_SPOOL=1`). Stops if a filament is unmatched.
//! 4. `PrintJobConfig::for_file(&cache_row, "Metadata/plate_2.gcode")`, then the `project_file`
//!    request built from it: its `url` and `file` are logged (expected `ftp://cache/<name>` and
//!    `<name>`).
//! 5. `start_print`, then telemetry until the start's echo resolves; logs the outcome and the
//!    echo's `url`.
//! 6. Telemetry until `gcode_state` is RUNNING with `layer_num >= 1`, or FAILED, or a
//!    `print_error`, or `WATCH_CAP`. Logs every change of `gcode_state`, `mc_print_stage`,
//!    `layer_num`, `total_layer_num`, `gcode_file`, `subtask_name`, `plate_idx`, `print_error` and
//!    HMS codes.
//! 7. `stop_print`, unless `PROBE_LET_IT_PRINT=1`, then telemetry until the state leaves RUNNING
//!    (or `STOP_WATCH`).
//! 8. A summary, then the closing banner.
//!
//! **Passes when** the request and the echo carry `url: ftp://cache/<name>`, the printer reaches
//! RUNNING on plate 2 with no `print_error`, and `total_layer_num`, once reported, matches the
//! two-plate file's plate 2 (check it in Bambu Studio). **Fails** when the printer refuses the
//! start or raises an error (record the code and HMS), and also when bambino refuses before
//! publishing: that is a failure of the FTPS read of the `/cache` path.
//!
//! **Running it.** Put the files on the card (see above), set `PROBE_ACCESS_CODE` and
//! `PROBE_FTPS_PATH=/cache/<name>` in `.env`, make sure the bed is clear and the printer idle,
//! close other FTPS clients, then:
//!
//! ```sh
//! cd esp32-hw-probe && PROBE_TIMEOUT=1800 ./run-probe.sh 765-test1.log
//! ```
//!
//! The transcript shows the file's name as `<name>` (and its stem as `<stem>`), never the serial
//! or the access code.
//!
//! Prior investigations are recoverable via `git log -- esp32-hw-probe/src/main.rs`.

use core::time::Duration;
use std::time::Instant;

use bambino::PrinterIdentity;
use bambino::client::{CommandHandle, FileKind, PrinterClient, PrinterFile, TelemetryEvent};
use bambino::io::TimerProvider;
use bambino::io::esp_idf::{
    EspIdfRawStreamFactory, EspIdfTcpStream, EspIdfTimer, EspIdfTlsConnector,
};
use bambino::mqtt::{PrintJobConfig, ProjectFileRequest};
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
/// `1` to let the print run on instead of stopping it.
const LET_IT_PRINT: Option<&str> = option_env!("PROBE_LET_IT_PRINT");
/// `1` to print from the external spool instead of mapping to the AMS.
const EXTERNAL_SPOOL: Option<&str> = option_env!("PROBE_EXTERNAL_SPOOL");

/// The plate started: the root file of the same name has none.
const PLATE: u32 = 2;
const PLATE_GCODE: &str = "Metadata/plate_2.gcode";
/// States the printer may be in for the probe to start a job.
const STARTABLE: [&str; 3] = ["IDLE", "FINISH", "FAILED"];
/// How long the probe watches for the print to start, and for the stop to take.
const WATCH_CAP: Duration = Duration::from_secs(15 * 60);
const STOP_WATCH: Duration = Duration::from_secs(120);
/// The largest dialog buffer the probe asks for, and the heap it leaves beside it (as in #724).
const DIALOG_BUF_MAX: usize = 256 * 1024;
const HEAP_HEADROOM: usize = 56 * 1024;
/// A telemetry read ends after this long with no event, or after `DRAIN_CAP` in all.
const QUIET: Duration = Duration::from_secs(3);
const DRAIN_CAP: Duration = Duration::from_secs(20);
/// The client runs on its own thread: the main task's 8 KB stack (`sdkconfig.defaults`) is too
/// small for a `PrinterClient` (`.claude/rules/io-esp-idf.md`). The run future itself is boxed.
const WORKER_STACK: usize = 48 * 1024;

type Client = PrinterClient<
    EspIdfTcpStream,
    EspIdfTlsConnector,
    EspIdfRawStreamFactory,
    EspIdfTimer,
    EspIdfTcpStream,
    EspIdfTlsConnector,
    EspIdfRawStreamFactory,
    EspIdfTimer,
>;

fn heap(label: &str) {
    // SAFETY: plain reads of the allocator's counters.
    let (free, largest) = unsafe {
        (
            sys::esp_get_free_heap_size(),
            sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT),
        )
    };
    log::info!("heap {label}: free {free} B, largest block {largest} B");
}

/// A zeroed buffer of `len` bytes, or why it couldn't be had.
fn buffer(len: usize) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    buf.try_reserve_exact(len)
        .map_err(|e| format!("could not allocate a {len}-byte buffer: {e}"))?;
    buf.resize(len, 0);
    Ok(buf)
}

/// A JSON string or number field's value from a raw payload, as text.
fn json_field<'a>(payload: &'a [u8], key: &str) -> Option<&'a str> {
    let s = core::str::from_utf8(payload).ok()?;
    let pat = format!("\"{key}\":");
    let rest = s[s.find(&pat)? + pat.len()..].trim_start();
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => rest.split(|c: char| !c.is_ascii_digit() && c != '-').next(),
    }
}

/// Replaces the file's name and stem in text bound for the transcript.
struct Redact {
    name: String,
    stem: String,
}

impl Redact {
    fn new(name: &str) -> Self {
        let stem = name
            .strip_suffix(".gcode.3mf")
            .or_else(|| name.strip_suffix(".3mf"))
            .unwrap_or(name);
        Self {
            name: String::from(name),
            stem: String::from(stem),
        }
    }

    fn apply(&self, text: &str) -> String {
        let out = text.replace(&self.name, "<name>");
        if self.stem.len() >= 3 {
            out.replace(&self.stem, "<stem>")
        } else {
            out
        }
    }
}

/// The job fields watched in telemetry, as last reported.
#[derive(Default, Clone, PartialEq)]
struct Job {
    gcode_state: Option<String>,
    mc_print_stage: Option<String>,
    layer_num: Option<i32>,
    total_layers: Option<i32>,
    gcode_file: Option<String>,
    subtask_name: Option<String>,
    plate_idx: Option<i32>,
    print_error: Option<u32>,
    hms: Vec<String>,
}

impl Job {
    /// Takes in what a report carries; a field the report leaves out keeps its value.
    fn update(&mut self, event: &TelemetryEvent) {
        let Some(print) = event.report().and_then(|r| r.print.as_deref()) else {
            return;
        };
        macro_rules! take {
            ($field:ident) => {
                if print.$field.is_some() {
                    self.$field = print.$field.clone();
                }
            };
        }
        take!(gcode_state);
        take!(mc_print_stage);
        take!(layer_num);
        take!(total_layers);
        take!(gcode_file);
        take!(subtask_name);
        take!(plate_idx);
        take!(print_error);
        if let Some(hms) = &print.hms {
            self.hms = hms.iter().map(|h| format!("{h:?}")).collect();
        }
    }

    fn describe(&self, redact: &Redact) -> String {
        redact.apply(&format!(
            "gcode_state {:?}, mc_print_stage {:?}, layer {:?}/{:?}, gcode_file {:?}, subtask_name {:?}, plate_idx {:?}, print_error {:?}, hms {:?}",
            self.gcode_state,
            self.mc_print_stage,
            self.layer_num,
            self.total_layers,
            self.gcode_file,
            self.subtask_name,
            self.plate_idx,
            self.print_error,
            self.hms
        ))
    }

    fn state(&self) -> &str {
        self.gcode_state.as_deref().unwrap_or("")
    }

    fn has_error(&self) -> bool {
        self.print_error.is_some_and(|e| e != 0)
    }
}

/// What a telemetry read saw of the start command.
#[derive(Default)]
struct Echo {
    outcome: Option<String>,
    url: Option<String>,
    file: Option<String>,
    result: Option<String>,
    reason: Option<String>,
}

/// Reads one event, logging a job change and the start's echo; `None` when nothing came.
async fn read_one(
    printer: &mut Client,
    job: &mut Job,
    redact: &Redact,
    watch: Option<&CommandHandle>,
    echo: &mut Echo,
) -> Result<bool, String> {
    let event = match printer.poll_telemetry().await {
        Ok(event) => event,
        Err(bambino::Error::Network(bambino::io::SocketError::TimedOut)) => return Ok(false),
        Err(e) => return Err(format!("poll_telemetry failed: {e:?}")),
    };
    if let TelemetryEvent::Command(res, raw) = &event {
        if watch.is_some_and(|w| *w == res.handle) {
            let payload = raw
                .as_ref()
                .map(|m| m.payload.as_slice())
                .unwrap_or_default();
            let field = |k| json_field(payload, k).map(|v| redact.apply(v));
            echo.outcome = Some(format!("{:?}", res.outcome));
            echo.url = field("url");
            echo.file = field("file");
            echo.result = field("result");
            echo.reason = field("reason");
            log::info!(
                "project_file echo: outcome {:?}, url {:?}, file {:?}, result {:?}, reason {:?}",
                echo.outcome,
                echo.url,
                echo.file,
                echo.result,
                echo.reason
            );
        }
    }
    let before = job.clone();
    job.update(&event);
    if *job != before {
        log::info!("job: {}", job.describe(redact));
    }
    Ok(true)
}

/// Reads telemetry until `QUIET` passes with no event, or `DRAIN_CAP`.
async fn settle(
    printer: &mut Client,
    timer: &EspIdfTimer,
    job: &mut Job,
    redact: &Redact,
) -> Result<(), String> {
    let started = Instant::now();
    let mut echo = Echo::default();
    while started.elapsed() < DRAIN_CAP {
        match select(
            Box::pin(read_one(printer, job, redact, None, &mut echo)),
            Box::pin(timer.sleep(QUIET)),
        )
        .await
        {
            Either::First(result) => {
                result?;
            }
            Either::Second(_) => break,
        }
    }
    Ok(())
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
        EspIdfTlsConnector::unverified(),
        EspIdfRawStreamFactory,
        identity,
    )
    .with_timer(client_timer)
    .with_ftps(
        EspIdfTlsConnector::unverified(),
        EspIdfRawStreamFactory,
        ftps_timer,
    );

    let name = path.rsplit('/').next().unwrap_or(path);
    let redact = Redact::new(name);
    let mut job = Job::default();

    // 1. MQTT, and a state that allows a start.
    heap("before MQTT connect");
    printer
        .connect_mqtt()
        .await
        .map_err(|e| format!("connect_mqtt: {e:?}"))?;
    printer
        .request_pushall()
        .await
        .map_err(|e| format!("request_pushall: {e:?}"))?;
    settle(&mut printer, &timer, &mut job, &redact).await?;
    results.push((String::from("state before"), job.describe(&redact)));
    if !STARTABLE.contains(&job.state()) {
        return Err(format!(
            "gcode_state is {:?}, not one of {STARTABLE:?}: the printer isn't idle, so nothing was started",
            job.gcode_state
        ));
    }

    // 2. Both rows.
    let started = Instant::now();
    let listing = printer
        .list_files(FileKind::Model)
        .await
        .map_err(|e| format!("list_files failed: {e:?}"))?;
    let root_path = format!("/{name}");
    let find = |p: &str| listing.files.iter().find(|f| f.path() == p).cloned();
    let cache_row: Option<PrinterFile> = find(path);
    let root_row: Option<PrinterFile> = find(&root_path);
    let listed = format!(
        "{} print files in {} ms; /cache row {}; root row {}",
        listing.files.len(),
        started.elapsed().as_millis(),
        cache_row
            .as_ref()
            .map_or(String::from("MISSING"), |f| format!(
                "{} ({} B)",
                redact.apply(f.path()),
                f.size
            )),
        root_row
            .as_ref()
            .map_or(String::from("MISSING"), |f| format!(
                "{} ({} B)",
                redact.apply(f.path()),
                f.size
            )),
    );
    log::info!("list_files: {listed}");
    results.push((String::from("list_files"), listed));
    drop(listing);
    let (Some(cache_row), Some(_root_row)) = (cache_row, root_row) else {
        return Err(String::from(
            "the card needs both the /cache file and a root file of the same name",
        ));
    };

    // 3. Plate 2's filaments, and where they come from.
    // SAFETY: a plain read of the allocator's counters.
    let largest = unsafe { sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT) };
    let len = DIALOG_BUF_MAX.min(largest.saturating_sub(HEAP_HEADROOM));
    let mut buf = buffer(len)?;
    let filaments = {
        let read = printer
            .read_print_dialog(&cache_row, &mut buf)
            .await
            .map_err(|e| format!("read_print_dialog of the /cache file failed: {e:?}"))?;
        let plates = read.gcode_plates.clone().unwrap_or_default();
        let sliced_for = read.sliced_for();
        results.push((
            String::from("/cache file"),
            format!("plates with G-code {plates:?}, sliced for {sliced_for:?}"),
        ));
        if !plates.contains(&PLATE) {
            return Err(format!(
                "the /cache file has no G-code for plate {PLATE} (plates {plates:?}): use a two-plate file"
            ));
        }
        read.plate_filaments(PLATE)
            .map_err(|e| format!("plate {PLATE} filaments: {e:?}"))?
    };
    drop(buf);
    for f in &filaments.filaments {
        log::info!(
            "plate {PLATE} filament {}: {} {} preset {:?}",
            f.id,
            f.filament_type,
            f.color,
            f.tray_info_idx
        );
    }

    // 4. The job, and the request it becomes.
    let mut config = PrintJobConfig::for_file(&cache_row, PLATE_GCODE)
        .map_err(|e| format!("for_file refused the /cache row: {e:?}"))?;
    if EXTERNAL_SPOOL == Some("1") {
        config = config.external_spool();
        results.push((String::from("material"), String::from("external spool")));
    } else {
        let mapping = printer.derive_ams_mapping(&filaments);
        let unmatched: Vec<u32> = mapping.unmatched().map(|m| m.filament_id).collect();
        if !unmatched.is_empty() {
            return Err(format!(
                "filaments {unmatched:?} of plate {PLATE} match no loaded AMS tray: load them, or set PROBE_EXTERNAL_SPOOL=1"
            ));
        }
        results.push((
            String::from("material"),
            format!("AMS mapping2 {:?}", mapping.mapping2()),
        ));
        config = config.with_ams_mapping_result(mapping);
    }
    let request = ProjectFileRequest::from_config(&config, 1u64, printer.model());
    let sent = format!(
        "url {:?}, file {:?}, param {:?} (expected url \"ftp://cache/<name>\", file \"<name>\")",
        redact.apply(&request.print.url),
        redact.apply(&request.print.file),
        request.print.param
    );
    log::info!("project_file request: {sent}");
    results.push((String::from("request"), sent));

    // 5. Start, and the echo.
    let started = Instant::now();
    let handle = match printer.start_print(&config).await {
        Ok(handle) => handle,
        Err(e) => {
            return Err(format!(
                "start_print refused before publishing after {} ms (a failure of the FTPS read of /cache, or a bambino check): {e:?}",
                started.elapsed().as_millis()
            ));
        }
    };
    results.push((
        String::from("start_print"),
        format!(
            "published after {} ms (includes the FTPS sliced-for read), seq {}",
            started.elapsed().as_millis(),
            handle.sequence_id()
        ),
    ));

    // 6. Watch the start.
    let mut echo = Echo::default();
    let watching = Instant::now();
    let verdict = loop {
        if watching.elapsed() > WATCH_CAP {
            break format!("NOT STARTED within {} min", WATCH_CAP.as_secs() / 60);
        }
        // A failed read still goes on to the stop below: the printer may be heating.
        if let Err(e) = read_one(&mut printer, &mut job, &redact, Some(&handle), &mut echo).await {
            break format!("WATCH ENDED: {e}");
        }
        if job.has_error() {
            break format!("PRINT ERROR {:?}", job.print_error);
        }
        if job.state() == "FAILED" {
            break String::from("FAILED state");
        }
        if job.state() == "RUNNING" && job.layer_num.is_some_and(|l| l >= 1) {
            break format!(
                "RUNNING, layer {:?} after {} s",
                job.layer_num,
                watching.elapsed().as_secs()
            );
        }
    };
    log::info!("start: {verdict}");
    results.push((
        String::from("echo"),
        format!(
            "outcome {:?}, url {:?}, file {:?}, result {:?}, reason {:?}",
            echo.outcome, echo.url, echo.file, echo.result, echo.reason
        ),
    ));
    results.push((String::from("start"), verdict));
    results.push((String::from("job at the verdict"), job.describe(&redact)));

    // 7. Stop, unless asked not to.
    if LET_IT_PRINT == Some("1") {
        results.push((
            String::from("stop"),
            String::from("not sent (PROBE_LET_IT_PRINT=1)"),
        ));
    } else {
        match printer.stop_print().await {
            Ok(_) => {
                let stopping = Instant::now();
                while stopping.elapsed() < STOP_WATCH && job.state() == "RUNNING" {
                    if let Err(e) = read_one(&mut printer, &mut job, &redact, None, &mut echo).await {
                        log::warn!("after the stop: {e}");
                        break;
                    }
                }
                results.push((
                    String::from("stop"),
                    format!(
                        "sent; state {:?} after {} s",
                        job.gcode_state,
                        stopping.elapsed().as_secs()
                    ),
                ));
            }
            Err(e) => results.push((String::from("stop"), format!("FAILED {e:?}"))),
        }
    }
    heap("at the end");
    printer.disconnect_ftps().await;
    printer.disconnect_mqtt().await;
    Ok(())
}

fn main() {
    sys::link_patches();
    let _logger = esp_idf_svc::log::init_from_esp_idf();

    log::info!("esp32-hw-probe: start a listed /cache file on a P1S (#765)");

    let (Some(access_code), Some(path)) = (ACCESS_CODE, FTPS_PATH) else {
        log::error!(
            "STOPPED: set PROBE_ACCESS_CODE and PROBE_FTPS_PATH (the /cache file) in esp32-hw-probe/.env, rebuild and flash."
        );
        park();
    };
    if !path.starts_with("/cache/") || path[7..].contains('/') {
        log::error!("STOPPED: set PROBE_FTPS_PATH to a file directly in /cache/, rebuild and flash.");
        park();
    }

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

    log::info!("============ start a listed /cache file on a P1S (#765) ============");
    for (step, result) in &results {
        log::info!("  {step}: {result}");
    }
    log::info!("====================================================================");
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
