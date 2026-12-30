#![cfg(feature = "cli")]

//! # Session Check
//!
//! Repeats the calls that wait for a reply, and the disconnects, on one `PrinterClient` with a
//! real timer, and reports each step's result and time. A mock can't tell whether a change to a
//! read or a close still works on the wire
//! (`.claude/rules/wire-framing-hardware-verification.md`); this is the run that can.
//!
//! The library's own timeouts are what is under test, so its calls aren't wrapped in shorter
//! ones here. The one wait this file bounds itself is [`wait_for_report`], because
//! `poll_telemetry()` has no deadline of its own.
//!
//! `disconnect_mqtt()` and `disconnect_camera()` return nothing and only log a failed close, so
//! the client gets its TLS connector wrapped in [`RecordingTls`], which notes how each close
//! ended.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bambino::Error;
use bambino::camera::CameraProtocol;
use bambino::client::dummy::{DummyFactory, DummyRawIo, DummyTls};
use bambino::client::{
    CommandOutcome, LedNode, LightMode, MqttView, PrinterClient, Telemetry, TelemetryEvent,
};
use bambino::io::tokio::TokioRawStreamFactory;
use bambino::io::{
    AsyncIo, RawStreamFactory, SocketError, TimerProvider, TlsConnector, TlsVersion, TlsVersions,
};
use bambino::types::TelemetryReport;

use crate::connection::{RESPONSE_TIMEOUT_SECS, Target, is_full_report, warn_if_read_only};
use crate::error::CliError;
use crate::trust::build_cli_tls_connector;

/// Rounds run when `--rounds` isn't given.
pub(crate) const DEFAULT_ROUNDS: u32 = 3;

/// How long [`wait_for_report`] waits.
///
/// Longer than the library's own 30 s limit on a silent link, so that a dead link ends the wait
/// with the library's error and not with this one.
const REPORT_WAIT: Duration = Duration::from_secs(45);

/// A close that takes this long counts as failed even if it then succeeds.
///
/// A normal one takes milliseconds; the library gives up after 30 s.
const SLOW_CLOSE: Duration = Duration::from_secs(5);

/// Pause after a camera disconnect, before the next round opens the camera again.
const CAMERA_PAUSE: Duration = Duration::from_secs(3);

/// The nozzle diameter asked for when the printer reports none.
///
/// The reply is the table for the diameter asked for, whatever is installed.
const FALLBACK_DIAMETER: &str = "0.4";

/// How the most recent TLS close on a [`RecordingTls`] ended.
#[derive(Debug, Clone, Default, PartialEq)]
enum Close {
    /// Nothing called `close`.
    #[default]
    NotCalled,
    /// `close` was called and never returned: the library gave up on it.
    Unfinished,
    /// `close` returned.
    Finished(Result<(), String>),
}

/// Shared record of the last close; clone it before the connector moves into the client.
#[derive(Clone, Default)]
struct CloseLog(Arc<Mutex<Close>>);

impl CloseLog {
    fn set(&self, close: Close) {
        *self.0.lock().expect("no panic while held") = close;
    }

    /// Returns the last close and resets the record.
    fn take(&self) -> Close {
        std::mem::take(&mut *self.0.lock().expect("no panic while held"))
    }
}

/// A TLS connector that records how each `close` ended, and is otherwise the one it wraps.
struct RecordingTls<Tls> {
    inner: Tls,
    log: CloseLog,
}

impl<Tls> RecordingTls<Tls> {
    fn new(inner: Tls) -> (Self, CloseLog) {
        let log = CloseLog::default();
        (
            Self {
                inner,
                log: log.clone(),
            },
            log,
        )
    }
}

impl<Raw: AsyncIo, Tls: TlsConnector<Raw>> TlsConnector<Raw> for RecordingTls<Tls> {
    type Stream = Tls::Stream;

    async fn connect(&self, host: &str, raw_stream: Raw) -> Result<Self::Stream, SocketError> {
        self.inner.connect(host, raw_stream).await
    }

    async fn close(&self, stream: &mut Self::Stream) -> Result<(), SocketError> {
        // Stays if the library drops this future at its deadline.
        self.log.set(Close::Unfinished);
        let result = self.inner.close(stream).await;
        self.log.set(Close::Finished(
            result.as_ref().map(|_| ()).map_err(|e| format!("{e:?}")),
        ));
        result
    }

    fn negotiated_version(&self, stream: &Self::Stream) -> Option<TlsVersion> {
        self.inner.negotiated_version(stream)
    }

    fn peer_chain_der(&self, stream: &Self::Stream) -> Option<Vec<Vec<u8>>> {
        self.inner.peer_chain_der(stream)
    }

    fn raw_stream_mut<'s>(&self, stream: &'s mut Self::Stream) -> Option<&'s mut Raw> {
        self.inner.raw_stream_mut(stream)
    }
}

/// Prints one line per step and counts the results.
#[derive(Default)]
struct Tally {
    round: u32,
    passed: usize,
    skipped: usize,
    /// `round N step`, for each step that failed.
    failures: Vec<String>,
}

impl Tally {
    /// Prints and counts one step, and returns whether it passed.
    fn step(&mut self, name: &str, started: Instant, result: Result<String, String>) -> bool {
        let took = started.elapsed().as_secs_f64();
        let (verdict, detail) = match &result {
            Ok(detail) => ("ok", detail),
            Err(detail) => ("FAIL", detail),
        };
        println!(
            "round {} {name:<18} {verdict:<4} {took:>7.3}s  {detail}",
            self.round
        );
        match result {
            Ok(_) => self.passed += 1,
            Err(_) => self
                .failures
                .push(format!("round {} {}", self.round, name.trim())),
        }
        verdict == "ok"
    }

    fn skip(&mut self, name: &str, why: &str) {
        println!("round {} {name:<18} skip           {why}", self.round);
        self.skipped += 1;
    }

    /// Prints and counts a disconnect, judged by what `log` recorded.
    fn close(&mut self, name: &str, started: Instant, log: &CloseLog) {
        let took = started.elapsed();
        let result = match log.take() {
            Close::Finished(Ok(())) if took >= SLOW_CLOSE => Err(format!(
                "the TLS close succeeded, but took over {} s",
                SLOW_CLOSE.as_secs()
            )),
            Close::Finished(Ok(())) => Ok(String::from("TLS close sent")),
            Close::Finished(Err(e)) => Err(format!("the TLS close failed: {e}")),
            Close::Unfinished => Err(String::from(
                "the TLS close never finished; the library gave up on it",
            )),
            Close::NotCalled => Err(String::from(
                "no TLS close was sent: the session was already broken",
            )),
        };
        self.step(name, started, result);
    }
}

/// The chamber light, as the printer had it and as this command left it.
#[derive(Default)]
struct Light {
    /// What the first report said, before anything was sent.
    original: Option<bool>,
    /// Whether this command switched it.
    switched: bool,
    /// Whether it may still differ from `original`.
    dirty: bool,
}

/// Polls until `done` holds for a report, or [`REPORT_WAIT`] passes; `done` also gets whether the report is a full one.
async fn wait_for_report<Raw, Tls, Factory, Timer>(
    mqtt: &mut MqttView<'_, Raw, Tls, Factory, Timer>,
    mut done: impl FnMut(Telemetry<'_>, &TelemetryReport, bool) -> bool,
) -> Result<(), String>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let wait = async {
        loop {
            let event = mqtt.poll_telemetry().await?;
            if let TelemetryEvent::ControlAccess(access) = &event {
                warn_if_read_only(access);
            }
            if let Some(report) = event.report()
                && done(mqtt.telemetry(), report, is_full_report(&event))
            {
                return Ok::<(), Error>(());
            }
        }
    };
    match ::tokio::time::timeout(REPORT_WAIT, wait).await {
        Ok(result) => result.map_err(|e| e.to_string()),
        Err(_) => Err(format!(
            "no full status report within {} s",
            REPORT_WAIT.as_secs()
        )),
    }
}

/// The diameter of a nozzle the printer reports, as `get_k_profiles` takes it.
fn reported_diameter(telemetry: Telemetry<'_>) -> Option<String> {
    let usable = |d: &f32| d.is_finite() && *d > 0.0;
    telemetry
        .legacy_nozzle()
        .0
        .and_then(|text| text.trim().parse().ok())
        .filter(usable)
        .or_else(|| {
            let nozzles = telemetry.device()?.nozzle.as_ref()?.info.as_ref()?;
            nozzles.iter().filter_map(|n| n.diameter).find(usable)
        })
        .map(|d| format!("{d:.1}"))
}

/// Whether a command's outcome shows that the printer answered it without refusing it.
fn answered(outcome: CommandOutcome) -> Result<String, String> {
    let text = format!("{outcome:?}");
    match outcome {
        CommandOutcome::Accepted | CommandOutcome::NoVerdict => Ok(text),
        _ => Err(text),
    }
}

/// Runs the rounds on `client` and returns the count; only a broken setup stops it early.
async fn run_rounds<Raw, Tls, Factory, Timer, CameraRaw, CameraTls, CameraFactory>(
    client: &mut PrinterClient<
        Raw,
        Tls,
        Factory,
        Timer,
        DummyRawIo,
        DummyTls,
        DummyFactory,
        CameraRaw,
        CameraTls,
        CameraFactory,
    >,
    mqtt_log: &CloseLog,
    camera_log: &CloseLog,
    rounds: u32,
    camera_pause: Duration,
) -> Tally
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
    CameraRaw: AsyncIo,
    CameraTls: TlsConnector<CameraRaw>,
    CameraFactory: RawStreamFactory<CameraRaw>,
{
    let mut tally = Tally::default();
    let mut light = Light::default();
    let has_camera = client.quirks().camera_protocol() == CameraProtocol::BinaryJpeg;

    for round in 1..=rounds {
        tally.round = round;

        let started = Instant::now();
        let result = client.connect_mqtt().await;
        let result = result
            .map(|access| access.to_string())
            .map_err(|e| e.to_string());
        if tally.step("connect_mqtt", started, result) {
            mqtt_steps(client, &mut tally, &mut light).await;
            let started = Instant::now();
            client.disconnect_mqtt().await;
            tally.close("disconnect_mqtt", started, mqtt_log);
        } else {
            tally.skip("(MQTT steps)", "not connected");
        }

        if !has_camera {
            if round == 1 {
                tally.skip("(camera steps)", "this model has no binary camera");
            }
            continue;
        }
        let started = Instant::now();
        let frame = client.read_camera_frame().await;
        let result = frame
            .map(|frame| format!("{} bytes", frame.len()))
            .map_err(|e| e.to_string());
        tally.step("read_camera_frame", started, result);
        if client.is_camera_connected() {
            let started = Instant::now();
            client.disconnect_camera().await;
            tally.close("disconnect_camera", started, camera_log);
        } else {
            tally.skip("disconnect_camera", "not connected");
        }
        if round < rounds {
            ::tokio::time::sleep(camera_pause).await;
        }
    }

    if light.dirty {
        let was = if light.original == Some(true) {
            "on"
        } else {
            "off"
        };
        println!(
            "The chamber light was {was} and may not have been restored; set it with \
             `control <IP> <SERIAL> led chamber {was}`."
        );
    } else if light.switched && light.original.is_none() {
        println!("The chamber light's state wasn't reported, so it was left on.");
    }
    tally
}

/// One round's calls on a connected MQTT session. A failed one doesn't stop the rest.
async fn mqtt_steps<Raw, Tls, Factory, Timer, CameraRaw, CameraTls, CameraFactory>(
    client: &mut PrinterClient<
        Raw,
        Tls,
        Factory,
        Timer,
        DummyRawIo,
        DummyTls,
        DummyFactory,
        CameraRaw,
        CameraTls,
        CameraFactory,
    >,
    tally: &mut Tally,
    light: &mut Light,
) where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
    CameraRaw: AsyncIo,
    CameraTls: TlsConnector<CameraRaw>,
    CameraFactory: RawStreamFactory<CameraRaw>,
{
    // The report the connect asks for: it names the nozzle and the light's state.
    let started = Instant::now();
    let mut reported = None;
    let result = wait_for_report(&mut client.channels().mqtt, |_, report, full| {
        let lights = report.print.as_ref().and_then(|p| p.lights_report.as_ref());
        let chamber = lights
            .into_iter()
            .flatten()
            .find(|l| l.led_node() == Some(LedNode::Chamber));
        match chamber.and_then(|l| l.light_mode()) {
            Some(LightMode::On) => reported = Some(true),
            Some(LightMode::Off) => reported = Some(false),
            // A flashing light can't be put back by `set_led`.
            _ => {}
        }
        full
    })
    .await;
    tally.step("status report", started, result.map(|()| String::new()));
    if !light.switched {
        light.original = reported;
    }

    let started = Instant::now();
    let result = client.get_version().await;
    let result = result
        .map(|info| format!("{} modules", info.module.len()))
        .map_err(|e| e.to_string());
    tally.step("get_version", started, result);

    let diameter = reported_diameter(client.telemetry());
    let source = if diameter.is_some() {
        "reported"
    } else {
        "none reported, so the default"
    };
    let diameter = diameter.unwrap_or_else(|| FALLBACK_DIAMETER.into());
    let started = Instant::now();
    let result = client.get_k_profiles(None, Some(&diameter)).await;
    let result = result
        .map(|reply| {
            let count = reply.print.filaments.len();
            format!("{count} profiles for {diameter} mm ({source})")
        })
        .map_err(|e| e.to_string());
    tally.step("get_k_profiles", started, result);

    let supported = client
        .telemetry()
        .capabilities()
        .light_support(LedNode::Chamber)
        .is_supported();
    if supported {
        // Opposite to what was reported, so a tester can see it; unknown reads as off.
        let turn_on = light.original != Some(true);
        light.switched = true;
        light.dirty = light.original.is_some();
        switch_light(client, tally, "set_led+await_ack", turn_on).await;
        if let Some(original) = light.original {
            light.dirty = !switch_light(client, tally, "restore light", original).await;
        }
    } else {
        tally.skip("set_led+await_ack", "the printer reports no chamber light");
    }

    let started = Instant::now();
    let result = async {
        let has_state = client
            .refresh_state(Duration::from_secs(RESPONSE_TIMEOUT_SECS))
            .await
            .map_err(|e| e.to_string())?;
        if !has_state {
            return Err(String::from("refresh_state ended without a print state"));
        }
        // With a state already cached, `refresh_state` asks for a report without reading it.
        let mut state = None;
        wait_for_report(&mut client.channels().mqtt, |telemetry, _, full| {
            state = telemetry.print_status();
            full
        })
        .await?;
        state
            .map(|state| format!("full report, state {state:?}"))
            .ok_or_else(|| String::from("a full report arrived without a print state"))
    }
    .await;
    tally.step("telemetry", started, result);
}

/// Switches the chamber light and waits for the reply; returns whether the printer took it.
async fn switch_light<Raw, Tls, Factory, Timer, CameraRaw, CameraTls, CameraFactory>(
    client: &mut PrinterClient<
        Raw,
        Tls,
        Factory,
        Timer,
        DummyRawIo,
        DummyTls,
        DummyFactory,
        CameraRaw,
        CameraTls,
        CameraFactory,
    >,
    tally: &mut Tally,
    name: &str,
    turn_on: bool,
) -> bool
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
    CameraRaw: AsyncIo,
    CameraTls: TlsConnector<CameraRaw>,
    CameraFactory: RawStreamFactory<CameraRaw>,
{
    let started = Instant::now();
    let result = async {
        let handle = client.set_led(LedNode::Chamber, turn_on).await?;
        client.await_ack(&handle).await
    }
    .await;
    let state = if turn_on { "on" } else { "off" };
    let result = result
        .map_err(|e| e.to_string())
        .and_then(answered)
        .map(|outcome| format!("light {state}: {outcome}"));
    tally.step(name, started, result)
}

/// Prints the count and what a pass doesn't show; an error if any step failed.
fn summarize(tally: &Tally) -> Result<(), CliError> {
    println!(
        "\n{} passed, {} failed, {} skipped.",
        tally.passed,
        tally.failures.len(),
        tally.skipped
    );
    println!(
        "A passed disconnect means that this side sent its TLS close in time. Whether the \
         printer read it can't be seen from here; the next round's connect shows that the \
         printer takes a new session."
    );
    if tally.failures.is_empty() {
        return Ok(());
    }
    Err(CliError::Other(format!(
        "session-check failed: {}",
        tally.failures.join(", ")
    )))
}

/// Runs the check against a printer.
pub(crate) async fn run(target: &Target, rounds: u32) -> Result<(), CliError> {
    let (mqtt_tls, mqtt_log) = RecordingTls::new(build_cli_tls_connector(TlsVersions::Default)?);
    let (camera_tls, camera_log) =
        RecordingTls::new(build_cli_tls_connector(TlsVersions::Default)?);
    let mut client = target
        .printer_with_tls(mqtt_tls)?
        .with_camera(camera_tls, TokioRawStreamFactory);
    println!(
        "{rounds} rounds. The chamber light is switched; nothing moves or heats. Don't use the \
         printer's screen meanwhile."
    );
    let tally = run_rounds(&mut client, &mqtt_log, &camera_log, rounds, CAMERA_PAUSE).await;
    summarize(&tally)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::client::{ACCESS_CODE, SERIAL, spawn_broker, test_identity};
    use crate::common::io::{
        DummyTlsConnector, FastTimer, QueueFactory, StallingCloseTlsConnector,
    };
    use crate::common::mock_camera::run_mock_camera_server;
    use crate::common::mock_mqtt::{build_publish, handle_mqtt_handshake, read_packet};
    use bambino::io::tokio::TokioTimer;
    use bambino::models::PrinterModel;
    use serde_json::{Value, json};
    use tokio::io::{AsyncWriteExt, DuplexStream};

    /// Every light state the client asked for, as one broker per round saw it.
    type Lights = Arc<Mutex<Vec<String>>>;

    /// One connection's broker: answers every request, except that `ledctrl` gets no reply when `mute_led`.
    async fn broker(mut stream: DuplexStream, lights: Lights, diameter: &str, mute_led: bool) {
        handle_mqtt_handshake(&mut stream).await;
        let topic = format!("device/{SERIAL}/report");
        let mut queries = 0;
        while let Ok((header, packet)) = read_packet(&mut stream).await {
            if header >> 4 != 3 {
                continue;
            }
            let topic_len = usize::from(u16::from_be_bytes([packet[0], packet[1]]));
            let sent: Value = serde_json::from_slice(&packet[topic_len + 4..]).expect("JSON");
            let reply = if sent["info"]["command"] == "get_version" {
                json!({"info": {
                    "command": "get_version",
                    "sequence_id": sent["info"]["sequence_id"],
                    "module": [{"name": "ota", "sw_ver": "01.09.00.00", "hw_ver": "", "sn": ""}],
                }})
            } else if sent["pushing"]["command"] == "pushall" {
                let mut print = json!({
                    "command": "push_status",
                    "gcode_state": "IDLE",
                    "nozzle_diameter": diameter,
                    "lights_report": [{"node": "chamber_light", "mode": "on"}],
                });
                for i in 0..40 {
                    print[format!("filler_{i}")] = 0.into();
                }
                json!({ "print": print })
            } else if sent["print"]["command"] == "extrusion_cali_get" {
                let asked = &sent["print"]["nozzle_diameter"];
                // The first two are the connect asking a P1S about Developer Mode.
                queries += 1;
                assert!(asked == "0.6" || queries <= 2, "{sent}");
                json!({"print": {
                    "command": "extrusion_cali_get",
                    "sequence_id": sent["print"]["sequence_id"],
                    "nozzle_diameter": asked,
                    "filaments": [],
                }})
            } else {
                assert_eq!(sent["system"]["command"], "ledctrl", "{sent}");
                let mode = sent["system"]["led_mode"].as_str().expect("a mode");
                lights.lock().unwrap().push(mode.into());
                if mute_led {
                    continue;
                }
                json!({"system": {
                    "command": "ledctrl",
                    "sequence_id": sent["system"]["sequence_id"],
                    "result": "success",
                }})
            };
            let reply = build_publish(&topic, 1, &serde_json::to_vec(&reply).unwrap());
            if stream.write_all(&reply).await.is_err() {
                break;
            }
        }
    }

    /// Runs `rounds` on `model`, with one broker per entry of `mute_led` (whether it ignores `ledctrl`).
    async fn check(
        model: PrinterModel,
        rounds: u32,
        mute_led: &[bool],
        cameras: usize,
    ) -> (Tally, Vec<String>) {
        let lights = Lights::default();
        let mqtt = QueueFactory::default();
        for &mute in mute_led {
            let lights = lights.clone();
            let (stream, _) = spawn_broker(move |s| broker(s, lights, "0.6", mute));
            mqtt.push(stream);
        }
        let camera = QueueFactory::default();
        for _ in 0..cameras {
            let (stream, _) = spawn_broker(|s| run_mock_camera_server(s, ACCESS_CODE, 1));
            camera.push(stream);
        }
        let (mqtt_tls, mqtt_log) = RecordingTls::new(DummyTlsConnector);
        let (camera_tls, camera_log) = RecordingTls::new(DummyTlsConnector);
        let mut client = PrinterClient::new(mqtt_tls, mqtt, test_identity(model))
            .with_timer(TokioTimer::new())
            .with_command_timeout(Some(Duration::from_millis(300)))
            .with_camera(camera_tls, camera);
        let tally = run_rounds(&mut client, &mqtt_log, &camera_log, rounds, Duration::ZERO).await;
        let lights = lights.lock().unwrap().clone();
        (tally, lights)
    }

    #[tokio::test]
    async fn every_step_passes_and_the_light_is_restored() {
        let (tally, lights) = check(PrinterModel::P1S, 2, &[false, false], 2).await;
        assert!(tally.failures.is_empty(), "{:?}", tally.failures);
        // Ten steps a round: eight over MQTT, two with the camera.
        assert_eq!((tally.passed, tally.skipped), (20, 0));
        assert_eq!(lights, ["off", "on", "off", "on"]);
        assert!(summarize(&tally).is_ok());
    }

    #[tokio::test]
    async fn a_model_without_the_binary_camera_skips_it() {
        let (tally, _) = check(PrinterModel::X1C, 1, &[false], 0).await;
        assert!(tally.failures.is_empty(), "{:?}", tally.failures);
        assert_eq!((tally.passed, tally.skipped), (8, 1));
    }

    #[tokio::test]
    async fn a_failed_step_does_not_hide_the_later_ones() {
        // The first session never answers `ledctrl`; the camera refuses every dial.
        let (tally, _) = check(PrinterModel::P1S, 2, &[true, false], 0).await;
        assert_eq!(
            tally.failures,
            [
                "round 1 set_led+await_ack",
                "round 1 restore light",
                "round 1 read_camera_frame",
                "round 2 read_camera_frame",
            ]
        );
        assert_eq!(tally.passed, 14);
        assert!(summarize(&tally).is_err());
    }

    #[tokio::test]
    async fn a_failed_connect_still_runs_the_camera_and_the_next_round() {
        let (tally, _) = check(PrinterModel::P1S, 2, &[false], 2).await;
        assert_eq!(tally.failures, ["round 2 connect_mqtt"]);
        assert_eq!(tally.passed, 12);
    }

    /// The library gives up on a stalled close and returns nothing; the check has to notice.
    #[tokio::test]
    async fn a_close_that_never_finishes_is_a_failure() {
        let camera = QueueFactory::default();
        let (stream, _) = spawn_broker(|s| async move {
            run_mock_camera_server(s, ACCESS_CODE, 1).await;
        });
        camera.push(stream);
        let (tls, log) = RecordingTls::new(StallingCloseTlsConnector);
        let mut client = PrinterClient::new(
            DummyTlsConnector,
            QueueFactory::default(),
            test_identity(PrinterModel::P1S),
        )
        .with_timer(FastTimer)
        .with_camera(tls, camera);
        let tally = run_rounds(&mut client, &CloseLog::default(), &log, 1, Duration::ZERO).await;
        assert_eq!(
            tally.failures,
            ["round 1 connect_mqtt", "round 1 disconnect_camera"]
        );
    }

    #[test]
    fn a_close_is_judged_by_its_result_and_its_time() {
        let long_ago = Instant::now()
            .checked_sub(SLOW_CLOSE)
            .expect("uptime over 5 s");
        for (close, started, passes) in [
            (Close::Finished(Ok(())), Instant::now(), true),
            (Close::Finished(Ok(())), long_ago, false),
            (Close::Finished(Err("reset".into())), Instant::now(), false),
            (Close::Unfinished, Instant::now(), false),
            (Close::NotCalled, Instant::now(), false),
        ] {
            let log = CloseLog::default();
            log.set(close.clone());
            let mut tally = Tally::default();
            tally.close("disconnect", started, &log);
            assert_eq!(tally.failures.is_empty(), passes, "{close:?}");
        }
    }
}
