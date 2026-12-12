//! Current investigation: what a P1S does with a `project_file` start that leaves out what the sliced file already records (GitHub issue #770).
//!
//! The printer's own screen starts a card file without being told its plate, AMS mapping or bed
//! type, so the firmware can take them from the file. No source shows whether an MQTT start can ask
//! it to: BambuStudio, bambuddy, ha-bambulab, bambu-printer-manager and open-bamboo-networking all
//! send `param`, and the P1S firmware image is encrypted. This probe sends bambino's own
//! `project_file` request (`ProjectFileRequest::from_config`) with fields removed, one stage per
//! run, chosen with `PROBE_STAGE`:
//!
//! | Stage | Removed from the request |
//! |---|---|
//! | `0` | nothing (the baseline, as `start_print` would send it) |
//! | `1` | `use_ams`, `ams_mapping`, `ams_mapping2` |
//! | `2` | `bed_type` |
//! | `3` | `bed_type` and `param` |
//!
//! Stage 1 on a P1S (`01.10.00.00`), 2026-12-10: accepted (echo `result: success`), RUNNING, then
//! HMS `07FF_2000_0002_0002` and `print_error` `0x07FFC006` at the filament load, `tray_now` `255`
//! throughout: without the AMS fields the printer feeds from the external spool. Stages 2 and 3
//! therefore keep them. Stages 2 and 3 on a one-plate file (its plate 3): both started (RUNNING,
//! 1215 layers, as with `param` named), stopped while heating.
//!
//! `PROBE_MULTI_PLATE=1` accepts a file with several plates, for stage 3: which plate the printer
//! runs without `param`. Each plate's `prediction` and `weight` from `slice_info.config` is
//! logged, to compare with the `mc_remaining_time` the printer reports after the start; the AMS
//! mapping comes from the lowest-numbered plate, or `PROBE_PLATE=<n>` (the stop comes before any
//! tray loads).
//!
//! Stage 3 on a four-plate file, right after the one-plate runs (all of which named plate 3): it
//! ran plate 3 (`mc_remaining_time` 134 min, that plate's prediction). Whether it chose plate 3
//! from the file or reused the previous job's is the next pair: stage 0 with `PROBE_PLATE=2`, then
//! stage 3.
//!
//! **This probe prints for real.** `PROBE_FTPS_PATH` must name a card file with exactly one plate
//! of G-code, sliced for this printer. In order:
//!
//! 1. MQTT connect and `request_pushall()`, then telemetry until quiet. Refuses unless
//!    `gcode_state` is IDLE, FINISH or FAILED.
//! 2. `list_folder` of `PROBE_FTPS_PATH`'s folder; stops if the file isn't listed.
//! 3. `read_print_dialog`: the file must have exactly one G-code plate, and its sliced-for id must
//!    pass `accepts_sliced_for` for this printer (the #657 check `start_print` makes; this probe
//!    publishes raw, so it makes the check itself). The plate's filaments are mapped to the loaded
//!    AMS trays with `derive_ams_mapping`; an unmatched filament stops the run. Stages 1-3 still
//!    build the mapping, so the tray the printer chooses can be compared with it.
//! 4. FTPS closed, and the card left idle `QUIET_BEFORE_START`.
//! 5. The request, with the stage's fields removed, published through `PrinterClient::mqtt()`.
//!    The sent JSON is logged. The `sequence_id` and the shared task id are random in
//!    `[30000, 2^31-1)`, fresh per run (a reused task id is the #1042 continuation trap).
//! 6. Telemetry until `gcode_state` is RUNNING with a `total_layer_num` reported (then `GRACE`
//!    more, for an error raised at once), or `tray_now` leaves its value before the start, or
//!    FAILED, or a new `print_error`, or `NO_REACTION` with no echo and no state change, or
//!    `WATCH_CAP`. The stop therefore comes while the printer heats, before anything is extruded
//!    (stage 1 reached RUNNING about 6 s after the start, and its filament load about 280 s
//!    after). The echo of
//!    the start is logged whole. Every change of `gcode_state`, `mc_print_stage`, `layer_num`,
//!    `total_layer_num`, `gcode_file`, `subtask_name`, `print_error`, HMS, the reported
//!    `ams_mapping` and the AMS `tray_now` is logged.
//! 7. `stop_print`, unless `PROBE_LET_IT_PRINT=1`, then telemetry until the state leaves RUNNING
//!    (or `STOP_WATCH`); a print error still standing is cleared with `clear_print_error`.
//! 8. A summary, then the closing banner.
//!
//! **What to read from it.** Each stage: whether the printer starts, refuses (echo
//! `result`/`reason`, `print_error`), or ignores the request. Stage 3: whether it starts the file's
//! only plate on its own (`gcode_file`, `total_layer_num` against the plate in Bambu Studio) or
//! refuses or wedges. Run the stages in order and stop at the first that misbehaves; stage 3 risks
//! the wedge a `param` naming a missing plate causes (bambuddy #2947).
//!
//! **Running it.** Put a one-plate file sliced for this printer on the card, load its filaments in
//! the AMS, set `PROBE_ACCESS_CODE` and `PROBE_FTPS_PATH` in `.env`, make sure the bed is clear and
//! the printer idle, close other FTPS clients, then:
//!
//! ```sh
//! cd esp32-hw-probe && PROBE_STAGE=2 PROBE_TIMEOUT=1500 ./run-probe.sh 770-stage2.log
//! ```
//!
//! The transcript shows the file's name as `<name>` (and its stem as `<stem>`), never the serial
//! or the access code.
//!
//! Prior investigations are recoverable via `git log -- esp32-hw-probe/src/main.rs`.

use core::time::Duration;
use std::time::Instant;

use bambino::client::{FolderEntry, PrinterClient, PrinterFile, TelemetryEvent};
use bambino::io::esp_idf::{
    EspIdfRawStreamFactory, EspIdfTcpStream, EspIdfTimer, EspIdfTlsConnector,
};
use bambino::io::TimerProvider;
use bambino::mqtt::{PrintJobConfig, ProjectFileRequest};
use bambino::PrinterIdentity;
use embassy_futures::select::{select, Either};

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
/// Which fields to remove: `0` to `3`, see the table above.
const STAGE: Option<&str> = option_env!("PROBE_STAGE");
/// `1` to let the print run on instead of stopping it.
const LET_IT_PRINT: Option<&str> = option_env!("PROBE_LET_IT_PRINT");
/// `1` to accept a file with several plates of G-code: each plate's predicted time is logged, and
/// the AMS mapping is built from the lowest-numbered plate's filaments.
const MULTI_PLATE: Option<&str> = option_env!("PROBE_MULTI_PLATE");
/// With `PROBE_MULTI_PLATE=1`, the plate `param` names and the AMS mapping is built for, instead
/// of the lowest-numbered one.
const PLATE_ENV: Option<&str> = option_env!("PROBE_PLATE");
/// `1` to stop after timing `read_print_dialog` and logging what it returned: nothing is started.
const READ_ONLY: Option<&str> = option_env!("PROBE_READ_ONLY");

/// Each `<plate>` of a `slice_info.config`: its `index`, `prediction` (seconds) and `weight`.
fn plate_predictions(xml: Option<&str>) -> Vec<(String, String, String)> {
    let Some(xml) = xml else {
        return Vec::new();
    };
    let value = |block: &str, key: &str| {
        let pat = format!("key=\"{key}\" value=\"");
        block
            .find(&pat)
            .and_then(|i| block[i + pat.len()..].split('"').next())
            .unwrap_or("?")
            .to_string()
    };
    xml.split("<plate>")
        .skip(1)
        .map(|block| {
            let block = block.split("</plate>").next().unwrap_or(block);
            (
                value(block, "index"),
                value(block, "prediction"),
                value(block, "weight"),
            )
        })
        .collect()
}

/// The keys each stage removes from the request's `print` object.
const STAGE_REMOVALS: [&[&str]; 4] = [
    &[],
    &["use_ams", "ams_mapping", "ams_mapping2"],
    &["bed_type"],
    &["bed_type", "param"],
];
/// After RUNNING with a layer count, how long to keep watching for an error before the stop.
const GRACE: Duration = Duration::from_secs(10);
/// States the printer may be in for the probe to start a job.
const STARTABLE: [&str; 3] = ["IDLE", "FINISH", "FAILED"];
/// How long the link to the card stays idle before the start.
const QUIET_BEFORE_START: Duration = Duration::from_secs(30);
/// How long the probe watches for the print to start, and for the stop to take.
const WATCH_CAP: Duration = Duration::from_secs(15 * 60);
const STOP_WATCH: Duration = Duration::from_secs(120);
const CLEAR_WATCH: Duration = Duration::from_secs(15);
/// With no echo and no change of `gcode_state` for this long, the printer ignored the request.
const NO_REACTION: Duration = Duration::from_secs(120);
/// The task ids the probe draws from: above the client's own counter floor, below `TASK_ID_MAX`.
const ID_FLOOR: u32 = 30_000;
const ID_CEILING: u32 = 2_147_483_647;
/// The longest stretch of an echo payload logged.
const ECHO_LOG_MAX: usize = 2000;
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

/// A fresh task id in `[ID_FLOOR, ID_CEILING)`.
fn fresh_id() -> u64 {
    // SAFETY: `esp_random` has no preconditions; with Wi-Fi up its output is hardware random.
    let r = unsafe { sys::esp_random() };
    u64::from(ID_FLOOR + r % (ID_CEILING - ID_FLOOR))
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

/// The raw MQTT payload an event came from, when it carries one.
fn raw_payload(event: &TelemetryEvent) -> Option<&[u8]> {
    match event {
        TelemetryEvent::Report(_, m) | TelemetryEvent::Unknown(m) => Some(m.payload.as_slice()),
        TelemetryEvent::Command(_, m) => m.as_ref().map(|m| m.payload.as_slice()),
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
    mc_remaining_time: Option<i32>,
    layer_num: Option<i32>,
    total_layers: Option<i32>,
    gcode_file: Option<String>,
    subtask_name: Option<String>,
    print_error: Option<u32>,
    hms: Vec<String>,
    ams_mapping: Vec<i32>,
    tray_now: Option<String>,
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
        take!(mc_remaining_time);
        take!(layer_num);
        take!(total_layers);
        take!(gcode_file);
        take!(subtask_name);
        take!(print_error);
        if let Some(hms) = &print.hms {
            self.hms = hms.iter().map(|h| format!("{h:?}")).collect();
        }
        if !print.ams_mapping.is_empty() {
            self.ams_mapping = print.ams_mapping.clone();
        }
        if let Some(tray_now) = print.ams.as_ref().and_then(|a| a.tray_now.clone()) {
            self.tray_now = Some(tray_now);
        }
    }

    fn describe(&self, redact: &Redact) -> String {
        redact.apply(&format!(
            "gcode_state {:?}, mc_print_stage {:?}, layer {:?}/{:?}, remaining {:?} min, gcode_file {:?}, subtask_name {:?}, print_error {:?}, hms {:?}, ams_mapping {:?}, tray_now {:?}",
            self.gcode_state,
            self.mc_print_stage,
            self.layer_num,
            self.total_layers,
            self.mc_remaining_time,
            self.gcode_file,
            self.subtask_name,
            self.print_error,
            self.hms,
            self.ams_mapping,
            self.tray_now
        ))
    }

    fn state(&self) -> &str {
        self.gcode_state.as_deref().unwrap_or("")
    }

    fn has_error(&self) -> bool {
        self.print_error.is_some_and(|e| e != 0)
    }
}

/// Reads one event, logging a job change and the start's echo; `false` when nothing came.
///
/// `seq` is the start's `sequence_id`; an event whose payload is a `project_file` with that id is
/// the echo, and is logged whole (redacted) and kept in `echo`.
async fn read_one(
    printer: &mut Client,
    job: &mut Job,
    redact: &Redact,
    seq: Option<&str>,
    echo: &mut Option<String>,
) -> Result<bool, String> {
    let event = match printer.poll_telemetry().await {
        Ok(event) => event,
        Err(bambino::Error::Network(bambino::io::SocketError::TimedOut)) => return Ok(false),
        Err(e) => return Err(format!("poll_telemetry failed: {e:?}")),
    };
    if let (Some(seq), Some(payload)) = (seq, raw_payload(&event)) {
        if json_field(payload, "command") == Some("project_file")
            && json_field(payload, "sequence_id") == Some(seq)
        {
            let text = redact.apply(&String::from_utf8_lossy(payload));
            let shown: String = text.chars().take(ECHO_LOG_MAX).collect();
            log::info!("project_file echo: {shown}");
            *echo = Some(shown);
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
    let mut echo = None;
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

/// Reads telemetry for `span`, keeping the MQTT session serviced.
async fn idle_for(
    printer: &mut Client,
    timer: &EspIdfTimer,
    job: &mut Job,
    redact: &Redact,
    span: Duration,
) -> Result<(), String> {
    let started = Instant::now();
    let mut ignored = None;
    while started.elapsed() < span {
        let left = span.saturating_sub(started.elapsed());
        if let Either::First(result) = select(
            Box::pin(read_one(printer, job, redact, None, &mut ignored)),
            Box::pin(timer.sleep(left)),
        )
        .await
        {
            result?;
        }
    }
    Ok(())
}

async fn run(
    access_code: &str,
    path: &str,
    stage: usize,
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
    results.push((
        String::from("stage"),
        format!("{stage}: removes {:?}", STAGE_REMOVALS[stage]),
    ));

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

    // 2. The file's row.
    // `path` is absolute with no trailing slash (checked in `main`), so its folder is
    // everything before the last `/`, or the root when that is empty.
    let folder = match path.rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((folder, _)) => folder,
    };
    let listing = printer
        .list_folder(folder)
        .await
        .map_err(|e| format!("list_folder failed: {e:?}"))?;
    let row: Option<PrinterFile> = listing
        .entries
        .iter()
        .find_map(|entry| match entry {
            FolderEntry::File(f) if f.path() == path => Some(f.clone()),
            _ => None,
        });
    drop(listing);
    let Some(row) = row else {
        return Err(String::from(
            "PROBE_FTPS_PATH is not among the listed print files",
        ));
    };
    results.push((
        String::from("file"),
        format!("{} ({} B)", redact.apply(row.path()), row.size),
    ));

    // 3. One plate, sliced for this printer, and its filaments.
    // SAFETY: a plain read of the allocator's counters.
    let largest = unsafe { sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT) };
    let len = DIALOG_BUF_MAX.min(largest.saturating_sub(HEAP_HEADROOM));
    let mut buf = buffer(len)?;
    let read_started = Instant::now();
    let (plate, filaments, sliced_for, bed) = {
        let read = printer
            .read_print_dialog(&row, &mut buf)
            .await
            .map_err(|e| format!("read_print_dialog failed: {e:?}"))?;
        let timing = format!(
            "{} ms for a {} B file; slice_info.config {}; {} image(s); FTPS session {}",
            read_started.elapsed().as_millis(),
            row.size,
            if read.slice_info_text().is_some() {
                "read (the front didn't answer)"
            } else {
                "not read (the front answered)"
            },
            read.images().count(),
            if printer.is_ftps_connected() {
                "kept (read to the end)"
            } else {
                "ended (stopped early)"
            }
        );
        log::info!("read_print_dialog: {timing}");
        results.push((String::from("read_print_dialog"), timing));
        let plates = read.gcode_plates.clone().unwrap_or_default();
        let sliced_for = read
            .sliced_for()
            .map_err(|e| format!("the file's sliced-for id: {e:?}"))?
            .ok_or_else(|| String::from("the file records no sliced-for id"))?;
        results.push((
            String::from("file contents"),
            format!("plates with G-code {plates:?}, sliced for {sliced_for:?}"),
        ));
        let plate = match plates.as_slice() {
            [only] => *only,
            [first, ..] if MULTI_PLATE == Some("1") => {
                // Which plate the printer runs without `param` is the question; each plate's
                // predicted time is what the printer's `mc_remaining_time` is compared against.
                for (index, prediction, weight) in plate_predictions(read.slice_info_text()) {
                    let line = format!(
                        "plate {index}: prediction {prediction} s ({} min), weight {weight} g",
                        prediction.parse::<u32>().map_or(0, |s| s / 60)
                    );
                    log::info!("{line}");
                    results.push((String::from("plate"), line));
                }
                match PLATE_ENV.map(str::parse::<u32>) {
                    None => *first,
                    Some(Ok(p)) if plates.contains(&p) => p,
                    Some(_) => {
                        return Err(format!(
                            "PROBE_PLATE {PLATE_ENV:?} isn't one of the file's plates {plates:?}"
                        ));
                    }
                }
            }
            _ => {
                return Err(format!(
                    "the file must have exactly one plate of G-code (or set PROBE_MULTI_PLATE=1), and has {plates:?}"
                ));
            }
        };
        let filaments = read
            .plate_filaments(plate)
            .map_err(|e| format!("plate {plate} filaments: {e:?}"))?;
        (plate, filaments, sliced_for, read.bed_type(plate))
    };
    if READ_ONLY == Some("1") {
        for f in &filaments.filaments {
            results.push((
                format!("plate {plate} filament {}", f.id),
                format!(
                    "{} {} preset {:?} nozzle {:?}",
                    f.filament_type, f.color, f.tray_info_idx, f.nozzle_diameter
                ),
            ));
        }
        results.push((String::from("bed type"), format!("{bed:?}")));
        results.push((
            String::from("read only"),
            String::from("PROBE_READ_ONLY=1: nothing was started"),
        ));
        heap("at the end");
        printer.disconnect_mqtt().await;
        return Ok(());
    }
    drop(buf);
    let model = printer.model();
    if !model.quirks().accepts_sliced_for(&sliced_for) {
        return Err(format!(
            "the file was sliced for {sliced_for:?}, which this printer ({model}) doesn't accept: nothing was started"
        ));
    }
    for f in &filaments.filaments {
        log::info!(
            "plate {plate} filament {}: {} {} preset {:?}",
            f.id,
            f.filament_type,
            f.color,
            f.tray_info_idx
        );
    }
    let mapping = printer.derive_ams_mapping(&filaments);
    let unmatched: Vec<u32> = mapping.unmatched().map(|m| m.filament_id).collect();
    if !unmatched.is_empty() {
        return Err(format!(
            "filaments {unmatched:?} of plate {plate} match no loaded AMS tray: load them"
        ));
    }
    results.push((
        String::from("mapping bambino derives"),
        format!("AMS mapping2 {:?}", mapping.mapping2()),
    ));

    // 4. The request, and the stage's removals.
    let plate_gcode = format!("Metadata/plate_{plate}.gcode");
    let config = PrintJobConfig::for_file(&row, &plate_gcode)
        .map_err(|e| format!("for_file refused the row: {e:?}"))?
        .with_ams_mapping_result(mapping);
    let seq = fresh_id();
    let request = ProjectFileRequest::from_config(&config, seq, model);
    let mut value =
        serde_json::to_value(&request).map_err(|e| format!("serialising the request: {e}"))?;
    let print = value
        .get_mut("print")
        .and_then(|p| p.as_object_mut())
        .ok_or_else(|| String::from("the request has no print object"))?;
    let mut removed = Vec::new();
    for key in STAGE_REMOVALS[stage] {
        if print.remove(*key).is_some() {
            removed.push(*key);
        }
    }
    let seq_text = print
        .get("sequence_id")
        .and_then(|s| s.as_str())
        .map(String::from)
        .ok_or_else(|| String::from("the request has no string sequence_id"))?;
    let bytes = serde_json::to_vec(&value).map_err(|e| format!("serialising the request: {e}"))?;
    let sent = redact.apply(&String::from_utf8_lossy(&bytes));
    log::info!("project_file to send (removed {removed:?}): {sent}");
    results.push((String::from("removed"), format!("{removed:?}")));
    results.push((String::from("sent"), sent));

    printer.disconnect_ftps().await;
    idle_for(&mut printer, &timer, &mut job, &redact, QUIET_BEFORE_START).await?;
    if !STARTABLE.contains(&job.state()) {
        return Err(format!(
            "gcode_state became {:?} while waiting: nothing was started",
            job.gcode_state
        ));
    }

    // 5. Start.
    let state_before = job.gcode_state.clone();
    let error_before = job.print_error;
    printer
        .mqtt()
        .await
        .map_err(|e| format!("mqtt(): {e:?}"))?
        .publish_command(&bytes, &timer)
        .await
        .map_err(|e| format!("publish failed: {e:?}"))?;
    log::info!("published, sequence_id {seq_text}");

    // 6. Watch.
    let mut echo = None;
    let watching = Instant::now();
    let mut state_changed = false;
    let tray_before = job.tray_now.clone();
    let mut running_since: Option<Instant> = None;
    let verdict = loop {
        if watching.elapsed() > WATCH_CAP {
            break format!("NOT STARTED within {} min", WATCH_CAP.as_secs() / 60);
        }
        if !state_changed && echo.is_none() && watching.elapsed() > NO_REACTION {
            break format!(
                "IGNORED: no echo and no change of gcode_state in {} s",
                NO_REACTION.as_secs()
            );
        }
        let left = WATCH_CAP.saturating_sub(watching.elapsed());
        let read = select(
            Box::pin(read_one(
                &mut printer,
                &mut job,
                &redact,
                Some(&seq_text),
                &mut echo,
            )),
            Box::pin(timer.sleep(left.min(QUIET))),
        )
        .await;
        // A failed read still goes on to the stop below: the printer may be heating.
        if let Either::First(Err(e)) = read {
            break format!("WATCH ENDED: {e}");
        }
        state_changed |= job.gcode_state != state_before;
        if job.has_error() && job.print_error != error_before {
            break format!(
                "PRINT ERROR {:?} (0x{:08X})",
                job.print_error,
                job.print_error.unwrap_or(0)
            );
        }
        if state_changed && job.state() == "FAILED" {
            break String::from("FAILED state");
        }
        if job.tray_now != tray_before {
            break format!(
                "TRAY LOADED: tray_now {:?} (was {:?}) after {} s",
                job.tray_now,
                tray_before,
                watching.elapsed().as_secs()
            );
        }
        if running_since.is_none()
            && job.state() == "RUNNING"
            && job.total_layers.is_some_and(|t| t > 0)
        {
            log::info!(
                "RUNNING with {:?} layers after {} s; watching {} s more for an error",
                job.total_layers,
                watching.elapsed().as_secs(),
                GRACE.as_secs()
            );
            running_since = Some(Instant::now());
        }
        if running_since.is_some_and(|t| t.elapsed() >= GRACE) {
            break format!(
                "STARTED: RUNNING, {:?} layers, no error {} s later ({} s after the start)",
                job.total_layers,
                GRACE.as_secs(),
                watching.elapsed().as_secs()
            );
        }
    };
    log::info!("start: {verdict}");
    results.push((
        String::from("echo"),
        echo.clone().unwrap_or_else(|| String::from("none seen")),
    ));
    results.push((String::from("start"), verdict));
    results.push((String::from("job at the verdict"), job.describe(&redact)));

    // 7. Stop, unless asked not to, and clear an error left standing.
    let mut ignored = None;
    if LET_IT_PRINT == Some("1") {
        results.push((
            String::from("stop"),
            String::from("not sent (PROBE_LET_IT_PRINT=1)"),
        ));
    } else if state_changed || job.has_error() {
        match printer.stop_print().await {
            Ok(_) => {
                let stopping = Instant::now();
                while stopping.elapsed() < STOP_WATCH && job.state() == "RUNNING" {
                    if let Err(e) =
                        read_one(&mut printer, &mut job, &redact, None, &mut ignored).await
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
    } else {
        results.push((
            String::from("stop"),
            String::from("not sent: the printer never left its idle state"),
        ));
    }
    if job.has_error() && LET_IT_PRINT != Some("1") {
        let code = job.print_error;
        match printer.clear_print_error().await {
            Ok(_) => {
                idle_for(&mut printer, &timer, &mut job, &redact, CLEAR_WATCH).await?;
                results.push((
                    String::from("clear error"),
                    format!("{code:?}; standing afterwards: {:?}", job.print_error),
                ));
            }
            Err(e) => results.push((String::from("clear error"), format!("FAILED {e:?}"))),
        }
    }
    results.push((String::from("job at the end"), job.describe(&redact)));
    heap("at the end");
    printer.disconnect_mqtt().await;
    Ok(())
}

fn main() {
    sys::link_patches();
    let _logger = esp_idf_svc::log::init_from_esp_idf();

    log::info!("esp32-hw-probe: project_file with fields removed, on a P1S (#770)");

    let (Some(access_code), Some(path)) = (ACCESS_CODE, FTPS_PATH) else {
        log::error!(
            "STOPPED: set PROBE_ACCESS_CODE and PROBE_FTPS_PATH (a one-plate card file) in esp32-hw-probe/.env, rebuild and flash."
        );
        park();
    };
    if !path.starts_with('/') || path.ends_with('/') {
        log::error!("STOPPED: set PROBE_FTPS_PATH to an absolute file path, rebuild and flash.");
        park();
    }
    let Some(stage) = STAGE
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|s| *s < STAGE_REMOVALS.len())
    else {
        log::error!("STOPPED: set PROBE_STAGE to 0, 1, 2 or 3, rebuild and flash.");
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
            if let Err(e) = block_on(Box::pin(run(access_code, path, stage, &mut results))) {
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

    log::info!("============ project_file with fields removed (#770) ============");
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
