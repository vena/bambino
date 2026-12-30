# bambino

Async Rust library for talking to Bambu Lab 3D printers over your local network. No Bambu Cloud, just direct MQTT, FTPS, file tunnel and camera access from one codebase that compiles to desktop, ESP32 (ESP-IDF), and bare-metal (Embassy) targets.

This project is still in development. The API may radically change from commit to commit.

**🤖 DISCLOSURE:** This was built with heavy assistance from AI. This exists because I wanted it for a personal project, and I barely know Rust! 3D printers are expensive and deal with [high temperatures](#safety-notice), so bear this in mind before you unleash my slop upon your baby. 

This project is not affiliated with or supported by Bambu Lab.

Huge shout-out to the projects in [Acknowledgements](#acknowledgements), without which I wouldn't have gotten far.

## What it does

- **Discovery**: find printers on your LAN via SSDP (ports 2021/1990)
- **MQTT control**: connect to the printer's local broker (port 8883), send commands, receive telemetry
- **File transfer**: implicit FTPS (port 990) for listing, uploading, downloading, and managing files on the SD card
- **Internal storage**: the port-6000 file tunnel newer printers (X1, X2D, H2, H3C, P2S, P3C) serve, for listing, uploading, downloading and deleting files on internal storage as well as the SD card, and reading the running job's files without knowing where the job is stored
- **Camera**: binary JPEG streaming client (port 6000, A1/P1 series, A2L); RTSPS helpers for proxy integration and timestamp correction (port 322, X1/X2D/H2/H3C/P2S/P3C)
- **Model quirks**: per-model differences handled polymorphically: FTPS TLS requirements, fan step resolution, Z-axis homing safety, door sensors, camera protocols, nozzle counts (single/IDEX/tool changer), temperature limits, and chamber heater capabilities

## Two levels of API

`PrinterClient` is the high-level interface and the entry point for every channel: it wraps MQTT (and optionally FTPS, the JPEG "chamber image" camera, and the file tunnel), routes each file call to the file tunnel or FTPS by printer and storage, and applies model-aware safety checks: temperature clamping to hardware limits in the typed setters, raw G-code rejected when it homes unsafely or targets a heater past its limit, chamber heater capability guards, fan routing to the right controller, and automatic K-profile priming. Most users should start here.

Its camera channel is the binary JPEG "chamber image" stream on port 6000 (A1, P1 series, A2L). The RTSPS video on port 322 (X1, X2D, H2, H3C, P2S, P3C) is left to the consumer: this crate provides URL, proxy and timestamp helpers for it but no RTSP client or video decoding (see [Camera](#camera)).

For advanced use cases, `PrinterClient::mqtt().await?`, `ftps().await?`, `camera().await?` and `file_tunnel().await?` provide direct access to the underlying `MqttClient`, `FtpsClient`, `BinaryCameraStream` and `FileTunnel`, auto-connecting if needed. Use `mqtt()` to send custom MQTT payloads, manage zombie detection, or inspect in-flight state. Note that these clients bypass `PrinterClient`'s model-aware safety checks and its storage routing: a raw payload skips the safety checks, and an upload through `ftps()` or `file_tunnel()` skips the sliced-for-model check.

The underlying modules (`mqtt`, `ftps`, `file_tunnel`, `discovery`, `camera`) are also public if you need direct protocol access. They are lower-level building blocks and do none of `PrinterClient`'s routing or checking; useful for custom integrations, firmware exploration, or when `PrinterClient` doesn't cover your use case.

## Quick start

Not on crates.io yet, depend on it from GitHub:

```toml
[dependencies]
bambino = { git = "https://github.com/vena/bambino" }
```

### Discover printers

```rust
use bambino::discovery::discover;
use std::time::Duration;

// Allow at least 20s. The P1S answers no M-SEARCH and is found only through its NOTIFY
// advertisements (~10.1s apart on port 2021, with some in between on 1990), so a shorter
// window can come back empty.
let printers = discover(Duration::from_secs(20)).await?;

for p in &printers {
    println!("{} ({:?}) at {}", p.name, p.model, p.ip);
}
```

Use `discover_with` instead when printers should appear as they answer — it runs the
same sweep and returns the same `Vec`, but also hands each unique printer to a callback the
moment it is found, so a picker need not wait out the full window:

```rust
let printers = discover_with(
    Duration::from_secs(20),
    |p| println!("found {} at {}", p.name, p.ip),
).await?;
```

`discover` and `discover_with` are the tokio shorthands for the generic `discover_devices` and
`discover_devices_with`, which take the UDP socket and timer types for other backends.
`SsdpDevice::ip` is an `IpAddr`: a LOCATION header whose host isn't an IP literal is dropped.

### Connect

```rust
use bambino::client::PrinterClient;
use bambino::identity::PrinterIdentity;
use bambino::io::TlsVersions;
use bambino::io::tokio::{TokioRawStreamFactory, TokioTlsConnector, TokioTimer};

// Printer certs chain to BBL's private CA, absent from OS trust stores;
// skip verification unless you can supply that CA (see "TLS configuration")
let tls = TokioTlsConnector::unverified(TlsVersions::Default);

// `new` derives the model from the serial prefix; chain `.with_model(model)` to
// override that.
let identity = PrinterIdentity::new(ip, serial, access_code);
let model = identity.model;
let mut printer = PrinterClient::new(tls, TokioRawStreamFactory, identity)
    .with_timer(TokioTimer::new())
    .with_connect_timeout(Some(Duration::from_secs(5))); // None disables the timeout

// MQTT connects lazily on first use, or eagerly:
let access = printer.connect_mqtt().await?;
println!("{access}"); // whether the printer accepts commands: see below
```

**Read-only printers.** With Developer Mode off, current firmware refuses most control commands. Status, files and the camera still work. bambino tells you with a `ControlAccess`, whose `Display` text you can show to a user:

- `Full`: Developer Mode is on.
- `ReadOnly(reason)`: Developer Mode is off, so commands would have to be signed. Turning it on at the printer fixes that.
- `Unknown`: the printer hasn't shown which yet. Most printers say so in their first full report, so this is common right after connecting.

P1 and A1 printers never report the mode. `connect_mqtt()` and `connect_all()` ask them with a harmless query, which needs `.with_timer()` and adds about a second if the printer doesn't answer. On a client that connects lazily, the access stays `Unknown` until the printer accepts or refuses a command. If you know the mode, set it with `.with_developer_mode_override(Some(true))`; that also skips the query.

The two connect methods return the first value, and `poll_telemetry()` delivers each change as `TelemetryEvent::ControlAccess`. A reconnect starts over at `Unknown`. bambino sends commands whatever the access is.

**Connecting more than one channel.** `connect_all()` overlaps the three TLS handshakes instead of running them one after another. On an ESP32-C6 against a P1S, that took a three-channel connect from ~3.9s to ~2.5s:

```rust
let outcome = printer.connect_all().await;

if let Some(Err(e)) = outcome.camera {
    log::warn!("camera unavailable: {e}");  // MQTT and FTPS may still be up
}
```

It dials only the channels you configured, and skips the camera on RTSPS models. Each channel reports its own result; `None` means it wasn't attempted.

It costs about 4x the stack of connecting individually (~20 KB against ~5 KB), because all three handshakes are live at once. Check that against your task stack on Embassy.

**Working on more than one channel at once.** Every `PrinterClient` method takes `&mut self`, so one channel's work waits for another's. `printer.channels()` splits the client into one view per channel, `mqtt`, `file_tunnel` and `ftps`, which borrow different parts of it, so you can drive them together on one task with `join` or `select!`. Making the views opens nothing: each connects when you first call one of its methods. Once they are dropped, `printer` is usable again, with every session they opened.

```rust
use bambino::client::Channels;

let Channels { mut mqtt, mut ftps, .. } = printer.channels();
let download = async { ftps.ftps().await?.download_file_each("/model.3mf", |chunk| sink.write(chunk)).await };
let watch = async {
    loop {
        select! {
            event = mqtt.poll_telemetry() => handle(event?),
            _ = stop_button.wait() => {
                let handle = mqtt.stop_print().await?;  // await the send in full
                return with_timeout(ANSWER_WAIT, mqtt.await_ack(&handle)).await;  // time out the answer instead
            }
        }
    }
};
join(download, watch).await;
```

Polling `mqtt` beside a transfer also keeps the MQTT session alive. Send a stop through the same `mqtt` view you read from, not a second client: its answer then arrives as `TelemetryEvent::Command` in the telemetry you are already reading. The cache stays readable through `mqtt.telemetry()`. `mqtt` carries only connecting, reading and print control; other commands stay on `PrinterClient`.

If you already have a connected `MqttClient` (tests, Embassy), wrap it directly:

```rust
use bambino::client::PrinterClient;

let mut printer = PrinterClient::from_mqtt(mqtt_client, model)
    .with_timer(timer);                       // a real clock also reseeds the sequence ids
printer.request_pushall().await?;             // from_mqtt skips the connect-time pushall
```

A `from_mqtt()` client's FTPS and camera slots are placeholders, so attach connections you made yourself with `.with_attached_ftps(tls, factory, ftps_session)` and `.with_attached_camera(tls, stream)`. To replace a dead MQTT session later, use `printer.attach_mqtt(new_client).await`: it closes the old session and runs the same pushall and reseed a dialled connection gets.

### Send commands

```rust
printer.request_pushall().await?;              // request full state dump
                                               // warning: calling this too often may slow older models!
printer.home_all().await?;                     // bare G28; home_z_only() is refused on bed-on-Z models
printer.set_bed_temperature(60).await?;        // clamped to model max
printer.set_nozzle_temperature(0, 220).await?; // nozzle 0 at 220°C
printer.set_led(LedNode::Chamber, true).await?; // turn on the chamber light
printer.send_gcode("M106 P1 S255").await?;     // rejected if it homes unsafely or exceeds a heater limit; not clamped
```

Every model-level limit is reachable through `printer.quirks()` (a shortcut for `printer.model().quirks()`) — e.g. `printer.quirks().nozzle_temp_max()`. The one exception, `bed_temp_max()`, additionally needs the printer's mains region: `printer.quirks().bed_temp_max(printer.is_220v_power())`.

### Read telemetry

```rust
use bambino::client::TelemetryEvent;

loop {
    match printer.poll_telemetry().await? {
        TelemetryEvent::Report(report, _raw) => {
            // bed_temperatures() -> Option<HeaterTemps>
            if let (Some(print), Some(bed)) = (&report.print, report.bed_temperatures()) {
                println!(
                    "{:?} — bed {}°C/{}°C — {:?}%",
                    print.gcode_state, bed.actual, bed.target, print.mc_percent
                );
            }
        }
        // The outcome of a command this client sent: see "Command outcomes" below
        TelemetryEvent::Command(resolution, _raw) => {
            println!("{}: {:?}", resolution.handle.command(), resolution.outcome);
        }
        // The printer started or stopped accepting commands: see "Read-only printers" above
        TelemetryEvent::ControlAccess(access) => println!("{access}"),
        TelemetryEvent::Unknown(_) => {}
    }
}
```

### Command outcomes

Every command method returns a `CommandHandle` carrying the `sequence_id` the printer echoes back. Each echoing command ends in exactly one `CommandOutcome` — `Accepted`, `Refused` (with the printer's `reason`/`err_code`/`errno`), `NoVerdict`, `TimedOut`, or `ConnectionLost` — delivered through `poll_telemetry()` as `TelemetryEvent::Command`. Keep polling: past 200 undelivered timeouts and disconnects, the oldest are dropped. A script can wait for one instead:

```rust
use bambino::client::CommandOutcome;

let handle = printer.set_led(LedNode::Chamber, true).await?;
match printer.await_ack(&handle).await? {
    CommandOutcome::Refused(refusal) => eprintln!("refused: {:?}", refusal.reason),
    outcome => println!("{outcome:?}"),
}
```

A refusal's `signing_refusal()` is `Some` when the printer refused the command because it wasn't signed (Developer Mode is off).

`Accepted` means the printer *received* the command, not that it did anything: a P1S accepts `set_airduct` without having a damper. The telemetry field that shows each command's effect is tabulated in `reference/03_mqtt_telemetry.md` ("Effect Signals").

> **Timestamps:** printer-stamped time fields in telemetry come from an unsynced clock; see [Timestamps on LAN-mode printers](#timestamps-on-lan-mode-printers).

### Print jobs

```rust
use bambino::client::{ModelCheck, StorageKind};
use bambino::mqtt::PrintJobConfig;

// upload_file refuses a file sliced for another printer model before sending anything, and
// returns the id the file was sliced for.
let file = printer
    .upload_file(StorageKind::External, "job.3mf", &file_bytes[..], ModelCheck::Enforce)
    .await?;

// The task name defaults to the file name without `.gcode.3mf`, the task id to the request's
// own sequence id, and the bed type to `BedType::Auto`; `.subtask_name(..)`, `.subtask_id(..)`
// and `.bed_type(..)` override them.
let config = PrintJobConfig::new(
    &file.name,                     // file on SD card
    "Metadata/plate_1.gcode",       // plate gcode path inside the 3mf
)
// Without this call, start_print reads the id from the printer itself: through the file tunnel
// where the printer serves it, over FTPS where it doesn't (P1 and A1 series).
.sliced_for(file.sliced_for.clone())
// One entry per filament the plate uses, in slicer order. Each value is a flat channel ID
// (`ams_id * 4 + slot_id`, so 0..=15 for standard AMS, 128..=135 for AMS-HT) or -1 for
// "not fed from the AMS". Out-of-range values are folded to -1 with a warning.
.with_ams(vec![0, -1, 1]);
// Or, from a derived mapping: `.with_ams_mapping_result(printer.derive_ams_mapping(&plate))`.
// Or, to print from the external spool: `.external_spool()`.

// Returns the published command's handle and any material-check warnings (see below).
let started = printer.start_print(&config).await?;
```

**A file sliced for another printer model is refused.** Its start G-code is written for that model: an A1 file started on a P1S turned the soft endstops off and commanded X -48.2, 66 mm past anything the P1S's own start G-code commands, and the printer made loud grinding noises (#657). `upload_file` and `start_print` return `Error::ModelMismatch` when the file's `printer_model_id` is not the printer's own or one BambuStudio lists as compatible (the X1 and P1 line accept each other, and so do H2D and H2D Pro), and when the file records none. This is BambuStudio's blocking rule. `ModelCheck::Skip` and `PrintJobConfig::model_unchecked()` override it; don't use them casually. For a `PrintJobConfig` that never says what the file was sliced for, `start_print` reads it from the printer. On a printer with the file tunnel it does so through the tunnel, as BambuStudio does for a file already on the printer (needs `.with_file_tunnel()`); that read is not verified on hardware (#637). On a printer without it (P1 and A1 series) it streams the card file over FTPS: a supported model named at the front of the file answers there, and otherwise the read takes about as long as downloading the file. It refuses the job when the read fails. In that case, read the id from a local copy with `bambino::ftps::project::read_project` and `ProjectReadOptions::sliced_for`, or use `model_unchecked()`.

**Which storages to offer.** `printer.upload_storages()` reports what a printer has now: internal storage from the file tunnel's storage list (`false` without asking on a printer without the tunnel), and external storage's `SdcardState` from telemetry. `accepts(StorageKind)` applies BambuStudio's test for each. For a printer not connected yet, `model.quirks().internal_storage_support(&QuirkContext::empty())` and `external_storage_support()` give the model's answer, with its provenance (`Inferred`/`Assumed`). No source tells a microSD card from a USB stick, so `StorageKind::External` covers both; BambuStudio's send dialog calls the two "External" and "Cache".

Bed leveling and flow calibration run automatically as part of the print (enabled by default in `PrintJobConfig`), and so does **first-layer inspection**: turn it off with `.layer_inspect(false)`. **Timelapse recording is opt-in** on every model: turn it on with `.timelapse(true)`. `.with_ams(..)`, `.with_ams_mapping2(..)`, `.with_ams_mapping_result(..)` and `.external_spool()` set one routing; whichever is called last wins. **`start_print` refuses a job with none of them**, a mapping that maps nothing, a derived result with an unmatched filament, a mapping naming a tray the printer's last report doesn't have, and any job before an AMS report has arrived (poll telemetry first). This follows BambuStudio, whose Send refuses an invalid mapping. **A mapping's materials are checked only on request.** A hand-picked mapping that feeds PETG from a tray of PLA, or from an empty tray, is otherwise sent. `.require_matching_materials(plate_filaments)` makes `start_print` refuse it with `Error::MappingMismatch` (an unmapped filament, a tray the printer doesn't report, an empty tray, or another material in the tray, as BambuStudio's tray picker does) and return the warnings (an external spool set to another type, one spool shared by several kinds of filament, a flat channel that names no single tray) in `PrintStarted::findings`. `printer.check_ams_mapping(&plate_filaments, &config)` returns the same findings without sending. Vibration compensation is off by default on every model, matching BambuStudio, which always sends `vibration_cali: false`; opt in with `.vibration_compensation(true)`. Use the builder methods to change them—they take either a `bool` or a `CalibrationMode` (`Off`/`On`/`Auto`, matching BambuStudio's tri-state encoding):

```rust
use bambino::mqtt::CalibrationMode;

let config = PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode")
    .subtask_name("My Print")
    .bed_leveling(CalibrationMode::Auto) // skip if leveled recently, matching BambuStudio's default
    .flow_calibration(false)
    .timelapse(true); // off unless you ask for it
```

### Standalone calibration

Run calibration routines outside of a print:

```rust
use bambino::client::CalibrationOption;

printer.start_calibration(
    CalibrationOption::BED_LEVELING | CalibrationOption::VIBRATION_COMPENSATION
).await?;
```

Flags the model doesn't run are dropped with a warning, and the call fails with
`Error::ModelMismatch` only if nothing would run at all — the printer acknowledges unsupported
routines as successful and skips them silently, so bambino gates on the quirks engine rather than
trusting the ack.

The call returns when the command is published, not when the routine finishes. Track the run with:

- **`print_progress()`** — `percent` and `remaining_secs`. One aggregate bar across the whole
  sweep, not per routine, so don't try to derive per-routine progress from it.
- **`current_stage()` / `stage_queue()`** on `PrinterTelemetry` — typed `PrintStage` values for
  the routine running now and the queue behind it. `current_stage()` returns `None` outside
  `RUNNING`/`PAUSE`: A1 and P1 firmware reports "printing" while idle, so the raw field is only
  meaningful under that gate.
- A `PrintStage::Idle` mid-run is normal and is **not** completion — the tail of a run has no
  active stage. Use `gcode_state`/`percent` for that.

`print_type` reads `"system"` during a calibration run, which is how you tell one from a print.

The call fails with `Error::InvalidState`, and sends nothing, while the printer reports a print,
another calibration, a filament change or a cold pull. To stop a run, use `cancel_calibration()`:
it sends what `stop_print()` sends, but refuses when the printer reports that a print is running
instead. Both checks read the telemetry received on the current connection, so poll first.

Stage IDs, per-model capture notes, and the rest of the wire detail are in
`reference/03_mqtt_telemetry.md`. To capture a run yourself,
`bambino-cli control <IP> <SERIAL> calibrate <ROUTINES>... --watch` publishes the command and then
streams the report topic as unfiltered NDJSON on stdout until Ctrl+C. Serials and access codes
in that stream (and in `dump`'s) are replaced with `<redacted>` unless `--show-serials` is passed.

### AMS filament control

Both AMS calls take flat positional arguments; the addressing sentinels matter more than the
ordering, so they're spelled out here.

```rust
// change_filament(ams_id, slot_id, curr_temp, tar_temp, extruder_id)
//   ams_id:      0..=3 standard AMS unit · 16 AMS Lite on an A2L · 128..=135 AMS-HT bus ID
//                · 254/255 external spool
//   slot_id:     0..=3 slot within the unit · 254 external-spool load · 255 unload/retract
//   temps:       nozzle current/target in °C; -1 lets the firmware decide
//   extruder_id: Some(0) right/main, Some(1) left/deputy. None on any printer without a
//                Filament Track Switch; on a machine that has one (an H2C), None makes the
//                firmware discard the command in silence.
printer.change_filament(0, 1, -1, -1, None).await?;   // load AMS 0 slot 1, firmware picks temps
printer.change_filament(0, 255, -1, -1, None).await?; // unload whatever AMS 0 has loaded

// Drying is a builder: PrinterClient::dry(ams_id) → DryingCycle → .send().await
//   .temp(°C)                 45..=65 standard, 45..=85 for AMS-HT bus IDs (128..=135).
//                             Out-of-range is REJECTED with Error::InvalidArgument, not
//                             clamped — silently rewriting the value would start a heating
//                             cycle the caller did not ask for.
//   .duration_hours(h)        1..=72, in hours, not minutes. Out-of-range is rejected too.
//   .humidity(%)              target %; 0 = firmware default
//   .rotate_tray(bool)        rotate trays during the cycle
//   .cooling_temp(°C)         cool down to this once drying finishes
//   .filament("PA-CF")        filament type string, for the unit's own display/logic
//   .material(m, unit)        defaults temp/duration/cooling_temp/filament from the
//                             material's row for that unit type (values differ per unit, so a
//                             unit other than the addressed one is refused); an explicit
//                             setter wins in any call order
//   .printing()               take those defaults from the while-printing column
printer
    .dry(0)
    .temp(55)
    .duration_hours(8)
    .rotate_tray(true)
    .cooling_temp(20)
    .filament("PA-CF")
    .send()
    .await?;

// Or let the material table choose:
printer
    .dry(128)
    .material(DryingMaterial::Pa, AmsUnitModel::AmsHt)
    .send()
    .await?;

printer.stop_drying(128).await?;                // ams_id only—every other field is zeroed
```

`DryingCycle::send()` returns `Error::ModelMismatch` in two cases:

- **The printer can't dry remotely:** A1/A1 Mini, P1P/P1S and X1/X1C, and H2D/H2D Pro/H2S/H2C/H3C/P2S/P3C/X2D
  below their minimum firmware. That firmware acks the command and then silently discards it instead of
  driving the AMS heater. `printer.telemetry().supports_ams_remote_drying()` gives the same answer up front.
  `.printer_model_unchecked()` sends the command anyway, for testing such a printer.
- **The unit has no heater:** an external spool, an AMS Lite on an A2L (id `6`/`16`), or a unit
  whose reported type can't dry (the original AMS, AMS Lite).

If `.material()` names a different AMS type than the unit reports, `send()` returns
`Error::InvalidArgument` instead.

While the unit reports a reason it won't dry (busy, filament at the outlet, not enough power), `send()`
returns `Error::DryingBlocked(reason)`, because the firmware would ignore the command. Once a start is
sent, the printer's `success` doesn't prove that the unit dries: call `AmsUnit::drying_start_result()`
on the reports that follow. It returns `Started`, `Refused(reason)` or `Pending`.

### File transfer

Add FTPS to a `PrinterClient` with `.with_ftps(tls, factory)`. The FTPS TLS connector is independent from MQTT's—some models require different TLS settings (e.g. TLS 1.2 only for FTPS data channels). FTPS dials, handshakes, reads and writes are bounded by the client's own timer, so chain `.with_timer()` as well, or they are unbounded. Dropping an FTPS call part-way (a timeout around it, a losing `select!` branch) ends the session; the next FTPS call reconnects.

```rust
use bambino::io::tokio::{TokioTlsConnector, TokioRawStreamFactory};

// Configure FTPS TLS (respecting model-specific requirements)
let ftps_tls = TokioTlsConnector::unverified(model.quirks().ftps_tls_versions());

// The client's timer (`.with_timer(TokioTimer::new())`) also bounds FTPS reads.
let mut printer = printer.with_ftps(ftps_tls, TokioRawStreamFactory);

// ftps() auto-connects on first call
let mut ftp = printer.ftps().await?;
let files = ftp.list_directory("/", printer_now).await?; // printer_now: ftps::CurrentDateTime
ftp.upload_file("/model/print.3mf", &file_bytes).await?;
let data = ftp.download_file("/timelapse/video.mp4").await?;
let free = ftp.get_available_space().await?;
```

To list, download and delete print files and timelapses without working with card paths, use the `PrinterClient` calls. `list_folder` lists one card folder over FTPS, which every model serves; a printer that serves the file tunnel below (with `.with_file_tunnel()` configured) also lists a storage through it, internal storage included, with `tunnel_list_files`. A listed file carries the service it was found on, so `download_file` and `delete_file` follow it:

```rust
use bambino::client::FolderEntry;

let listing = printer.list_folder("/cache").await?; // over FTPS: one folder, as the printer serves it
let files: Vec<_> = listing.entries.iter().filter_map(|entry| match entry {
    FolderEntry::File(file) => Some(file),
    _ => None, // a folder; `FolderEntry` is `#[non_exhaustive]`
}).collect();
let mut out = Vec::new();
printer.download_file(files[0], |chunk| { out.extend_from_slice(chunk); Ok(()) }).await?;
printer.delete_file(files[0]).await?;
```

`download_file` hands each read to the closure, so a file never has to fit in memory. An error from the closure stops the transfer and ends the FTPS session, which the next call reconnects. Likewise, `list_folder_each(path, |entry| ...)` hands each entry to its closure as it is listed, so a listing never has to fit in memory either: keep only the entries you need, such as one page. If it returns an error, discard what the closure already received. A name can appear in two folders, so `file.path()` tells two listed files apart. `list_folder` lists exactly one directory over FTPS as the printer serves it, on every model and for external storage only: each entry is a `FolderEntry::Folder` (name, card path, time) or a `FolderEntry::File(PrinterFile)`, nothing is filtered by extension, it never recurses, and a missing folder is an `Error::FtpReply` with code 550. Pass a folder's `path` back to open it. Print files are in `/cache` and at the card root, timelapses in `/timelapse` with their covers in `/timelapse/thumbnail`, and `printer.read_thumbnail(&file, sink)` reads a timelapse's cover image. `printer.read_plate_images(&file, plate, &mut buf)` reads a print file's plate image, 128×128 thumbnail and pick image from the start of its `.3mf` into your buffer (about 50 KB for one plate); with `None` for `plate`, it takes the plate from a file sliced for exactly one plate and otherwise returns none, and needs room for the front's images of every plate (35 to 40 KB each). `printer.read_print_dialog(&file, &mut buf)` reads a print file once for a print dialog: the plates with G-code, each plate's filaments and the model it was sliced for (`plate_filaments`, `sliced_for`), each plate's bed type (`bed_type`) and each plate's 128×128 thumbnail (`plate_N_small.png`, about 3 KB, against about 15 KB for the 512×512 `plate_N.png`); `read_project` with a `ProjectReadOptions` asks for any part of that, and `ProjectReadOptions::print_dialog().images(PlateSelection::All, ImageKinds::PLATE)` swaps the thumbnails for the larger images (`ImageKinds::NONE` for none). Every member kept is written into `buf` (`model_settings.config` about 16 KB, `slice_info.config` a few KB per plate, the images as above), and the result borrows it; `into_owned()` copies it out. The bed types also cost a transient 32 KiB at the end of `buf`: `project_settings.config` (about 64 KB inflated) isn't kept, only its `curr_bed_type` is scanned out as it inflates. An ESP32-C6 with MQTT and FTPS open had about 85 KB to spare in a measured run. Over FTPS the file is read once and the transfer stops when the last wanted part is in (plates and images alone stop in the first ~50 KB, anything from `slice_info.config` costs about a whole download), which ends the FTPS session. For a progress display or a Cancel button, `read_project_with_progress` calls a closure with the bytes read so far after each chunk; returning `ControlFlow::Break(())` stops the read with `Error::Cancelled`, and the next call works as after any early stop. Stop a read this way, not by dropping its future. To list one storage through the tunnel, never falling back to FTPS, use `printer.tunnel_list_files(kind, storage)` (and `tunnel_list_files_each(kind, storage, |file| ...)`) with a `FileKind` of `Model`, `Timelapse` or `Video`. It is the only way to list internal storage on an H2 series, P2S or X2D, and the only listing of `FileKind::Video`. The list is flat because the tunnel's `LIST_INFO` has no folder concept, and bambino doesn't rebuild folders from the files' `path`s. A storage the printer reports missing (an H2C with no USB stick) is an `Error::TunnelReply` with `result` 17, never an empty list; a printer without the tunnel gets `Error::ModelMismatch`, and a client without `.with_file_tunnel()` gets `Error::NotConfigured`. A listed file's `modified` is a `FileTime`: see the timestamps section below for why its year may be rebuilt, and for `.with_printer_clock_probe(true)`.

On a printer that serves the file tunnel and has a card mount (such as the H2D and X2D), `.with_tunnel_reads_of_card_files(true)` makes `read_project`, `read_slice_info`, `read_print_dialog` and `read_thumbnail` of an FTPS-listed file read members over the tunnel instead of downloading through FTPS, falling back to FTPS when the file isn't found there; it is off by default and unverified on hardware.

> **Reading only the start of a file:** `ftp.download_prefix(path, &mut buf)` fills `buf` from the start of the file and stops the transfer, so a few tens of KB of a large file (a `.3mf`'s plate images, say) never cost the whole download. Stopping early ends the FTPS session, and the next `ftps()` call reconnects. The printer has no other partial read: see [REF-FTPS-PARTIAL] in `reference/02_ftps.md`.
>
> **Direct protocol access:** For cases where `PrinterClient` isn't needed, `FtpsClient::connect(raw, &tls, &identity, &timer, TlsVersionCheck::Enforce)` opens a session that holds no connector, factory or timer. Run its operations through `Ftps::new(&mut session, &tls, &factory, &timer)`, and end it with `session.disconnect(&tls, &timer)`; see the [`ftps`](src/ftps/) module.
>
> **Timestamps:** file dates from a LAN-mode printer are unreliable; see [Timestamps on LAN-mode printers](#timestamps-on-lan-mode-printers) below.

### Internal storage (file tunnel)

Newer printers can keep print files on internal storage that FTPS doesn't show, and serve it through a TLS file service on port 6000 instead ([REF-FILESVC] in `reference/08_file_service.md`). Configure it with `.with_file_tunnel()`, the same slot the binary camera uses (no printer serves both on port 6000), so one connector cloned for MQTT and FTPS serves here too:

```rust
use bambino::client::FileKind;

let mut printer = printer.with_file_tunnel(tls.clone(), TokioRawStreamFactory);

if printer.telemetry().capabilities().file_tunnel_support().is_supported() {
    let mut tunnel = printer.file_tunnel().await?; // connects on first use
    let storages = tunnel.media_ability().await?;   // e.g. ["emmc", "udisk"]
    let files = tunnel.list_files(FileKind::Model, Some("emmc")).await?;
    let pick = tunnel.read_running_job_member("Metadata/pick_1.png", 1 << 20).await?;
    tunnel.upload("emmc", "job.gcode.3mf", &file_bytes).await?; // caller picks the storage
}
printer.disconnect_file_tunnel().await; // frees the TLS session

// Print the uploaded file from internal storage (url: brtc://emmc/job.gcode.3mf)
let config = PrintJobConfig::new("job.gcode.3mf", "Metadata/plate_1.gcode")
    .from_internal_storage()
    .external_spool();
```

The tunnel also reads single members of a listed file (`read_file_member`), deletes files (`delete_file`), and cancels a stream it stops early instead of dropping the session. Dropping a tunnel call part-way (a timeout around it, a losing `select!` branch) does end the session; the next tunnel call reconnects. `printer.read_running_job_images(&mut buf)` reads the running job's plate image, thumbnail and pick image through the tunnel where it can, without knowing where the file is stored, and falls back to FTPS (`job_file`, then `read_plate_images`). `printer.read_plate_images(&file, plate, &mut buf)` reads the same images from any listed `.3mf`, independent of the running job.

The printer reports support with `fun` bit 31, which Bambu Studio uses to choose this service over FTPS. Printers with the JPEG chamber-image camera (A1, P1 series, A2L) never serve it, and `file_tunnel()` refuses them, and any printer that reported bit 31 clear, without dialing. On a printer assumed to serve it, a failed handshake is the signal to use FTPS. Chain `.with_timer()`, or a printer that ignores the login is only noticed when it drops the connection 60 s later. The tunnel is not part of `connect_all()`; on an ESP32-C6, each open TLS session costs about 48 KB, and `.with_file_tunnel_max_frame_size(bytes)` lowers the default 4 MiB frame cap to fit the heap.

> **Not yet run against a printer that serves it.** The protocol follows Bambu Studio's source and two independent working clients; only the P1S's refusal has been checked on hardware. Upload is the least certain part: it sends every chunk without waiting for a reply, which rests on one of those clients' P2S captures.

### Timestamps on LAN-mode printers

Bambu printers in LAN mode will almost always have the wrong date and time set internally. They do not allow manually setting their clock, and do not contact NTP in LAN mode. They do not have an internal RTC battery, and their clock is reset any time they lose power (possibly to firmware build date).

Avoid presenting printer-reported absolute times if you can, they're almost always questionable. At the time of this writing, a measured P1S—fw 01.10.00.00, release dated 2026-03-30, but reset date 2026-02-02—is 203 days behind.

Neither MQTT nor FTPS has a command that asks the printer what time it is. Every absolute timestamp the printer sends comes from this clock, so none of them can be trusted on their own. Durations are not affected; a remaining-print-time or drying-time field measures a length of time, not a point in time.

This issue must be handled differently for MQTT and FTPS.

#### Over MQTT

Telemetry is pushed as it happens, so for anything you watch occur (a state change, an alert appearing in a report), record the arrival time from your own clock. Apart from network latency that is when it happened, and it doesn't depend on the printer's clock at all.

That only covers events you were connected for. Two fields report things that may have happened well before then, and arrival time says nothing about either:

- [`PrinterTelemetry::gcode_start_time`](src/types/telemetry/report.rs): unix epoch string for when the current job started, which for a long print can be many hours before you connect. Never observed in a full local-print capture — may be cloud-print-only or otherwise unsent on LAN-dispatched jobs; don't rely on it being present.
- [`HmsEntry::ts_local`](src/types/telemetry/diagnostics.rs) (wire key `ts_unix`): `YYYYMMDDHHmmss` calendar string, not Unix seconds and not guaranteed UTC, for when an HMS alert was raised, including alerts still active from earlier.

Both come from the printer's clock and may be incorrect. The only way to place them in real time is to measure the offset once with the FTPS probe described below and compare it.

[`HmsEntry::ts_boot`](src/types/telemetry/diagnostics.rs) is the one field that isn't affected: it records when HMS entry was raised in *seconds since boot*. Use it to order entries, or to work out how long ago an alert fired within the current power cycle. It resets on reboot, and has only been confirmed on X2.

#### Over FTPS

FTPS file times are harder. Files are written in the past, may have been written at different power cycle resets, and the wire format drops information: for a recently-modified file a UNIX `LIST` line sends `Aug 24 15:03` instead of `Aug 24 2025`, so the year is simply not there. It has to be reconstructed against a reference clock, and the right reference is the **printer's**, since the printer's clock is what its FTP server compared against when it decided to drop the year.

For a **single file**, models may support `MDTM` and return a modification time with an explicit four-digit year, in one control-channel round trip and without needing a reference clock:

```rust
match ftp.modification_time("/timelapse/video.mp4").await? {
    Some(t) => println!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second),
    None => { /* firmware doesn't implement MDTM; see the fallback below */ }
}
```

Confirmed on a P1S. Other models are untested, which is why the return type is an `Option`.

`MDTM` queries one file at a time, so it isn't a way to date a whole directory. It is, however, a way to read the printer's clock to use as a reference time. Upload a throwaway file and the printer stamps it from its own clock as it writes, so the answer to an `MDTM` request is the printer's current datetime:

```rust
const PROBE: &str = "/bambino_clock_probe.txt";

ftp.upload_file(PROBE, b"probe").await?;
let printer_now = ftp.modification_time(PROBE).await?;
ftp.delete_file(PROBE).await?;

if let Some(t) = printer_now {
    println!("printer says: {:04}-{:02}-{:02} {:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute);
}
```

Feed that into `list_directory`'s `now: CurrentDateTime` parameter, and it automatically reconstructs missing years against the best reference available.

`PrinterClient::list_folder` (and `list_folder_each`) can do this for you. Build the client with `.with_printer_clock_probe(true)` and the first listing on each FTPS session runs this probe, then rebuilds years against the printer's clock, advanced by the time since the probe. A new session probes again, since a reboot ends the session and resets the clock. To probe once and keep the reading across sessions, take it with `printer.printer_clock_reading()` after a listing and hand it back with `printer.set_printer_clock_reading(Some(reading))`; no listing probes while one is set. It is valid only until the printer reboots, which bambino can't detect, so clear it (`set_printer_clock_reading(None)`) when the printer may have restarted. With neither the probe nor a kept reading, `list_folder` uses the host's clock (or, without `std` or with a host clock reading before 2000, reports `FileTime::NoYear` for a file whose year is missing). The probe is off by default because it writes to the card: the file shows briefly on the printer's screen. Turn it on when you display or compare file dates. If the probe fails (no `MDTM`, a full card), that session falls back to the host's clock and the listing still succeeds. On a tunnel printer with a known card mount, `list_folder` (and `list_folder_each`) also takes Unix-second times from the file tunnel for the files it lists, which gives the year and seconds but can't correct a clock that was wrong when the file was written; other entries keep their FTPS time, and a tunnel failure changes nothing.

> Without `MDTM`, a similar probe could be done with `list_directory` (upload, fetch list, read time of the file name you uploaded), but only partly since recent files in a `LIST` return lack the year.

Whatever reference you pass, the rule for resolving years in a `LIST` is the same: given a reference, each entry without a year is assigned to the twelve months before that reference. Order is preserved as long as every file genuinely falls in that window, so sorting a listing by date usually works even when the years themselves are wrong.

Files dated *after* the reference don't fall in it, and are read as a year older than they are. Passing the printer's real clock removes the usual causes, but not all of them; these printers reset their clock backwards on power loss, so files written before a reset can carry timestamps in the printer's own future.

Passing host time adds two more ways to land outside the window:

- **The reference is earlier than the printer's clock.** Every file newer than the reference gets pushed back a year and sorts as the oldest instead of the newest.
- **The printer's clock is more than about six months behind the reference.** The printer only omits the year on files from its own last six months. With a large enough gap, the oldest of those land more than twelve months before the reference, wrap around, and sort as though they were recent.

None of this is detectable from a listing alone. If you can't supply the printer's clock, sorting by date is still reasonable to offer, as long as you don't display the dates themselves.

**None of this recovers when a file was truly written.** The probe tells you the printer's current time, and `MDTM` tells you what the printer thought the time was when it wrote the file. If the clock is wrong, both are wrong. A good reference makes the reconstructed year *more likely to be right, but never makes it certain.* 

Entries with a reconstructed year are flagged so you can decide if and how you want to present them:

```rust
for f in &files {
    if f.year_is_inferred {
        // month/day/HH:MM are the printer's own; the year is reconstructed
    }
}
```

### Camera

Bambu printers use two different camera protocols depending on the model. Check which one with `model.quirks().camera_protocol()`.

**Binary JPEG (A1, P1 series, and A2L), port 6000.** Streams JPEG frames over a lightweight binary protocol on TLS. Through `PrinterClient`, add a camera connector the same way you add FTPS; the connection and handshake happen lazily on the first frame read:

```rust
let mut printer = printer.with_camera(camera_tls, TokioRawStreamFactory);

loop {
    let frame = printer.read_camera_frame().await?; // a complete JPEG image
}
```

`read_camera_frame` bounds the read against the client's timer. `camera()` hands out the
underlying stream directly, and errors immediately on RTSPS models. Use
`.with_camera_max_frame_size(bytes)` to lower the frame cap, and `.attach_camera()` to inject
an already-connected stream (tests, Embassy). A `from_mqtt()` client uses
`.with_attached_camera(tls, stream)` instead, since its camera type parameters are placeholders.

The stream type is also usable standalone:

```rust
use bambino::camera::binary::BinaryCameraStream;

let mut cam = BinaryCameraStream::new(tls_stream);
cam.authenticate(access_code).await?;

loop {
    let frame = cam.read_next_frame().await?; // a complete JPEG image
}
```

`authenticate()` returning `Ok(())` only means the 80-byte handshake packet was written and
flushed. The protocol has no ack byte, so it does not mean the printer accepted the access
code. A bad code surfaces only on the *next* frame read, in one of three ways: a
`ConnectionReset` if the printer closes the socket; a `TimedOut` after 30 s from
`PrinterClient::read_camera_frame()` if it stays silent; or, from `read_next_frame()`, which
has no timer, a read that blocks indefinitely. Each is also what a network fault produces, so
this API alone can't tell a wrong code from a network problem.

`read_next_frame` rejects frames above a configurable cap (default 10MB) to guard against
unbounded allocation. Constrained (`no_std`/Embassy) targets should lower it with
`BinaryCameraStream::new(stream).with_max_frame_size(64 * 1024)` to match their actual
buffer budget as the 10MB default can exceed an embedded target's entire SRAM.

**RTSPS (X1, X2D, H2, H3C, P2S, P3C), port 322.** RTSP behind implicit TLS with Digest auth. This library provides helpers for integrating with external media players. `bambino` does not include an RTSP client.

```rust
use bambino::camera::rtsps::build_rtsps_url;

let url = build_rtsps_url(printer_ip, access_code)?; // printer_ip: IpAddr
// → rtsps://bblp:<code>@<ip>:322/streaming/live/1
```

`build_rtsps_url` validates that `access_code` is exactly 8 ASCII letters or digits, as
printer-issued LAN access codes are, and returns `Result<String, Error>`. It takes the IP as
an `IpAddr`, so a spoofed host string can't inject URL userinfo; parse a configured `&str`
with `.parse()?` first.

Since the printer's TLS leaf is issued by Bambu's private `BBL CA` rather than a publicly-trusted root, most players can't connect directly. The typical setup is a local proxy that accepts plain `rtsp://`, wraps it in TLS, and forwards to the printer. Use `rewrite_rtsp_request_uri` to rewrite the request-line URI in transit:

```rust
use bambino::camera::rtsps::rewrite_rtsp_request_uri;

// Player sends:  rtsp://127.0.0.1:8554/streaming/live/1
// Printer needs: rtsps://192.168.1.150:322/streaming/live/1
let rewritten = rewrite_rtsp_request_uri(player_uri, printer_ip); // printer_ip: IpAddr
```

`rewrite_rtsp_request_uri` only rewrites the URI text in the request line. It does **not**
recompute or repair an already-computed Digest `Authorization` header. It's only useful to a
proxy that acts as its own independent RTSP client toward the printer (computing its own
Digest response against the rewritten URI). A transparent relay that forwards the player's
original `Authorization` header verbatim will still get a 401, since that header's
`response=` hash was computed by the player against its own local URI.

P2S models on certain firmware versions have a bug where RTP timestamps don't advance, causing video freezes. Use `RtpTimestampCorrector` to synthesize correct timestamps when `model.quirks().requires_wallclock_rtsp_timestamps()` is true.

## TLS configuration

`TokioTlsConnector::unverified()` skips certificate verification. A printer's leaf cert carries its serial in the CN and chains to BBL's own private CA, which is in no OS trust store—so the default exists because most callers have no anchor to verify against, not because the cert is unverifiable. If you hold the BBL CA certs (or provision your own), `TokioTlsConnector::verified()` performs a real chain-of-trust, handshake-signature, and CN-identity check; this has been confirmed end-to-end against a live P1S over both MQTT (8883) and FTPS (990):

> This section covers the `tokio` backend. ESP-IDF chooses its trust anchor differently and needs target configuration to skip verification at all; see "ESP-IDF certificate verification" under [Platform targets](#platform-targets).

```rust
use bambino::io::TlsVersions;
use bambino::io::tokio::TokioTlsConnector;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};

let ca_cert = CertificateDer::from_pem_file("printer-ca.pem").unwrap();

// Server-only verification
let connector = TokioTlsConnector::verified(vec![ca_cert], None, TlsVersions::Default).unwrap();

// Mutual TLS (mTLS)
let client_cert = CertificateDer::from_pem_file("client.pem").unwrap();
let client_key = PrivateKeyDer::from_pem_file("client-key.pem").unwrap();
let connector = TokioTlsConnector::verified(
    vec![ca_cert],
    Some((vec![client_cert], client_key)),
    TlsVersions::Default,
).unwrap();
```

To build a `ClientConfig` yourself, use `build_unsafe_client_config` / `build_verified_client_config` (same arguments) and `bambino::io::tokio::rustls`, the version-matched `rustls` re-export. To assemble one from scratch, start from `ClientConfig::builder_with_provider(bambino::io::tokio::crypto_provider())` so it offers the printer the same ClientHello as bambino's own connections. A `TokioTlsConnector` converts from `Arc<ClientConfig>` with `.into()`.

`TokioTlsConnector::verified()` validates the printer's certificate against the given CA root(s) and checks its identity against the printer's serial number, falling back to Subject CN when no Subject Alternative Name is present (matching mbedtls's behavior on ESP-IDF/Embassy). `TokioTlsConnector::unverified()` never checks certificate identity.

`TokioTlsConnector::pinned(leaf, versions)` (or `build_pinned_client_config`) trusts exactly one certificate: the printer's DER leaf, as `peer_chain_der` returned it from an earlier `unverified()` connection. The peer's leaf is compared byte for byte and the handshake signature is still checked, but no chain, name or dates are, so it works for a printer whose CA you don't hold and for a TLS proxy reached under another name. A different certificate fails with `CertificateFailure::PinMismatch`, which, unlike `UntrustedAnchor`, means the identity you pinned has changed, not first contact. `EspIdfTlsConnector::pinned` does the same on ESP-IDF; Embassy has no equivalent.

All three take a `TlsVersions`. Two models (P2S and X2D) get FTPS capped to TLS 1.2, but not because the protocol demands it. Both caps are confirmed by symptom only: a reporter's FTPS failure cleared once the cap was applied, but neither root cause has been traced, and for the X2D a TLS version mismatch has been ruled out. A cap costs nothing on a printer that never offers TLS 1.3, so both are kept; see [REF-FTPS-CONN] in `reference/02_ftps.md`. `model.quirks().ftps_tls_versions()` returns `TlsVersions::Tls12Only` for them. `FtpsClient::connect()` fails closed on those models: it errors unless `negotiated_version` reports exactly `Some(TlsVersion::Tls12)` (an undetermined `None` also rejects; never a silent pass-through).

This is platform-general: all three connectors implement `negotiated_version` for real, so the check passes on any platform where the printer negotiates TLS 1.2 of its own accord. What differs is the ability to *cap* the peer at 1.2: only `tokio` has that knob. `esp-idf` exposes no min/max version field upstream, and `EmbassyTlsConnector` sets only a minimum, so against a peer that insisted on TLS 1.3 both fail closed rather than downgrade; see the Embassy TLS section below for the opt-out.

`PrinterClient::with_ftps_allow_unverified_tls_1_2(true)` opts out of the check entirely instead: the check logs a warning and passes unconditionally, regardless of what (if anything) `negotiated_version` reports. This is a reliability tradeoff, not a safety hole: `upload_file`'s `SIZE` recheck and `download_file`'s unconditional `SIZE` recheck (run on both the `226` and `426` completion replies) already catch a truncated/corrupted transfer independently of this flag, so bypassing the version check risks more failed transfers/retries against P2S/X2D, never silently-corrupt data. Default is `false` (fail closed). Every backend reports the negotiated version, so reach for it only against a printer that insists on TLS 1.3, on `esp-idf` or `embassy`, neither of which can cap the maximum version. On `tokio`, build the `TlsConnector` with `TlsVersions::Tls12Only` instead and satisfy the check for real. A direct `FtpsClient::connect` caller passes `TlsVersionCheck::Bypass` for the same effect.

## Platform targets

The default feature set (`tokio`) targets desktop/server. For embedded, swap the feature flag:

```toml
# ESP32 with ESP-IDF (std)
bambino = { git = "https://github.com/vena/bambino", default-features = false, features = ["esp-idf"] }

# Bare-metal with Embassy (no_std + alloc)
bambino = { git = "https://github.com/vena/bambino", default-features = false, features = ["embassy"] }
```

Note the `default-features = false`. The platform features are additive rather than exclusive, so leaving the default set on gives you `std` + `tokio` *alongside* the embedded backend: that combination compiles and is gated in CI, but it pulls in tokio and rustls you have no use for on a device. Cargo also unifies features across a dependency graph, so you get the same combination unavoidably if another crate in your build depends on bambino with a different backend — it is supported for exactly that reason.

All network I/O goes through abstract traits (`AsyncIo`, `TlsConnector`, `TimerProvider`, etc.) so library code is platform-agnostic. Platform-specific implementations live in `io::tokio`, `io::esp_idf`, and `io::embassy`.

Every teardown path (`disconnect_mqtt`, `disconnect_ftps`, `disconnect_camera`, `disconnect_file_tunnel`, `FtpsClient::disconnect`, and the end of each FTPS transfer) calls `TlsConnector::close`, which sends `close_notify` so the printer sees an orderly shutdown instead of a truncated connection. The exception is an MQTT, FTPS or file-tunnel session already broken by an error or a cancelled call: it is dropped without a close. `close` defaults to a no-op, so a custom connector need not implement it; the tokio and Embassy backends do, and ESP-IDF keeps the default because `esp_idf_svc`'s `EspTls` exposes no shutdown seam. Closing is not the same as freeing: on Embassy, MbedTLS releases a session's memory when the stream is *dropped*, not when it is closed — ~48 KB per session on an ESP32-C6. Each of those teardown paths therefore drops the stream as well, so a disconnected client doesn't keep a session's worth of heap.

**Embassy note:** `discover_devices()` is not available on Embassy. The convenience function needs to bind its own UDP sockets, which Embassy can't do (sockets must be pre-allocated from the network stack). Use `DiscoveryEngine::new()` with a pre-bound `EmbassyUdpSocket` for manual discovery, or provide a pre-configured printer IP.

**Embassy TLS:** `EmbassyTlsConnector` wraps `mbedtls-rs` (real TLS 1.2+1.3, hardware-accelerated crypto on ESP32 targets). MbedTLS only permits one active library instance program-wide, so construct a single `mbedtls_rs::Tls` once at startup and build connectors from its cheap `Copy` `TlsReference`. A connector is `Clone`, so one can serve MQTT, FTPS and the camera:

```rust
use bambino::io::embassy::EmbassyTlsConnector;
use mbedtls_rs::Tls;
use static_cell::StaticCell;

static TLS: StaticCell<Tls<'static>> = StaticCell::new();

// `rng` must be `&'static mut (dyn rand_core::CryptoRng + Send)`, e.g. another
// `StaticCell`-held hardware TRNG wrapper.
let tls: &'static mut Tls<'static> =
    TLS.init(Tls::new(rng).expect("only one Tls instance may exist program-wide"));

let mqtt_tls = EmbassyTlsConnector::unverified(tls.reference());
let ftps_tls = mqtt_tls.clone();
```

There's no buffer-consumption limit. `connect()` can be called repeatedly on the same connector (`mbedtls-rs` allocates its own 16 KiB in/out record buffers per session). `EmbassyTlsConnector::unverified(..)` skips certificate verification; `EmbassyTlsConnector::verified(tls.reference(), cert)` checks the printer against `cert`, and `.with_client_credentials(creds)` adds mTLS. `connect()` returns an `EmbassyTlsStream`, not a bare `mbedtls_rs::Session`, so a failed read or write reports its real cause (e.g. running out of memory) instead of `mbedtls-rs`'s catch-all `Other`; `session()`/`session_mut()` reach the `Session` underneath.

**`negotiated_version` reports the real version**, via `mbedtls-rs` 0.3's `Session::tls_version()`. `FtpsClient`'s TLS-1.2 enforcement check for P2S/X2D therefore passes under Embassy whenever the printer negotiates 1.2 of its own accord, which is what those two models appear to do. `None` from this method means the handshake hasn't completed (or the session was closed), never "this backend can't tell". The connector sets only a minimum version, so it cannot force 1.2 on a peer that insists on 1.3 — in that case the check fails closed, and `PrinterClient::with_ftps_allow_unverified_tls_1_2(true)` is the way through; see the "TLS configuration" section above.

**Embassy raw streams:** `EmbassyRawStreamFactory` dials on an `EmbassySocketPool`, a fixed set of TCP sockets that bambino creates once and keeps registered with the network stack for the life of the program. One pool serves every channel: the factory is `Copy`, so hand the same one to MQTT, FTPS and the camera. The pool needs `'static` buffer storage (`static_cell::StaticCell` is the standard way to get that; it isn't a bambino dependency), and a task that you spawn once:

```rust
use bambino::io::embassy::{
    EmbassyRawStreamFactory, EmbassySocketBuffers, EmbassySocketPool, EmbassyTimer,
};
use static_cell::StaticCell;

static SOCKET_BUFS: StaticCell<EmbassySocketBuffers<3, 2048, 2048>> = StaticCell::new();

#[embassy_executor::task]
async fn socket_pool_task(pool: &'static EmbassySocketPool) -> ! {
    pool.run().await
}

let pool = EmbassySocketPool::new(stack, SOCKET_BUFS.init(EmbassySocketBuffers::new()));
spawner.spawn(socket_pool_task(pool).unwrap());
let factory = EmbassyRawStreamFactory::new(pool);

let mut printer = PrinterClient::new(mqtt_tls, factory, identity)
    .with_timer(EmbassyTimer)
    .with_ftps(ftps_tls, factory); // FTPS uses the client's timer
```

- **Why a pool, and why the task.** Dropping a connection closes it cleanly, with a FIN, so the printer always learns the connection is over. embassy-net's own `TcpClient` can't do that: it loses the FIN by removing the socket before it is sent, which is why bambino doesn't use it. A closing socket is reused only once the printer has closed its side too. Until then the pool discards whatever the printer still sends, and after 10 s it ends the connection with an RST. The task does this as soon as the printer allows. Without it, a dial does it instead, but a transfer cancelled midway then holds one of the printer's connection slots until your next dial.
- **Sizing.** `N` is the most connections bambino holds at once. FTPS alone holds two, control and data, through the same factory. `connect_all` with MQTT, FTPS and the camera holds three, and four once a file transfer starts. A dial waits while one of bambino's own earlier connections is still closing, so it never needs a spare socket. When all `N` are held by live streams, a dial fails at once with `SocketError::ResourceExhausted`. Printers cap their connections (a P1S accepts 4 FTPS sessions and 2 camera clients), and slicers, the mobile app and Home Assistant often share them. A smaller `N` caps bambino's share and leaves room for those tools.
- **Count the sockets in `StackResources`.** The pool's `N` sockets stay registered for good, on top of whatever else the stack needs (DHCP, DNS, UDP discovery).
- `dial`'s host must be a literal IPv4 address. Bambu printers are always addressed that way, so this isn't a limitation in practice.

**ESP-IDF TLS timeouts:** `EspIdfTlsConnector` runs the handshake and all reads/writes in non-blocking mode, polling every 20ms on `WANT_READ`/`WANT_WRITE`/`EWOULDBLOCK`, so a `TimerProvider`-based timeout (e.g. `poll_until`) can actually preempt a stuck handshake or read/write instead of blocking forever on FFI. Under `PrinterClient`, `PrinterClient::with_connect_timeout()` is the only budget you need: it bounds the dial and handshake together. `EspIdfTlsConnector` has its own `with_connect_timeout()` for driving the connector directly, and it is disabled unless you set it, so it never caps the client's budget.

**`esp-tls` handshake warnings are suppressed.** `EspIdfTlsConnector::connect` pins `Config::timeout_ms = 1` so each `negotiate()` advances the handshake by at most ~1 ms and then yields. That is what makes the 20ms poll interval and the connect deadline meaningful, since otherwise esp-tls busy-spins internally for up to 4s per call (`1`, not `0`: ESP-IDF changed what `0` means within the 5.5 series). esp-tls logs `W esp-tls: Failed to open new connection in specified timeout` on every step that doesn't complete the handshake, so the connector lowers the `esp-tls` tag to `ESP_LOG_ERROR` for the length of each handshake and restores it afterwards; real esp-tls errors still get through. The warnings reappear only where `CONFIG_LOG_DYNAMIC_LEVEL_CONTROL` is disabled, and are harmless there: a real failure surfaces as an error from `connect`.

**Faster ESP32 handshakes: pick a curve the chip can accelerate.** Add this to your `sdkconfig.defaults`:

```
CONFIG_MBEDTLS_ECP_DP_CURVE25519_ENABLED=n
```

By default mbedTLS asks for Curve25519 first and the printer agrees to it, but the ESP32's crypto accelerator only handles P-192 and P-256 — so the key exchange runs in software. Turning Curve25519 off leaves P-256 at the front of the list, which the hardware does accelerate. Measured on an ESP32-C6 against a P1S, changing nothing else: client-side crypto dropped from 409 ms to 180 ms, and the whole handshake from 1318 ms to 1136 ms. Reproduced across two runs, and all three of the printer's TLS services (MQTT, FTPS, camera) connect normally without it.

Two things to check before you rely on it. This was only tested against a P1S, and printer models differ in their TLS behavior — P2S and X2D already need special handling elsewhere in this README. And the setting applies to your entire firmware image: if your device also talks to a server that requires Curve25519, that connection will break. It is a compile-time option, so it cannot be varied per connection.

There is no equivalent knob for the ~800 ms the printer itself takes to reply, which is the larger half of the handshake and is the same from a laptop. See [REF-NET-SECURE](reference/01_network_discovery.md) for the full measured breakdown, including why TLS session resumption does not help (the printer offers a session ID and then refuses to resume it).

If you connect more than one channel, `connect_all()` overlaps these handshakes — see [Connect](#connect).

**A multi-channel client needs more than the default 8 KB main task stack.** Build and connect it on a thread with room, or raise `CONFIG_ESP_MAIN_TASK_STACK_SIZE`:

```rust
std::thread::Builder::new()
    .stack_size(64 * 1024)
    .spawn(|| { /* build the client and connect here */ })?;
```

**Set your firmware's release profile for size.** Cargo applies only the final binary's `[profile]`, so bambino can't do this for you. Measured on an ESP32-C6 app holding one `PrinterClient` with MQTT and FTPS, plus Wi-Fi (ESP-IDF v5.5.5):

| `[profile.release]` | Image |
|---|---|
| `opt-level = "s"` | 1,901,360 B |
| `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1` | 1,726,368 B |
| `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1` | 1,639,392 B |

Most of the saving is in ESP-IDF's Rust bindings, `core`/`std` and `serde_json`, not in bambino. Even the smallest image is larger than the 1.5 MB app partition of ESP-IDF's `partitions_singleapp_large.csv`, so use a custom partition table with a larger app partition. On 4 MB of flash, this gives the app everything after the defaults' `nvs` and `phy_init`:

```
# Name,    Type, SubType, Offset,  Size
nvs,       data, nvs,     0x9000,  0x6000
phy_init,  data, phy,     0xf000,  0x1000
factory,   app,  factory, 0x10000, 0x3F0000
```

**ESP-IDF TLS version query:** `EspIdfTlsConnector::negotiated_version` reads the real negotiated version via `esp_tls_get_ssl_context()` + mbedTLS's `mbedtls_ssl_get_version()`. Assumes the default mbedTLS backend (`CONFIG_ESP_TLS_USING_MBEDTLS=y`); wolfSSL builds aren't supported yet.

**ESP-IDF FTPS/MQTT:** `EspIdfTlsConnector` wraps an already-connected raw stream (via `esp_idf_svc::tls::EspTls::adopt()`), used for FTPS's control/data channels and MQTT's lazy connect alike, paired with `EspIdfRawStreamFactory` for the raw dial. Models where `model.quirks().uses_plaintext_ftps_data_channel()` is true skip TLS on the FTPS data channel entirely:

```rust
use bambino::io::esp_idf::{EspIdfTlsConnector, EspIdfRawStreamFactory, EspIdfTimer};

// Prefer with_certs; see "ESP-IDF certificate verification" below for why
// EspIdfTlsConnector::unverified() should be reserved for capturing a certificate to pin.
// Takes every anchor you want to trust, not just one (DER, one Vec per cert).
// Fails if `ca_certs` is empty or none of them parse, instead of turning verification off.
let ftps_tls = EspIdfTlsConnector::with_certs(ca_certs, None)?;
// FTPS uses the client's timer, so chain `.with_timer(EspIdfTimer::new()?)` too.
let mut printer = printer.with_ftps(ftps_tls, EspIdfRawStreamFactory);
```

**ESP-IDF certificate verification:** ESP-IDF picks exactly one trust-anchor *source*, checking them in a fixed order with mutually exclusive branches: its bundled public root CAs first, then a caller-supplied CA, then no verification at all. `esp-idf-svc` defaults the bundle **on** wherever `CONFIG_MBEDTLS_CERTIFICATE_BUNDLE` is enabled, so this crate turns it off explicitly: a printer certificate chains to BBL's private CA, never to a public root, and leaving the default on would silently ignore the CAs you passed to `with_certs`.

`EspIdfTlsConnector::with_certs(ca_certs, client_auth)` is therefore the recommended path on this platform. The CAs you supply become the sole trust anchors and need no sdkconfig changes. Certificates are a runtime input; none are embedded in this crate.

It accepts an iterator of DER certificates rather than a single one, matching the tokio backend, because Bambu is mid-PKI-rollover: a P1S chains to the legacy `BBL CA` root, while newer models chain through a `BBL Device CA <model>-V2` intermediate to `BBL CA2 RSA`/`BBL CA2 ECC`, so covering the model range means trusting several roots at once. The certs are re-encoded internally into a single NUL-terminated PEM bundle, the only form mbedTLS parses as more than one certificate; concatenated DER would silently load just the first.

`EspIdfTlsConnector::unverified()` skips verification by installing a `crt_bundle_attach` hook that turns off certificate checking directly, rather than using ESP-IDF's `skip_server_cert_verify` flag (which `esp_idf_svc::tls::Config` can't reach, and which needs `CONFIG_ESP_TLS_INSECURE` set anyway). This needs `CONFIG_MBEDTLS_CERTIFICATE_BUNDLE`, which is on by ESP-IDF's default — so no sdkconfig change is needed for the common case. Confirmed on a real ESP32-C6 against a live P1S: the handshake completes and `peer_chain_der` returns the printer's certificate chain, which is what this constructor is for (TOFU capture). If that Kconfig option is off, `connect()` fails immediately with a clear error instead of ESP-IDF's opaque `ESP_ERR_MBEDTLS_SSL_SETUP_FAILED`.

`EspIdfTlsConnector::pinned(leaf)` enforces a captured leaf on later connections. `with_certs([leaf])` can't: mbedTLS accepts an end-entity certificate as an anchor only when it is self-issued, and still checks its name, so a printer's CA-issued leaf never verifies that way. `pinned` runs the same handshake as `unverified()`, then compares the peer's leaf byte for byte before `connect` returns, failing with `CertificateFailure::PinMismatch` on a difference. It needs `CONFIG_MBEDTLS_SSL_KEEP_PEER_CERTIFICATE` (on by default) to read the leaf, and fails every connect without it. Confirmed on hardware against a P1S and a self-signed proxy.

## bambino-cli

A CLI built on this crate's own `PrinterClient`, so you can exercise the library against a real printer without first building an application around it, which is useful for confirming a model behaves as documented, capturing wire data, or checking a change before it ships. It also keeps the `std` build honest by consuming the public API the way a consumer would. Ships as a binary in the same crate, gated behind the `cli` feature so library consumers don't pull in terminal dependencies.

```sh
cargo build --bin bambino-cli --features cli
```

Working inside a checkout of this repo, the `cargo bambino-cli` alias in `.cargo/config.toml` wraps `cargo run --bin bambino-cli --features cli --`, so `cargo bambino-cli discover` stands in for `cargo run --bin bambino-cli --features cli -- discover`. The alias comes from this repo's cargo config, so it isn't available to a project that depends on bambino; run or install the binary directly there.

### Usage

```
Usage: bambino-cli [OPTIONS] <COMMAND>

Commands:
  discover      Scan the local subnet for nearby active printers
  info          Query expansion bus module and firmware versions
  monitor       Stream real-time status telemetry and HMS warnings
  dump          Dump the raw pushall JSON response and exit (or every subsequent push, with --follow)
  probe         Run command response capture suite and write report
  ack-probe     Check which MQTT commands echo a correlatable `sequence_id` ack
  print-type-probe
                Record what the printer reports while you run jobs from its own screen
  session-check Check that replies, telemetry and reconnects work over several sessions in one run
  control       Dispatch a movement or hardware control command
  files         Traverse and transfer files on the printer's MicroSD card
  camera        Camera streaming operations
  inspect-cert  Capture a printer's raw TLS certificate chain to disk for SAN/CN inspection
  verify-tls    Attempt a CA-verified TLS handshake against a printer
  help          Print this message or the help of the given subcommand(s)

Options:
  -v, --verbose       Enable verbose connection and packet debugging output
      --with-certs <PATH>
                      Verify the printer's TLS certificate against these CA certs
                      instead of skipping verification entirely. Accepts a single
                      PEM/DER file or a directory of them (e.g. --with-certs
                      certs/). Applies to every printer-facing subcommand (MQTT,
                      FTPS, camera) except inspect-cert, which never verifies
                      because its job is to capture whatever certificate the
                      printer presents. Without it the CLI performs no
                      certificate verification at all
  -h, --help          Print help

Most commands require positional args: <IP> <SERIAL> <ACCESS_CODE>
ACCESS_CODE may be omitted (or passed as "") to fall back to the
BAMBINO_ACCESS_CODE environment variable.
Run 'bambino-cli <COMMAND> --help' for full argument details.

Control actions:  home  move  extrude  fan  temp  led  speed  clear-error
                  airduct  calibrate  cancel-calibration  gcode  gcode-raw
                  pause  resume  stop
                  gcode-raw prompts for interactive confirmation unless --unsafe is
                  passed, and bypasses all model safety checks; see its --help.
                  ams (dry | dry-stop | dry-test)
Files actions:    list  upload  download  head  front  job  mkdir  rmdir  delete  space
                  clock-check  catalog (get | thumb | rm | dialog)  tunnel-upload  map
Camera actions:   snapshot
Probe options:    -o/--output  -t/--tests
Ack-probe:        -o/--output  -t/--tests  --window
Print-type-probe: -o/--output
Session-check:    --rounds
```

Without `--with-certs`, the CLI performs no certificate verification at all: traffic is
encrypted but the peer is unauthenticated. With it, every connection goes through
`CnFallbackServerVerifier` (chain of trust, handshake signature, CN-vs-serial identity), and
`-v` prints which anchor the chain resolved against. `verify-tls` requires the flag.

`ack-probe` dispatches real commands to determine which of them echo a correlatable
`sequence_id`. Depending on `-t/--tests`, that set can include physically-actuating commands
(`ams_change_filament`, `project_file`), so read its `--help` before running it against a
loaded printer.

`session-check` connects, waits for replies, reads telemetry and disconnects several times on one
client, and prints how each step went and how long it took. It switches the chamber light and puts
it back; nothing moves or heats.

`control ... ams dry-test` heats an AMS 2 Pro or AMS-HT for a few minutes and reports whether the
unit really dries, then stops the cycle. With `--override-printer-check` it also runs on a printer
that bambino refuses remote drying on.

`files ... tunnel-upload` uploads a file through the [file tunnel](#internal-storage-file-tunnel) and
prints the exchange. `--stop-after` interrupts the upload, to test whether the printer resumes it.

- **IP** and **Serial**: shown by `bambino-cli discover`
- **Access Code**: on the printer's touchscreen under Network > LAN Mode

## Known firmware quirks

### K-profile priming

Bambu firmware silently ignores the first `extrusion_cali_get` command after connecting. `PrinterClient::get_k_profiles()` handles this automatically by sending a throwaway priming request first. If you manage priming yourself, call `set_k_profile_primed(true)` to skip it; the setting holds across reconnects.

### Native MQTT homing/jogging

Some newer models support `back_to_center` (homing) and `xyz_ctrl` (jogging) as structured JSON commands instead of raw G-code, gated by a `fun` capability bitmask. These native MQTT commands were sourced from BambuStudio and have not been verified against real hardware; see [REF-MOTO-MQTTCTRL] in `reference/04_toolhead_thermal_motion.md`. This library always uses G-code instead.

## Documentation

### API

Full API reference is generated straight from doc comments into [`docs/`](docs/index.md), one markdown file per module. It covers all three platform targets (host, ESP-IDF, Embassy) merged into one tree.

### Protocol spec

[`reference/`](reference/README.md) is the reverse-engineered spec this library implements against: eight chapters (network/discovery, FTPS, MQTT/telemetry, thermal/motion, AMS, cameras, diagnostics/HMS, port-6000 file service), cross-referencing wire captures and prior open-source work in lieu of any official documentation from Bambu Lab. Individual claims are tagged with stable IDs like `[REF-MOTO-GCODE]` or `[REF-AMS-MAP]` so code comments can point at the exact section backing a decision. Start at `reference/README.md` for the chapter map and terminology glossary. Worth a read if you're debugging a firmware quirk this library doesn't already model, or just want to know why a given field is shaped the way it is.

The spec is original work, derived from wire captures against printers we own and from publicly available sources: the open-source projects listed under [Acknowledgements](#acknowledgements), Bambu Lab's public wiki and product pages, and observed firmware behaviour. It documents protocol facts for interoperability; it contains no Bambu Lab source code, firmware, or confidential material.

## Acknowledgements

The [protocol spec](reference/README.md) and this library would not have been possible without facts derived from prior work of these excellent open source projects.

- [BambuStudio](https://github.com/bambulab/BambuStudio/)
- [OrcaSlicer](https://github.com/OrcaSlicer/OrcaSlicer/)
- [Bambuddy](https://github.com/maziggy/bambuddy/)
- [ha-bambulab](https://github.com/greghesp/ha-bambulab/)
- [open-bamboo-networking](https://github.com/ClusterM/open-bamboo-networking/)
- [bambu-printer-manager](https://github.com/synman/bambu-printer-manager/)
- [OpenBambuAPI](https://github.com/Doridian/OpenBambuAPI/)
- [SpoolEase](https://github.com/yanshay/spoolease) - Not directly referenced for this project, but they deserve a special shout-out for many reasons.

## Safety Notice

This software communicates with and controls physical hardware capable of high temperatures and motion. It is experimental, based on reverse engineering, not affiliated with Bambu Lab, and is provided solely under the terms of the AGPL-3.0 license.

Use it entirely at your own risk. This software's API and Bambu Lab APIs are subject to change without notice. Always supervise printer operation. The author and contributors assume no responsibility for hardware damage, personal injury, loss of data, or any other damages resulting from the use of this software. You are ultimately responsible for verifying commands before use.

## License

[AGPL-3.0](LICENSE)
