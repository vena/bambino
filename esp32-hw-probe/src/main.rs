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
//! 4. `PrintJobConfig::for_file(&cache_row, "Metadata/plate_2.gcode")`. With
//!    `PROBE_SKIP_MODEL_READ=1` the job carries the file's sliced-for id, so `start_print` doesn't
//!    stream the file over FTPS just before publishing; FTPS is closed and the card left idle for
//!    `QUIET_BEFORE_START` first. Then the `project_file`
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
//! **Controls added after the first runs** (all optional, read with `option_env!`):
//! `PROBE_SKIP_MODEL_READ=1` supplies the file's sliced-for id so `start_print` reads nothing over
//! FTPS, then closes FTPS and leaves the card idle for `QUIET_BEFORE_START`. With it,
//! `PROBE_THREE_SLASH=1` sends `ftp:///<path>`, `PROBE_URL_SWEEP=1` tries `ftp://sdcard/...`,
//! `ftp:///sdcard/...` and four `file://` paths in turn (clearing each error) until one starts,
//! and `PROBE_FILE_URL=1` sends `file:///sdcard<listed path>`. `PROBE_PLATE=<n>` starts plate `n`.
//! A root file of the same name is optional. The watch ignores a FAILED state or `print_error`
//! left over from before the start.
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
use bambino::client::StorageKind;
use bambino::mqtt::{JobFileLocation, PrintJobConfig, ProjectFileRequest};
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
/// `1` to supply the file's sliced-for id to the job, so `start_print` doesn't read the file over
/// FTPS just before it publishes; the probe then also closes FTPS and waits `QUIET_BEFORE_START`.
const SKIP_MODEL_READ: Option<&str> = option_env!("PROBE_SKIP_MODEL_READ");
/// `1` to send the url as `ftp:///cache/<name>` (empty host, absolute path) instead of
/// `ftp://cache/<name>`. Needs `PROBE_SKIP_MODEL_READ=1`: the job filename gains a leading `/`,
/// which `start_print`'s own model read would prefix with another.
const THREE_SLASH: Option<&str> = option_env!("PROBE_THREE_SLASH");
/// `1` to try `SWEEP` url forms in turn instead of `for_file`'s, stopping at the first that starts.
/// Needs `PROBE_SKIP_MODEL_READ=1`.
const URL_SWEEP: Option<&str> = option_env!("PROBE_URL_SWEEP");
/// How long a sweep candidate gets to raise an error or start, and for its error to clear.
const CANDIDATE_WATCH: Duration = Duration::from_secs(30);
const CLEAR_WATCH: Duration = Duration::from_secs(15);
/// With `PROBE_SKIP_MODEL_READ=1`, how long the link to the card stays idle before the start.
const QUIET_BEFORE_START: Duration = Duration::from_secs(30);

/// The plate started: the root file of the same name has none.
const DEFAULT_PLATE: u32 = 2;
/// The plate to start, when not the default: `PROBE_PLATE=1` for a one-plate file.
const PLATE_ENV: Option<&str> = option_env!("PROBE_PLATE");
/// `1` to send `file:///sdcard<listed path>` instead of `for_file`'s url. Needs `PROBE_SKIP_MODEL_READ=1`.
const FILE_URL: Option<&str> = option_env!("PROBE_FILE_URL");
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

/// Reads telemetry for up to `limit`, stopping early once `done` holds.
async fn watch_until(
    printer: &mut Client,
    timer: &EspIdfTimer,
    job: &mut Job,
    redact: &Redact,
    handle: Option<&CommandHandle>,
    echo: &mut Echo,
    limit: Duration,
    done: impl Fn(&Job) -> bool,
) -> Result<bool, String> {
    let started = Instant::now();
    while started.elapsed() < limit {
        if done(job) {
            return Ok(true);
        }
        let left = limit.saturating_sub(started.elapsed());
        if let Either::First(result) = select(
            Box::pin(read_one(printer, job, redact, handle, echo)),
            Box::pin(timer.sleep(left)),
        )
        .await
        {
            result?;
        }
    }
    Ok(done(job))
}

/// Starts `base` under each candidate url in turn; returns the handle of the first that starts.
///
/// A candidate that raises a new `print_error` has it cleared with `clear_print_error` before the
/// next one, so each error is its own. The sweep stops if an error won't clear.
#[allow(clippy::too_many_arguments)]
async fn sweep(
    printer: &mut Client,
    timer: &EspIdfTimer,
    job: &mut Job,
    redact: &Redact,
    base: &PrintJobConfig,
    name: &str,
    results: &mut Vec<(String, String)>,
) -> Result<Option<CommandHandle>, String> {
    // An error left over from an earlier start would hide a candidate raising the same code.
    if job.has_error() {
        let code = job.print_error;
        printer
            .clear_print_error()
            .await
            .map_err(|e| format!("clearing the standing error {code:?} failed: {e:?}"))?;
        let mut ignored = Echo::default();
        let cleared =
            watch_until(printer, timer, job, redact, None, &mut ignored, CLEAR_WATCH, |j| {
                !j.has_error()
            })
            .await?;
        results.push((
            String::from("standing error before the sweep"),
            format!("{code:?}, cleared: {cleared}"),
        ));
        if !cleared {
            return Err(String::from("the standing print_error didn't clear"));
        }
    }
    let external = JobFileLocation::DevicePath(StorageKind::External);
    let candidates = [
        (JobFileLocation::Card, format!("sdcard/cache/{name}")),
        (JobFileLocation::Card, format!("/sdcard/cache/{name}")),
        (external.clone(), format!("/sdcard/cache/{name}")),
        (external.clone(), format!("/mnt/sdcard/cache/{name}")),
        (external.clone(), format!("/media/usb0/cache/{name}")),
        (external, format!("/cache/{name}")),
    ];
    for (n, (location, job_filename)) in candidates.into_iter().enumerate() {
        let mut config = base.clone();
        config.file_location = location;
        config.job_filename = job_filename;
        let url = redact.apply(
            &ProjectFileRequest::from_config(&config, 1u64, printer.model())
                .print
                .url,
        );
        let label = format!("candidate {} {url}", n + 1);
        log::info!("{label}: starting");
        let state_before = job.gcode_state.clone();
        let error_before = job.print_error;
        let handle = match printer.start_print(&config).await {
            Ok(handle) => handle,
            Err(e) => {
                results.push((label, format!("bambino refused before publishing: {e:?}")));
                continue;
            }
        };
        let mut echo = Echo::default();
        let reacted = watch_until(
            printer,
            timer,
            job,
            redact,
            Some(&handle),
            &mut echo,
            CANDIDATE_WATCH,
            |j| {
                (j.has_error() && j.print_error != error_before)
                    || (j.gcode_state != state_before
                        && !STARTABLE.contains(&j.state()))
            },
        )
        .await?;
        let echoed = format!(
            "echo result {:?} reason {:?} url {:?}",
            echo.result, echo.reason, echo.url
        );
        if !reacted {
            results.push((
                label,
                format!(
                    "no error and no start in {} s (state {:?}); {echoed}",
                    CANDIDATE_WATCH.as_secs(),
                    job.gcode_state
                ),
            ));
            continue;
        }
        if !(job.has_error() && job.print_error != error_before) {
            results.push((
                label,
                format!("STARTED: state {:?}; {echoed}", job.gcode_state),
            ));
            return Ok(Some(handle));
        }
        let code = job.print_error;
        if let Err(e) = printer.clear_print_error().await {
            results.push((label, format!("error {code:?}; clearing it FAILED {e:?}")));
            return Ok(None);
        }
        let mut ignored = Echo::default();
        let cleared = watch_until(
            printer,
            timer,
            job,
            redact,
            None,
            &mut ignored,
            CLEAR_WATCH,
            |j| !j.has_error(),
        )
        .await?;
        results.push((
            label,
            format!(
                "error {code:?} (0x{:08X}); cleared: {cleared}; {echoed}",
                code.unwrap_or(0)
            ),
        ));
        if !cleared {
            results.push((
                String::from("sweep"),
                String::from("STOPPED: the error didn't clear, so later candidates couldn't be told apart"),
            ));
            return Ok(None);
        }
    }
    Ok(None)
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
    let plate: u32 = match PLATE_ENV {
        Some(p) => p
            .parse()
            .map_err(|_| format!("PROBE_PLATE {p:?} isn't a plate number"))?,
        None => DEFAULT_PLATE,
    };
    results.push((String::from("plate"), format!("{plate}")));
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
            .map_or(String::from("none of that name"), |f| format!(
                "{} ({} B)",
                redact.apply(f.path()),
                f.size
            )),
    );
    log::info!("list_files: {listed}");
    results.push((String::from("list_files"), listed));
    drop(listing);
    // A root file of the same name is optional: without one, a printer that ignored the folder
    // would find nothing rather than the wrong file.
    let Some(cache_row) = cache_row else {
        return Err(String::from("PROBE_FTPS_PATH is not among the listed print files"));
    };
    results.push((
        String::from("root file of the same name"),
        String::from(if root_row.is_some() { "present" } else { "none" }),
    ));

    // 3. Plate 2's filaments, and where they come from.
    // SAFETY: a plain read of the allocator's counters.
    let largest = unsafe { sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT) };
    let len = DIALOG_BUF_MAX.min(largest.saturating_sub(HEAP_HEADROOM));
    let mut buf = buffer(len)?;
    let (filaments, sliced_for) = {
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
        if !plates.contains(&plate) {
            return Err(format!(
                "the file has no G-code for plate {plate} (plates {plates:?})"
            ));
        }
        let filaments = read
            .plate_filaments(plate)
            .map_err(|e| format!("plate {plate} filaments: {e:?}"))?;
        (filaments, sliced_for)
    };
    drop(buf);
    for f in &filaments.filaments {
        log::info!(
            "plate {plate} filament {}: {} {} preset {:?}",
            f.id,
            f.filament_type,
            f.color,
            f.tray_info_idx
        );
    }

    // 4. The job, and the request it becomes.
    let plate_gcode = format!("Metadata/plate_{plate}.gcode");
    let mut config = PrintJobConfig::for_file(&cache_row, &plate_gcode)
        .map_err(|e| format!("for_file refused the /cache row: {e:?}"))?;
    if EXTERNAL_SPOOL == Some("1") {
        config = config.external_spool();
        results.push((String::from("material"), String::from("external spool")));
    } else {
        let mapping = printer.derive_ams_mapping(&filaments);
        let unmatched: Vec<u32> = mapping.unmatched().map(|m| m.filament_id).collect();
        if !unmatched.is_empty() {
            return Err(format!(
                "filaments {unmatched:?} of plate {plate} match no loaded AMS tray: load them, or set PROBE_EXTERNAL_SPOOL=1"
            ));
        }
        results.push((
            String::from("material"),
            format!("AMS mapping2 {:?}", mapping.mapping2()),
        ));
        config = config.with_ams_mapping_result(mapping);
    }
    if SKIP_MODEL_READ == Some("1") {
        let id = sliced_for
            .map_err(|e| format!("the file's sliced-for id: {e:?}"))?
            .ok_or_else(|| String::from("the file records no sliced-for id"))?;
        results.push((
            String::from("model check"),
            format!(
                "sliced-for {id:?} supplied, so start_print reads nothing over FTPS; FTPS closed and the card left idle {} s before the start",
                QUIET_BEFORE_START.as_secs()
            ),
        ));
        config = config.sliced_for(Some(id));
        printer.disconnect_ftps().await;
        // Keep reading telemetry meanwhile: a bare sleep would skip the MQTT keep-alive.
        let quiet = Instant::now();
        let mut ignored = Echo::default();
        while quiet.elapsed() < QUIET_BEFORE_START {
            let left = QUIET_BEFORE_START.saturating_sub(quiet.elapsed());
            if let Either::First(result) = select(
                Box::pin(read_one(
                    &mut printer,
                    &mut job,
                    &redact,
                    None,
                    &mut ignored,
                )),
                Box::pin(timer.sleep(left)),
            )
            .await
            {
                result?;
            }
        }
    }
    if FILE_URL == Some("1") {
        if SKIP_MODEL_READ != Some("1") {
            return Err(String::from("PROBE_FILE_URL=1 needs PROBE_SKIP_MODEL_READ=1"));
        }
        config.file_location = JobFileLocation::DevicePath(StorageKind::External);
        config.job_filename = format!("/sdcard{}", cache_row.path());
        results.push((
            String::from("url form"),
            String::from("file:///sdcard<listed path>"),
        ));
    }
    if THREE_SLASH == Some("1") {
        if SKIP_MODEL_READ != Some("1") {
            return Err(String::from(
                "PROBE_THREE_SLASH=1 needs PROBE_SKIP_MODEL_READ=1",
            ));
        }
        // `from_config` builds `ftp://` + `job_filename`, so a leading `/` gives `ftp:///cache/<name>`.
        config.job_filename = format!("/{}", config.job_filename);
        results.push((
            String::from("url form"),
            String::from("three slashes: ftp:///cache/<name>"),
        ));
    }
    let request = ProjectFileRequest::from_config(&config, 1u64, printer.model());
    let sent = format!(
        "url {:?}, file {:?}, param {:?} (expected url \"ftp://cache/<name>\", or \"ftp:///cache/<name>\" with PROBE_THREE_SLASH=1; file \"<name>\")",
        redact.apply(&request.print.url),
        redact.apply(&request.print.file),
        request.print.param
    );
    log::info!("project_file request: {sent}");
    results.push((String::from("request"), sent));

    // 5. Start, and the echo.
    let handle = if URL_SWEEP == Some("1") {
        if SKIP_MODEL_READ != Some("1") {
            return Err(String::from("PROBE_URL_SWEEP=1 needs PROBE_SKIP_MODEL_READ=1"));
        }
        let base = config.clone();
        match sweep(&mut printer, &timer, &mut job, &redact, &base, name, results).await? {
            Some(handle) => handle,
            None => {
                results.push((String::from("sweep"), String::from("no candidate started")));
                results.push((String::from("job at the end"), job.describe(&redact)));
                printer.disconnect_mqtt().await;
                return Ok(());
            }
        }
    } else {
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
        handle
    };

    // 6. Watch the start.
    let mut echo = Echo::default();
    let watching = Instant::now();
    // What the printer reported before the start: a FAILED or an error left over from an earlier
    // job is not this job's verdict.
    let state_before = job.gcode_state.clone();
    let error_before = job.print_error;
    let mut state_changed = false;
    let verdict = loop {
        if watching.elapsed() > WATCH_CAP {
            break format!("NOT STARTED within {} min", WATCH_CAP.as_secs() / 60);
        }
        // A failed read still goes on to the stop below: the printer may be heating.
        if let Err(e) = read_one(&mut printer, &mut job, &redact, Some(&handle), &mut echo).await {
            break format!("WATCH ENDED: {e}");
        }
        state_changed |= job.gcode_state != state_before;
        if job.has_error() && job.print_error != error_before {
            break format!("PRINT ERROR {:?}", job.print_error);
        }
        if state_changed && job.state() == "FAILED" {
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
                    if let Err(e) = read_one(&mut printer, &mut job, &redact, None, &mut echo).await
                    {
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
    if !path.starts_with('/') || path.ends_with('/') {
        log::error!(
            "STOPPED: set PROBE_FTPS_PATH to an absolute file path, rebuild and flash."
        );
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
