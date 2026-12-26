//! # Client Coordinator — Connection Lifecycle / Reconnect Tests
//!
//! Split from the "Command-response round-trip tests" section of the former
//! `client_test.rs` (see issue #35).

use std::sync::Arc;
use tokio::sync::Mutex;

use bambino::camera::binary::BinaryCameraStream;
use bambino::client::{
    Channel, CommandHandle, CommandOutcome, DummyFactory, DummyRawIo, DummyTimer, DummyTls,
    PrinterClient, TelemetryEvent,
};
use bambino::error::Error;
use bambino::ftps::FtpsClient;
use bambino::io::tokio::TokioTimer;
use bambino::io::{SocketError, TokioIo};
use bambino::models::PrinterModel;
use bambino::mqtt::PrintJobConfig;
use tokio::io::{AsyncWriteExt, DuplexStream};

use crate::common::client::{
    SERIAL, connect_idle_client, connect_test_mqtt, spawn_broker, test_identity, with_broker,
};
use crate::common::io::{
    CloseCountingTlsConnector, DataContainer, DummyTlsConnector, FastTimer,
    HostCapturingTlsConnector, MockDataStreamFactory, StallingCloseTlsConnector,
};
use crate::common::mock_ftps;
use crate::common::mock_mqtt::{
    ReportPublisher, build_publish, handle_mqtt_handshake, read_publish_payload,
};

#[tokio::test]
async fn test_connect_all_reports_rtsps_camera_as_not_attempted() {
    // ensure_camera() returns ModelMismatch on an RTSPS model, but connect_all() must
    // report that channel as None ("not attempted") instead. An RTSPS camera is a channel
    // that does not apply to this printer rather than a failure, and surfacing it as an
    // Err would hand every P2S/X2D consumer a guaranteed error on an otherwise clean
    // connect. This is the one place connect_all() deliberately diverges from the
    // sequential path, so it gets its own test.

    // The broker drops the session after `get_version`, which connect_all() tolerates.
    let (client, broker_task) = with_broker(SERIAL, PrinterModel::P2S, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await;
    })
    .await;
    let mut client = client.with_camera(DummyTlsConnector, MockDataStreamFactory::empty());
    let outcome = client.connect_all().await;

    assert!(
        outcome.camera.is_none(),
        "RTSPS camera must be reported as not attempted, got {:?}",
        outcome.camera
    );
    assert!(
        outcome.mqtt.is_none(),
        "MQTT was already connected via from_mqtt(), so it must not be re-attempted"
    );
    assert!(
        outcome.ftps.is_none(),
        "FTPS was never configured, so it must be reported as not attempted, not as an error"
    );

    broker_task.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_connect_all_connects_mqtt_and_skips_unconfigured_channels() {
    // The common consumer shape: MQTT configured for a lazy dial, no .with_ftps() and no
    // .with_camera(). Configuration is the selection, so the two unconfigured channels are
    // skipped silently and only MQTT is dialled — and it must actually end up installed,
    // not merely reported as Ok.
    let (stream, broker_task) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        // connect_all() must run the same per-connection steps as ensure_mqtt(), including the
        // connect-time pushall that refills the telemetry cache (issue #287).
        let pushall = read_publish_payload(&mut server_stream).await;
        assert_eq!(
            pushall["pushing"]["command"], "pushall",
            "connect_all() must publish the connect-time pushall"
        );
    });
    let (factory, _) = MockDataStreamFactory::with_stream(stream);

    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S));

    assert!(
        !client.is_mqtt_connected(),
        "precondition: lazy, not yet dialled"
    );
    let outcome = client.connect_all().await;

    assert!(
        matches!(outcome.mqtt, Some(Ok(()))),
        "MQTT should have been dialled and connected, got {:?}",
        outcome.mqtt
    );
    assert!(
        client.is_mqtt_connected(),
        "a Some(Ok(())) outcome must mean the session is installed on the client"
    );
    assert!(outcome.ftps.is_none(), "FTPS was never configured");
    assert!(
        outcome.camera.is_none(),
        "camera was never configured, even though P1S uses the BinaryJpeg protocol"
    );

    broker_task.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_ensure_mqtt_reseed_skipped_without_real_clock() {
    // The wall-clock sequence-counter reseed in ensure_mqtt() is meant to stop two
    // independent sessions connecting to the same printer from both starting at the same
    // fixed counter. Under DummyTimer (the documented, first-class default when
    // .with_timer() isn't chained), now_millis() always returns 0, so reseeding
    // unconditionally would collide every default-configured client onto the same seed —
    // exactly the bug this guard prevents. Verify the first command after a lazy
    // ensure_mqtt() connect still carries the untouched default sequence ID (30001).
    let (stream, broker_task) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        // `ensure_mqtt()` publishes a connect-time pushall before returning, so it — not the
        // caller's command — mints the first sequence ID of the session.
        let pushall = read_publish_payload(&mut server_stream).await;
        assert_eq!(
            pushall["pushing"]["sequence_id"], "30001",
            "DummyTimer has no real clock — reseed must be skipped, not collapse every \
             default-configured client onto the same wall-clock seed"
        );
        let json = read_publish_payload(&mut server_stream).await;
        assert_eq!(
            json["print"]["sequence_id"], "30002",
            "the caller's first command must continue the untouched default sequence"
        );
    });
    let (factory, _) = MockDataStreamFactory::with_stream(stream);

    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S));

    client.send_gcode("G28").await.expect("send_gcode failed");

    broker_task.await.expect("mock broker task panicked");
}

#[tokio::test]
async fn test_first_lazy_command_carries_a_reseeded_sequence_id_with_a_real_clock() {
    // The complement of the DummyTimer test above. dispatch() used to mint the sequence ID
    // before publish_request() ran ensure_mqtt(), so the wall-clock reseed landed one command
    // too late and the *first* command of every lazily-connecting session still published the
    // fixed 30001 — precisely the cross-session collision the reseed exists to prevent, since
    // MQTT connects lazily by default and "construct, then immediately send" is the common
    // shape. With a real TimerProvider the first command must already be reseeded.
    let (stream, broker_task) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        // The connect-time pushall is itself minted after the reseed, so it must already be
        // off the fixed default — as must the caller's command behind it.
        let pushall = read_publish_payload(&mut server_stream).await;
        assert_ne!(
            pushall["pushing"]["sequence_id"], "30001",
            "with a real clock the reseed must complete before any sequence ID is minted"
        );
        let json = read_publish_payload(&mut server_stream).await;
        assert_ne!(
            json["print"]["sequence_id"], "30001",
            "with a real clock the reseed must complete before the first command's \
             sequence ID is minted, not after it"
        );
        let seq: u64 = json["print"]["sequence_id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (30_000..i32::MAX as u64).contains(&seq),
            "a reseeded id must stay above the printer's push_status counter and BambuStudio's \
             reserved 20000..30000 range, got {seq}"
        );
    });
    let (factory, _) = MockDataStreamFactory::with_stream(stream);

    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S))
            .with_timer(bambino::io::tokio::TokioTimer::new());

    client.send_gcode("G28").await.expect("send_gcode failed");

    broker_task.await.expect("mock broker task panicked");
}

/// Regression test for GitHub issue #293: `disconnect_mqtt()` must shut the TLS session down
/// through [`TlsConnector::close`] before releasing it, not just drop it.
///
/// Dropping alone already returns the memory — the slot goes to `None` in the same call — but
/// it sends no `close_notify`, so the printer sees a truncated connection on every ordinary
/// disconnect. `TlsConnector::close` defaults to a no-op, so forgetting the call is silent;
/// this counts it.
#[tokio::test]
async fn test_disconnect_mqtt_closes_the_tls_session() {
    // The broker returns its stream: a failed connect-time pushall would poison the session,
    // which is then dropped without a close.
    let (stream, broker_task) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        read_publish_payload(&mut server_stream).await;
        server_stream
    });

    let (connector, closes) = CloseCountingTlsConnector::new();
    let mut client = PrinterClient::new(
        connector,
        MockDataStreamFactory::empty(),
        test_identity(PrinterModel::P1S),
    );
    client
        .attach_mqtt(connect_test_mqtt(stream, SERIAL).await)
        .await;
    let _server_stream = broker_task.await.expect("mock broker task panicked");

    client.disconnect_mqtt().await;
    assert_eq!(
        closes.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "disconnect_mqtt must close the TLS session before dropping it"
    );
}

/// A poisoned MQTT session is dropped without a close (#857).
///
/// Its last write may still be stuck behind a full send buffer, and the redial would wait on the
/// close before it starts.
#[tokio::test]
async fn test_poisoned_mqtt_session_is_dropped_without_a_close() {
    let (stream, broker_task) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        read_publish_payload(&mut server_stream).await;
    });
    let (connector, closes) = CloseCountingTlsConnector::new();
    let mut client = PrinterClient::new(
        connector,
        MockDataStreamFactory::empty(),
        test_identity(PrinterModel::P1S),
    );
    client
        .attach_mqtt(connect_test_mqtt(stream, SERIAL).await)
        .await;
    broker_task.await.expect("mock broker task panicked");

    let failed = client.pause_print().await;
    assert!(failed.is_err(), "write to a dropped peer must fail");
    client.disconnect_mqtt().await;
    assert!(!client.is_mqtt_connected());
    assert_eq!(
        closes.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "there is no orderly shutdown to negotiate on a poisoned session"
    );
}

/// A close that never completes ends at its deadline and still clears the slot (#857).
#[tokio::test]
async fn test_disconnect_mqtt_gives_up_on_a_stalled_close() {
    let (stream, broker_task) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        read_publish_payload(&mut server_stream).await;
        server_stream
    });
    let mut client = PrinterClient::new(
        StallingCloseTlsConnector,
        MockDataStreamFactory::empty(),
        test_identity(PrinterModel::P1S),
    )
    .with_timer(FastTimer);
    client
        .attach_mqtt(connect_test_mqtt(stream, SERIAL).await)
        .await;
    let _server_stream = broker_task.await.expect("mock broker task panicked");

    tokio::time::timeout(std::time::Duration::from_secs(10), client.disconnect_mqtt())
        .await
        .expect("disconnect_mqtt must not wait forever on the close");
    assert!(!client.is_mqtt_connected());
}

#[tokio::test]
async fn test_disconnect_and_attach_mqtt_recovers_dead_session() {
    // Before disconnect_mqtt()/attach_mqtt() existed, a dead MQTT session (a
    // tick_zombie_check()-detected zombie, a transport error) had no supported recovery
    // path — ensure_mqtt()'s is_some() short-circuit kept handing back the same broken
    // stream forever, unlike disconnect_camera()/attach_camera() and
    // disconnect_ftps()/attach_ftps(). Verify disconnect clears the slot and attach
    // reinstalls a fresh connected client that telemetry keeps working through.
    let (mut client, broker_task_a) = connect_idle_client(PrinterModel::P1S).await;
    assert!(client.is_mqtt_connected());
    broker_task_a.await.expect("First broker task panicked");

    client.disconnect_mqtt().await;
    assert!(
        !client.is_mqtt_connected(),
        "disconnect_mqtt must clear self.mqtt"
    );

    let mut reports = ReportPublisher::new(SERIAL);
    let (stream_b, broker_task_b) = spawn_broker(|mut server_stream_b| async move {
        handle_mqtt_handshake(&mut server_stream_b).await;
        // attach_mqtt runs the same connect-time pushall a dialled session gets (#346).
        let pushall = read_publish_payload(&mut server_stream_b).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        reports
            .publish(
                &mut server_stream_b,
                br#"{"print":{"wifi_signal":"-60dBm"}}"#,
            )
            .await;
    });
    client
        .attach_mqtt(connect_test_mqtt(stream_b, SERIAL).await)
        .await;
    assert!(
        client.is_mqtt_connected(),
        "attach_mqtt must reinstall a session"
    );

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry should work over the reattached session");
    assert_eq!(client.telemetry().wifi_signal(), Some("-60dBm"));

    broker_task_b.await.expect("Second broker task panicked");
}

#[tokio::test]
async fn test_poisoned_mqtt_session_is_redialled_by_the_next_command() {
    // A failed write poisons the MQTT session for good (#306). `ensure_mqtt()` used to hand
    // the same session back, so every later command returned `ConnectionAborted` until the
    // caller noticed and called `disconnect_mqtt()` (#713). It now drops and redials.
    let (stream_a, broker_a) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        let pushall = read_publish_payload(&mut server_stream).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        // Dropping the stream makes the client's next write fail.
    });
    let (factory, container) = MockDataStreamFactory::with_stream(stream_a);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S));

    client
        .connect_all()
        .await
        .mqtt
        .unwrap()
        .expect("first dial");
    broker_a.await.expect("first broker panicked");

    let failed = client.pause_print().await;
    assert!(failed.is_err(), "write to a dropped peer must fail");

    // The second broker accepts the redial and sees the connect-time pushall, then the command.
    let (stream_b, broker_b) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        let pushall = read_publish_payload(&mut server_stream).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        let pause = read_publish_payload(&mut server_stream).await;
        assert_eq!(pause["print"]["command"], "pause");
    });
    *container.lock().await = Some(stream_b);

    client
        .pause_print()
        .await
        .expect("a poisoned session must be redialled, not handed back");
    broker_b.await.expect("second broker panicked");
}

/// The priming opt-out is the caller's setting, so neither the lazy dial nor a reconnect
/// undoes it (#839); turning it off primes again.
#[tokio::test]
async fn test_k_profile_prime_opt_out_holds_across_connects() {
    // `pause` marks the end of each query, so a prime shows up as a second get before it.
    async fn expect_gets(server: &mut DuplexStream, gets: usize) {
        handle_mqtt_handshake(server).await;
        let pushall = read_publish_payload(server).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        for _ in 0..gets {
            let get = read_publish_payload(server).await;
            assert_eq!(get["print"]["command"], "extrusion_cali_get");
        }
        let pause = read_publish_payload(server).await;
        assert_eq!(pause["print"]["command"], "pause");
    }
    let broker = |gets| {
        spawn_broker(move |mut server| async move {
            expect_gets(&mut server, gets).await;
            server
        })
    };

    macro_rules! query {
        ($client:ident) => {
            $client
                .request_k_profiles(None, None)
                .await
                .expect("request_k_profiles");
            $client.pause_print().await.expect("pause_print");
        };
    }

    let (stream, task) = broker(1);
    let (factory, container) = MockDataStreamFactory::with_stream(stream);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S));
    client.set_k_profile_primed(true);
    query!(client);
    task.await.expect("first broker panicked");

    let (stream, task) = broker(1);
    client.disconnect_mqtt().await;
    *container.lock().await = Some(stream);
    query!(client);
    task.await.expect("second broker panicked");

    let (stream, task) = broker(2);
    client.disconnect_mqtt().await;
    *container.lock().await = Some(stream);
    client.set_k_profile_primed(false);
    query!(client);
    task.await.expect("third broker panicked");
}

/// A rack state, filament change or print reported before the session was lost must not refuse a
/// print, since the checks run before anything redials (#880, #894).
#[tokio::test]
async fn test_start_print_ignores_a_busy_state_from_a_lost_session() {
    enum Lost {
        Poisoned,
        Disconnected,
        /// Redialed, and only the rack status reported again: the old reading count, print state
        /// and `ams_status` stay cached.
        Redialed,
    }
    // One at a time, so that no check hides another.
    let busy_states = [
        r#""device":{"holder":{"stat":11},"nozzle":{"state":16}}"#,
        r#""ams_status":262"#,
        r#""gcode_state":"RUNNING""#,
    ];
    for (n, (busy_fields, lost)) in busy_states
        .into_iter()
        .flat_map(|busy| {
            [Lost::Poisoned, Lost::Disconnected, Lost::Redialed].map(|lost| (busy, lost))
        })
        .enumerate()
    {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            let report = |fields: &str| format!(r#"{{"print":{{"ams":{{"ams":[]}},{fields}}}}}"#);
            let busy = report(busy_fields);
            let (stream_a, broker_a) = spawn_broker(move |mut server| async move {
                handle_mqtt_handshake(&mut server).await;
                read_publish_payload(&mut server).await; // the connect-time pushall
                read_publish_payload(&mut server).await; // connect_mqtt's get_version
                ReportPublisher::new(SERIAL)
                    .publish(&mut server, busy.as_bytes())
                    .await;
                // Dropping the stream makes the client's next write fail.
            });
            let (factory, container) = MockDataStreamFactory::with_stream(stream_a);
            let mut client =
                PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::H3C));
            client.connect_mqtt().await.expect("first dial");
            client.poll_telemetry().await.expect("report");
            broker_a.await.expect("first broker panicked");

            let idle = report(r#""device":{"holder":{"stat":0}}"#);
            let publish_idle = matches!(lost, Lost::Redialed);
            let (stream_b, broker_b) = spawn_broker(move |mut server| async move {
                handle_mqtt_handshake(&mut server).await;
                read_publish_payload(&mut server).await;
                if publish_idle {
                    read_publish_payload(&mut server).await; // the requested pushall
                    ReportPublisher::new(SERIAL)
                        .publish(&mut server, idle.as_bytes())
                        .await;
                }
                let job = read_publish_payload(&mut server).await;
                assert_eq!(job["print"]["command"], "project_file");
            });
            *container.lock().await = Some(stream_b);
            match lost {
                Lost::Poisoned => assert!(client.pause_print().await.is_err()),
                Lost::Disconnected => client.disconnect_mqtt().await,
                Lost::Redialed => {
                    client.disconnect_mqtt().await;
                    // Not `connect_mqtt()`, which waits for a `get_version` reply.
                    client.request_pushall().await.expect("redial");
                    // The old session's unanswered commands are delivered first, without a read.
                    while matches!(
                        client.poll_telemetry().await.expect("report"),
                        TelemetryEvent::Command { .. }
                    ) {}
                }
            }

            let job = PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode")
                .with_ams(vec![0])
                .model_unchecked();
            client.start_print(&job).await.expect("start_print");
            broker_b.await.expect("second broker panicked");
        })
        .await
        .unwrap_or_else(|_| panic!("variant {n} timed out"));
    }
}

/// A client that dials its MQTT session through `MockDataStreamFactory`, on a real clock.
type RedialingClient = PrinterClient<
    TokioIo<DuplexStream>,
    DummyTlsConnector,
    MockDataStreamFactory,
    TokioTimer,
    DummyRawIo,
    DummyTls,
    DummyFactory,
    DummyRawIo,
    DummyTls,
    DummyFactory,
>;

/// Long enough for a client task to reach a blocked write, short enough to wait out in a test.
const CANCEL_AFTER: std::time::Duration = std::time::Duration::from_millis(200);

/// A client whose session takes no more writes, with `report(pause's sequence id)` on the wire.
///
/// It has sent one `pause`, whose handle is returned. The next poll reads the report and then
/// blocks writing its PUBACK, so cancelling that poll is a write cancelled mid-frame. The factory
/// slot is empty: a test that expects a redial fills it.
async fn client_with_blocked_writes(
    report: fn(&str) -> String,
) -> (
    RedialingClient,
    CommandHandle,
    DataContainer,
    tokio::task::JoinHandle<()>,
) {
    /// `spawn_broker`'s duplex size.
    const BUFFER: usize = 8192;
    let (filled, writes_blocked) = tokio::sync::oneshot::channel::<()>();
    let (paused, pause_read) = tokio::sync::oneshot::channel::<()>();
    let (stream, broker) = spawn_broker(move |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await; // the connect-time pushall
        let pause = read_publish_payload(&mut server).await;
        paused.send(()).unwrap();
        writes_blocked.await.unwrap();
        let payload = report(pause["print"]["sequence_id"].as_str().unwrap());
        let topic = bambino::mqtt::report_topic(SERIAL);
        server
            .write_all(&build_publish(&topic, 1, payload.as_bytes()))
            .await
            .unwrap();
        // Reads nothing more, but keeps the connection open.
        std::future::pending::<()>().await;
        drop(server);
    });
    let (factory, container) = MockDataStreamFactory::with_stream(stream);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S))
            .with_timer(TokioTimer::new());
    client.set_command_timeout(Some(CANCEL_AFTER));
    let handle = client.pause_print().await.expect("pause_print failed");
    pause_read.await.unwrap();

    // One frame of exactly the buffer's size: fixed header (1 + 2), topic (2 + n), packet id (2).
    let overhead = 7 + bambino::mqtt::request_topic(SERIAL).len();
    client
        .mqtt()
        .await
        .unwrap()
        .publish_command(&vec![b' '; BUFFER - overhead], &TokioTimer::new())
        .await
        .expect("the filler must fit the buffer");
    filled.send(()).unwrap();
    (client, handle, container, broker)
}

fn running_report(_pause_seq: &str) -> String {
    r#"{"print":{"command":"push_status","gcode_state":"RUNNING"}}"#.to_string()
}

fn pause_echo(pause_seq: &str) -> String {
    format!(r#"{{"print":{{"command":"pause","sequence_id":"{pause_seq}","result":"success"}}}}"#)
}

/// Asserts that `client`'s very next command redials and goes out on the new session.
async fn assert_next_command_redials(client: &mut RedialingClient, container: &DataContainer) {
    let (stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let pushall = read_publish_payload(&mut server).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        let stop = read_publish_payload(&mut server).await;
        assert_eq!(stop["print"]["command"], "stop");
    });
    *container.lock().await = Some(stream);
    client
        .stop_print()
        .await
        .expect("the first command after a cancelled write must redial, not fail");
    broker.await.expect("second broker panicked");
}

#[tokio::test]
async fn test_command_after_a_cancelled_send_redials() {
    // Regression (#834): the session counted as healthy until the next write noticed the
    // cancelled one, so that command failed with `ConnectionAborted`.
    let (mut client, _, container, broker) = client_with_blocked_writes(running_report).await;
    let cancelled = tokio::time::timeout(CANCEL_AFTER, client.resume_print()).await;
    assert!(cancelled.is_err(), "the send must have been pending");

    assert_next_command_redials(&mut client, &container).await;
    broker.abort();
}

#[tokio::test]
async fn test_await_ack_timeout_during_a_blocked_puback_keeps_the_message_and_redials() {
    // The command timeout cancels the read `await_ack` is making, which here is a PUBACK write
    // (#834). What it had read must still be delivered, across a keepalive tick too.
    let (mut client, pause, container, broker) = client_with_blocked_writes(running_report).await;
    assert_eq!(
        client.await_ack(&pause).await.unwrap(),
        CommandOutcome::TimedOut
    );

    client
        .keepalive_tick()
        .await
        .expect("a tick must leave the session for the poll that follows");
    match client.poll_telemetry().await.expect("the parked report") {
        TelemetryEvent::Report(report, _) => assert_eq!(
            report.print.and_then(|print| print.gcode_state).as_deref(),
            Some("RUNNING")
        ),
        other => panic!("expected the parked report, got {other:?}"),
    }

    assert_next_command_redials(&mut client, &container).await;
    broker.abort();
}

#[tokio::test]
async fn test_await_ack_finds_the_reply_a_cancelled_poll_had_read() {
    // Redialing the poisoned session first would drop the reply and report `ConnectionLost`.
    let (mut client, pause, container, broker) = client_with_blocked_writes(pause_echo).await;
    let cancelled = tokio::time::timeout(CANCEL_AFTER, client.poll_telemetry()).await;
    assert!(
        cancelled.is_err(),
        "the PUBACK write must have been pending"
    );

    assert_eq!(
        client.await_ack(&pause).await.unwrap(),
        CommandOutcome::Accepted
    );
    assert_next_command_redials(&mut client, &container).await;
    broker.abort();
}

#[tokio::test]
async fn test_poll_raw_returns_the_message_a_cancelled_poll_had_read() {
    let (mut client, _, container, broker) = client_with_blocked_writes(running_report).await;
    let cancelled = tokio::time::timeout(CANCEL_AFTER, client.poll_raw()).await;
    assert!(
        cancelled.is_err(),
        "the PUBACK write must have been pending"
    );

    let message = client.poll_raw().await.expect("the parked report");
    assert_eq!(message.payload, running_report("").as_bytes());
    assert_next_command_redials(&mut client, &container).await;
    broker.abort();
}

#[tokio::test]
async fn test_poisoned_from_mqtt_session_fails_with_the_dial_error() {
    // A `from_mqtt()` client can't redial: its `PreConnected` factory's `dial()` errors. A
    // poisoned session there must surface that, not `ConnectionAborted` from the dead session.
    let (mut client, broker) = connect_idle_client(PrinterModel::P1S).await;
    drop(broker.await.expect("broker panicked"));

    let failed = client.pause_print().await;
    assert!(failed.is_err(), "write to a dropped peer must fail");

    let result = client.pause_print().await;
    assert!(
        matches!(
            result,
            Err(Error::Network(bambino::io::SocketError::NotConnected))
        ),
        "expected the PreConnected dial error, got {result:?}"
    );
    assert!(
        !client.is_mqtt_connected(),
        "the poisoned session must have been dropped"
    );
}

#[tokio::test]
async fn test_ensure_ftps_retries_after_failed_dial() {
    // ensure_ftps() used to .take() ftps_config before attempting the dial, so a
    // failed attempt (including a connect_timeout_secs timeout on a slow LAN) permanently
    // discarded it — every later call would then report the misleading "FTPS not
    // configured" error instead of retrying. MockDataStreamFactory's dial() fails with
    // ConnectionRefused whenever its stream container is empty, so two consecutive calls
    // over the same never-populated container must both fail the *same* dial-level way,
    // never degrading into "not configured" (which would mean the config got dropped after
    // the first attempt).
    let factory = MockDataStreamFactory::empty();

    let mut client = PrinterClient::new(
        DummyTlsConnector,
        DummyFactory,
        test_identity(PrinterModel::P1S),
    )
    .with_ftps(DummyTlsConnector, factory);

    for attempt in 1..=2 {
        let result = client.ftps().await;
        assert!(
            matches!(result, Err(Error::Network(_))),
            "attempt {attempt}: expected the dial failure to surface as Network, not \
             degrade into \"FTPS not configured\" from a config consumed on a prior failed \
             attempt, got {:?}",
            result.map(|_| ())
        );
    }
}

#[tokio::test]
async fn test_disconnect_ftps_clears_ftps_for_clean_reconnect() {
    // A poisoned FTPS session must not be handed back: `ftps()` disconnects it through the FTPS
    // config, which stays in place, and redials (#448).
    //
    // The FTPS client is genuinely poisoned first, via a control-channel transport failure
    // (`.claude/rules/ftps-poisoning.md`) — without that this test only reproved that
    // `ftps_config` is consumed on first connect, an unrelated invariant already covered
    // elsewhere, and broken code resetting `self.ftps` on the ordinary-disconnect path only
    // would still have passed.
    let (client_control, server_control) = tokio::io::duplex(8192);

    // `ensure_ftps()` fetches its raw control stream via the factory, so the mock data
    // stream is preloaded with the client side of the duplex pair up front.
    let (factory, data_container) =
        MockDataStreamFactory::with_stream(TokioIo::new(client_control));

    // Acks the handshake, reads DELE, then drops the control stream without replying.
    let server_handle = tokio::spawn(mock_ftps::run_mock_server_dele_connection_drop(
        server_control,
    ));

    let mut client = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S))
        .with_ftps(DummyTlsConnector, factory);

    let mut ftps = client
        .ftps()
        .await
        .expect("first ftps() call should connect via the mock FTPS handshake");
    assert!(matches!(
        ftps.delete_file("/model/job.3mf").await,
        Err(Error::Network(_))
    ));
    // Poisoned now: it no longer counts as connected.
    assert!(!client.is_ftps_connected());
    server_handle.await.expect("Mock server panicked");

    // The next `ftps()` replaces the poisoned session: `disconnect_ftps()` closes it through the
    // FTPS config's connector, which stays in place, and the same factory dials a fresh control
    // stream.
    let (fresh_control, fresh_server_control) = tokio::io::duplex(8192);
    *data_container.lock().await = Some(TokioIo::new(fresh_control));
    let fresh_handle = tokio::spawn(mock_ftps::run_mock_server_disconnect(fresh_server_control));
    client
        .ftps()
        .await
        .expect("ftps() should redial over the poisoned session");
    assert!(client.is_ftps_connected());

    client.disconnect_ftps().await;
    assert!(!client.is_ftps_connected());
    fresh_handle.await.expect("Fresh mock server panicked");
}

#[tokio::test]
async fn test_connect_all_redials_a_poisoned_ftps_session() {
    // `connect_all()` used to count a poisoned FTPS session as connected and report the channel
    // as not attempted (#739). It now disconnects it first, as `ensure_ftps()` does.
    let (client_control, server_control) = tokio::io::duplex(8192);
    let (factory, data_container) =
        MockDataStreamFactory::with_stream(TokioIo::new(client_control));
    let server_handle = tokio::spawn(mock_ftps::run_mock_server_dele_connection_drop(
        server_control,
    ));
    let mut client = PrinterClient::new(
        DummyTlsConnector,
        MockDataStreamFactory::empty(),
        test_identity(PrinterModel::P1S),
    )
    .with_ftps(DummyTlsConnector, factory);
    let mut ftps = client.ftps().await.expect("first ftps() call connects");
    assert!(matches!(
        ftps.delete_file("/model/job.3mf").await,
        Err(Error::Network(_))
    ));
    assert!(!client.is_ftps_connected(), "poisoned");
    server_handle.await.expect("Mock server panicked");

    let (fresh_control, fresh_server_control) = tokio::io::duplex(8192);
    *data_container.lock().await = Some(TokioIo::new(fresh_control));
    let fresh_handle = tokio::spawn(mock_ftps::run_mock_server_disconnect(fresh_server_control));

    let outcome = client.connect_all().await;
    assert!(
        matches!(outcome.ftps, Some(Ok(()))),
        "the poisoned FTPS session must be redialed, got {:?}",
        outcome.ftps
    );
    assert!(client.is_ftps_connected());

    client.disconnect_ftps().await;
    fresh_handle.await.expect("Fresh mock server panicked");
}

#[tokio::test]
async fn test_connect_all_redials_a_poisoned_mqtt_session() {
    // The MQTT half of #739.
    let (stream_a, broker_a) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        let pushall = read_publish_payload(&mut server_stream).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
    });
    let (factory, container) = MockDataStreamFactory::with_stream(stream_a);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S));
    client
        .connect_all()
        .await
        .mqtt
        .unwrap()
        .expect("first dial");
    broker_a.await.expect("first broker panicked");
    assert!(
        client.pause_print().await.is_err(),
        "write to a dropped peer must fail"
    );

    let (stream_b, broker_b) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        let pushall = read_publish_payload(&mut server_stream).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
    });
    *container.lock().await = Some(stream_b);

    let outcome = client.connect_all().await;
    assert!(
        matches!(outcome.mqtt, Some(Ok(()))),
        "the poisoned MQTT session must be redialed, got {:?}",
        outcome.mqtt
    );
    assert!(client.is_mqtt_connected());
    broker_b.await.expect("second broker panicked");
}

#[tokio::test]
async fn test_attach_ftps_installs_a_connected_session() {
    let (fresh_control, fresh_server_control) = tokio::io::duplex(8192);
    let fresh_container = Arc::new(Mutex::new(None));
    let fresh_handle = tokio::spawn(mock_ftps::run_mock_server_disconnect(fresh_server_control));
    let identity = test_identity(PrinterModel::P1S);
    let fresh_ftps = FtpsClient::connect(
        TokioIo::new(fresh_control),
        &DummyTlsConnector,
        &identity,
        &DummyTimer,
        bambino::ftps::TlsVersionCheck::Enforce,
    )
    .await
    .expect("fresh FTPS handshake failed");

    let mut client = PrinterClient::new(DummyTls, DummyFactory, identity)
        .with_ftps(DummyTlsConnector, MockDataStreamFactory::empty());
    client
        .attach_ftps(
            DummyTlsConnector,
            MockDataStreamFactory::new(fresh_container),
            fresh_ftps,
        )
        .await;
    assert!(client.is_ftps_connected());
    client.disconnect_ftps().await;
    fresh_handle.await.expect("Fresh mock server panicked");
}

#[tokio::test]
async fn test_camera_trio_unconfigured_error() {
    // No test exercised the camera trio's "not configured" branch — the same case
    // FTPS's disconnect_ftps/re-ftps() test above covers for the FTPS trio
    // (see "FTPS not configured" a few tests up). A PrinterClient that never called
    // .with_camera()/.attach_camera() must fail read_camera_frame()/camera() with a clear
    // NotConfigured, not a panic or a misleading dial-level error.
    let mut client = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S));
    assert!(!client.is_camera_connected());

    let result = client.read_camera_frame().await;
    assert!(
        matches!(result, Err(Error::NotConfigured(_))),
        "expected NotConfigured on an unconfigured client, got {:?}",
        result.map(|_| ())
    );
    assert!(!client.is_camera_connected());
}

#[tokio::test]
async fn test_ensure_mqtt_bounds_post_dial_handshake_by_connect_timeout() {
    // `ensure_mqtt()`'s connect-timeout race must cover the full
    // dial+TLS+`MqttClient::connect()` handshake, not just dial+TLS (see
    // `.claude/rules/connect-timeouts.md`). Simulate a peer
    // that completes TCP/TLS but never sends CONNACK — the duplex's server side is left
    // idle forever, so any read from the client side blocks indefinitely unless the
    // handshake itself is inside the timeout race.
    let (client_stream, _server_stream) = tokio::io::duplex(8192);
    let (factory, _) = MockDataStreamFactory::with_stream(TokioIo::new(client_stream));

    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S))
            .with_timer(bambino::io::tokio::TokioTimer::new())
            .with_connect_timeout(Some(std::time::Duration::from_secs(1)));

    let result = tokio::time::timeout(std::time::Duration::from_secs(5), client.connect_mqtt())
        .await
        .expect("connect_mqtt() must return within the 5s test safety margin, not hang forever");

    assert!(
        matches!(result, Err(Error::Network(_))),
        "expected a bounded Network(TimedOut) once connect_timeout_secs elapses \
         mid-CONNACK-handshake, got {:?}",
        result.map(|_| ())
    );
}

#[tokio::test]
async fn test_with_connect_timeout_zero_disables_timeout() {
    // connect_timeout_secs == 0 used to race against timer.sleep(Duration::from_secs(0)),
    // which resolves near-instantly and wins the race against the dial+TLS+handshake future on
    // nearly every attempt — making `0` mean "always fail immediately" instead of "disabled,"
    // unlike the sibling `command_timeout_secs` field's documented "0 disables" convention.
    // With a real (non-stalled) peer completing the handshake, connect_mqtt() must now succeed.
    let (stream, broker_task) = spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
    });
    let (factory, _) = MockDataStreamFactory::with_stream(stream);

    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S))
            .with_timer(bambino::io::tokio::TokioTimer::new())
            .with_connect_timeout(None);

    let result = tokio::time::timeout(std::time::Duration::from_secs(5), client.connect_mqtt())
        .await
        .expect("connect_mqtt() must return within the 5s test safety margin, not hang forever");

    assert!(
        result.is_ok(),
        "connect_timeout_secs == 0 must disable the timeout, not fail immediately, got {:?}",
        result.map(|_| ())
    );

    broker_task.await.expect("mock broker task panicked");
}

/// Regression test for `.claude/rules/tls-identity-sni.md`: `ensure_mqtt()`'s TLS connect
/// must send the printer's serial as SNI/identity, never the IP.
#[tokio::test]
async fn test_ensure_mqtt_connects_tls_with_serial_not_ip() {
    let (client_stream, _server_stream) = tokio::io::duplex(8192);
    let (factory, _) = MockDataStreamFactory::with_stream(TokioIo::new(client_stream));

    let (connector, captured_host) = HostCapturingTlsConnector::new();
    let mut client = PrinterClient::new(connector, factory, test_identity(PrinterModel::P1S))
        .with_timer(bambino::io::tokio::TokioTimer::new())
        .with_connect_timeout(Some(std::time::Duration::from_secs(1)));

    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), client.connect_mqtt()).await;

    assert_eq!(
        captured_host.lock().await.as_deref(),
        Some(SERIAL),
        "MQTT TLS connect must use the serial, not the IP, as SNI/identity"
    );
}

#[tokio::test]
async fn test_with_ftps_on_from_mqtt_client_reports_not_configured() {
    // A from_mqtt() client has no ip or access code to dial FTPS with. with_ftps() used to
    // panic at the builder; the first FTPS call now returns NotConfigured instead (#449).
    let (client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    let mut client = client.with_ftps(
        crate::common::io::DummyTlsConnector,
        MockDataStreamFactory::empty(),
    );
    let result = client.connect_ftps().await;
    assert!(
        matches!(result, Err(Error::NotConfigured(_))),
        "expected NotConfigured, got {result:?}"
    );

    broker_task.await.expect("mock broker task panicked");
}

#[tokio::test]
async fn test_connect_all_fetches_firmware_on_a_connected_session() {
    // connect_all() used to ask for the version only when it had dialled MQTT itself (#859).
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server| async move {
            handle_mqtt_handshake(&mut server).await;
            let request = read_publish_payload(&mut server).await;
            assert_eq!(request["info"]["command"], "get_version");
            // Dropping the stream ends the wait; a printer that doesn't answer isn't a failure.
        })
        .await;

    let outcome = client.connect_all().await;

    assert!(outcome.mqtt.is_none(), "got {:?}", outcome.mqtt);
    assert_eq!(outcome.errors().count(), 0);
    tokio::time::timeout(std::time::Duration::from_secs(5), broker_task)
        .await
        .expect("connect_all() never asked for the firmware version")
        .expect("broker task panicked");
}

#[tokio::test]
async fn test_attached_camera_on_from_mqtt_client_is_not_configured_after_disconnect() {
    let (client, broker_task) = connect_idle_client(PrinterModel::P1S).await;
    let (stream, _peer) = tokio::io::duplex(64);
    let mut client = client.with_attached_camera(
        DummyTlsConnector,
        BinaryCameraStream::new(TokioIo::new(stream)),
    );
    client.disconnect_camera().await;

    let result = client.connect_camera().await;
    assert!(
        matches!(&result, Err(Error::NotConfigured(m)) if m.contains(".attach_camera()")),
        "got {result:?}"
    );
    broker_task.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_attached_camera_on_a_dialable_client_fails_with_the_dial_error() {
    let (stream, _peer) = tokio::io::duplex(64);
    let mut client = PrinterClient::new(
        DummyTlsConnector,
        MockDataStreamFactory::empty(),
        test_identity(PrinterModel::P1S),
    )
    .with_attached_camera(
        DummyTlsConnector,
        BinaryCameraStream::new(TokioIo::new(stream)),
    );
    client.disconnect_camera().await;

    let outcome = client.connect_all().await;
    let camera_error = outcome
        .errors()
        .find(|(channel, _)| *channel == Channel::Camera);
    assert!(
        matches!(
            camera_error,
            Some((_, Error::Network(SocketError::NotConnected)))
        ),
        "got {camera_error:?}"
    );
}
