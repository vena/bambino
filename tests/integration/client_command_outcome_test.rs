//! # Command Outcome Tests
//!
//! Every echoing command a `PrinterClient` publishes must end in exactly one
//! `CommandOutcome`, delivered through `poll_telemetry()` as `TelemetryEvent::Command` or
//! returned by `await_ack()` — never both, never neither (issues #282, #284, #285).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bambino::client::{
    AckExpectation, CommandHandle, CommandOutcome, CommandRefusal, DummyTimer, PrinterClient,
    TelemetryEvent,
};
use bambino::error::Error;
use bambino::io::tokio::TokioTimer;
use bambino::io::{SocketError, TimerError, TimerProvider, TokioIo};
use bambino::models::PrinterModel;
use tokio::io::{AsyncWriteExt, DuplexStream};

use crate::common::client::{SERIAL, spawn_broker, test_identity, with_broker};
use crate::common::io::{DummyTlsConnector, FastClock, MockDataStreamFactory};
use crate::common::mock_mqtt::{
    PACKET_TYPE_PINGREQ, PACKET_TYPE_PUBACK, ReportPublisher, build_publish, handle_mqtt_handshake,
    read_packet, read_publish_payload, run_mock_mqtt_broker,
};

/// A real-clock timer whose `now_millis()` only moves when a test advances it, so a deadline
/// can be crossed without sleeping through it.
#[derive(Clone, Default)]
struct ManualClock(Arc<AtomicU64>);

impl ManualClock {
    fn advance_ms(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl TimerProvider for ManualClock {
    async fn sleep(&self, duration: core::time::Duration) -> Result<(), TimerError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn now_millis(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Reads the client's next command and returns its `(wrapper, command, sequence_id)`.
async fn read_command(stream: &mut DuplexStream) -> (String, String, String) {
    let json = read_publish_payload(stream).await;
    let (wrapper, inner) = json.as_object().unwrap().iter().next().unwrap();
    (
        wrapper.clone(),
        inner["command"].as_str().unwrap().to_string(),
        inner["sequence_id"].as_str().unwrap().to_string(),
    )
}

#[tokio::test]
async fn test_echo_resolves_its_command_with_the_decoded_verdict() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let mut reports = ReportPublisher::new(SERIAL);

            let (_, command, seq) = read_command(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    r#"{"print":{"command":"push_status","sequence_id":"58","home_flag":7}}"#.as_bytes(),
                )
                .await;
            reports
                .publish(
                    &mut server_stream,
                    format!(r#"{{"print":{{"command":"{command}","sequence_id":"{seq}","result":"success","reason":"success"}}}}"#).as_bytes(),
                )
                .await;

            // A system-wrapped refusal answers the second command.
            let (wrapper, command, seq) = read_command(&mut server_stream).await;
            assert_eq!(wrapper, "system");
            reports
                .publish(
                    &mut server_stream,
                    format!(r#"{{"system":{{"command":"{command}","sequence_id":"{seq}","result":"failed","reason":"mqtt message verify failed"}}}}"#).as_bytes(),
                )
                .await;
            })
        .await;

    let gcode = client.send_gcode("G28").await.expect("send_gcode failed");
    assert!(matches!(
        client.poll_telemetry().await.unwrap(),
        TelemetryEvent::Report(..)
    ));
    match client.poll_telemetry().await.unwrap() {
        TelemetryEvent::Command(resolution, raw) => {
            assert_eq!(resolution.handle, gcode);
            assert_eq!(resolution.outcome, CommandOutcome::Accepted);
            assert!(raw.is_some(), "an echo-decided outcome carries its message");
        }
        other => panic!("expected the gcode_line outcome, got {other:?}"),
    }

    // An accepted `print` command shows that Developer Mode is on, which is an event of its own.
    assert!(matches!(
        client.poll_telemetry().await.expect("control access"),
        TelemetryEvent::ControlAccess(_)
    ));

    let led = client
        .set_led(bambino::client::LedNode::Chamber, true)
        .await
        .expect("set_led failed");
    match client.poll_telemetry().await.unwrap() {
        TelemetryEvent::Command(resolution, _) => {
            assert_eq!(resolution.handle, led);
            assert_eq!(
                resolution.outcome,
                CommandOutcome::Refused(CommandRefusal {
                    result: Some("failed".into()),
                    reason: Some("mqtt message verify failed".into()),
                    err_code: None,
                    errno: None,
                })
            );
        }
        other => panic!("expected the ledctrl outcome, got {other:?}"),
    }

    broker_task.await.expect("broker task panicked");
}

/// Issue #282: a `system`-wrapped echo deserializes as an empty `TelemetryReport`, so it used
/// to surface as `TelemetryEvent::Report`. An echo for a `sequence_id` this client never sent
/// — another client's command on the shared report topic — must be `Unknown`.
#[tokio::test]
async fn test_foreign_echo_under_any_wrapper_is_unknown() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let mut reports = ReportPublisher::new(SERIAL);
            reports
                .publish(
                    &mut server_stream,
                    r#"{"system":{"command":"ledctrl","sequence_id":"20001","result":"success","reason":"success"}}"#.as_bytes(),
                )
                .await;
            reports
                .publish(
                    &mut server_stream,
                    r#"{"print":{"command":"pause","sequence_id":"0","result":"success"}}"#.as_bytes(),
                )
                .await;
            })
        .await;

    for _ in 0..2 {
        let event = client.poll_telemetry().await.unwrap();
        assert!(
            matches!(event, TelemetryEvent::Unknown(_)),
            "a foreign command echo must be Unknown, got {event:?}"
        );
    }

    broker_task.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_unanswered_command_times_out_at_its_deadline() {
    let (client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            read_command(&mut server_stream).await;
            // No echo: the printer never answers.
        })
        .await;

    let clock = ManualClock::default();
    let mut client = client.with_timer(clock.clone());
    client.set_command_timeout(Some(std::time::Duration::from_secs(5)));

    let handle = client.pause_print().await.expect("pause_print failed");
    broker_task.await.expect("broker task panicked");

    clock.advance_ms(5_000);
    match client.poll_telemetry().await.unwrap() {
        TelemetryEvent::Command(resolution, raw) => {
            assert_eq!(resolution.handle, handle);
            assert_eq!(resolution.outcome, CommandOutcome::TimedOut);
            assert!(raw.is_none(), "no message produced a timeout");
        }
        other => panic!("expected a timeout, got {other:?}"),
    }
    assert_eq!(
        client.await_ack(&handle).await.unwrap(),
        CommandOutcome::TimedOut,
        "await_ack answers from the outcome the event loop already received"
    );
}

/// A printer that lost power after the handshake: it takes what the client sends and answers nothing.
async fn dead_printer(mut server: DuplexStream) {
    handle_mqtt_handshake(&mut server).await;
    let _ = tokio::io::copy(&mut server, &mut tokio::io::sink()).await;
}

/// Asserts `event` is `handle`'s timeout.
fn assert_timed_out(event: Result<TelemetryEvent, Error>, handle: &CommandHandle) {
    match event {
        Ok(TelemetryEvent::Command(resolution, None)) => {
            assert_eq!(resolution.handle, *handle);
            assert_eq!(resolution.outcome, CommandOutcome::TimedOut);
        }
        other => panic!("expected {handle:?} to time out, got {other:?}"),
    }
}

/// Regression (#900): the deadline was checked only before a read that could block for 30 s and
/// then fail, so a dead link reported the timeout late or not at all.
#[tokio::test]
async fn test_command_deadlines_are_reported_on_time_on_a_dead_link() {
    let (client, broker_task) = with_broker(SERIAL, PrinterModel::P1S, dead_printer).await;
    let mut client = client.with_timer(FastClock::new());

    client.set_command_timeout(Some(std::time::Duration::from_secs(20)));
    let slow = client.pause_print().await.expect("pause_print failed");
    client.set_command_timeout(Some(std::time::Duration::from_secs(10)));
    let clock = FastClock::new();
    let quick = client.resume_print().await.expect("resume_print failed");

    let event = client.poll_telemetry().await;
    let at_ms = clock.now_millis();
    assert_timed_out(event, &quick);
    assert!((10_000..20_000).contains(&at_ms), "reported at {at_ms} ms");

    let event = client.poll_telemetry().await;
    let at_ms = clock.now_millis();
    assert_timed_out(event, &slow);
    assert!((19_000..30_000).contains(&at_ms), "reported at {at_ms} ms");

    // The reads the deadlines cut short still count towards the dead link's 30 s.
    let event = client.poll_telemetry().await;
    let at_ms = clock.now_millis();
    assert!(
        matches!(event, Err(Error::Network(SocketError::TimedOut))),
        "got {event:?}"
    );
    assert!((29_000..45_000).contains(&at_ms), "reported at {at_ms} ms");
    broker_task.abort();
}

/// A reply that arrives while the read waits on the command's deadline is the answer, and the
/// deadline then produces nothing.
#[tokio::test]
async fn test_reply_before_the_deadline_is_the_only_outcome() {
    let (client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server| async move {
            handle_mqtt_handshake(&mut server).await;
            let (_, command, seq) = read_command(&mut server).await;
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            ReportPublisher::new(SERIAL)
                .publish(
                    &mut server,
                    format!(r#"{{"print":{{"command":"{command}","sequence_id":"{seq}","result":"success"}}}}"#).as_bytes(),
                )
                .await;
            let _ = tokio::io::copy(&mut server, &mut tokio::io::sink()).await;
        })
        .await;
    let mut client = client.with_timer(FastClock::new());
    client.set_command_timeout(Some(std::time::Duration::from_secs(15)));

    let handle = client.pause_print().await.expect("pause_print failed");
    match client.poll_telemetry().await {
        Ok(TelemetryEvent::Command(resolution, Some(_))) => {
            assert_eq!(resolution.handle, handle);
            assert_eq!(resolution.outcome, CommandOutcome::Accepted);
        }
        other => panic!("expected the pause outcome, got {other:?}"),
    }
    // An accepted `print` command shows that Developer Mode is on, which is an event of its own.
    assert!(matches!(
        client.poll_telemetry().await.expect("control access"),
        TelemetryEvent::ControlAccess(_)
    ));
    let next = client.poll_telemetry().await;
    assert!(
        matches!(next, Err(Error::Network(SocketError::TimedOut))),
        "the deadline produced a second outcome: {next:?}"
    );
    broker_task.abort();
}

/// Cancelling each poll must not restart the 30 s after which a dead link is reported (#900).
#[tokio::test]
async fn test_dead_link_is_reported_to_a_caller_that_cancels_its_polls() {
    let (client, broker_task) = with_broker(SERIAL, PrinterModel::P1S, dead_printer).await;
    let mut client = client.with_timer(FastClock::new());

    let clock = FastClock::new();
    let mut cancelled = 0;
    let event = loop {
        // 5 s on the client's clock.
        let poll = client.poll_telemetry();
        match tokio::time::timeout(std::time::Duration::from_millis(50), poll).await {
            Ok(event) => break event,
            Err(_) => cancelled += 1,
        }
        assert!(cancelled < 20, "the dead link was never reported");
    };
    let at_ms = clock.now_millis();
    assert!(
        matches!(event, Err(Error::Network(SocketError::TimedOut))),
        "got {event:?}"
    );
    assert!(cancelled >= 2, "no poll was cancelled before the report");
    assert!(at_ms >= 29_000, "reported at {at_ms} ms");
    broker_task.abort();
}

/// Time spent not polling says nothing about the link: a caller that resumes after a minute on a
/// quiet but healthy one must not be told it is dead (#900).
#[tokio::test]
async fn test_resuming_after_a_pause_does_not_report_a_healthy_link_dead() {
    // Kept alive: the broker stops once its injection channel closes.
    let (inject, inject_rx) = tokio::sync::mpsc::channel(1);
    let (acked, _) = tokio::sync::oneshot::channel();
    let (client, broker_task) = with_broker(SERIAL, PrinterModel::P1S, |server| {
        run_mock_mqtt_broker(server, SERIAL.to_string(), inject_rx, acked)
    })
    .await;
    let mut client = client.with_timer(FastClock::new());

    // Polls, 60 s without polling, then polls past the 30 s limit: only pings are answered.
    for (poll_ms, pause_ms) in [(100, 600), (500, 0)] {
        let polled = tokio::time::timeout(
            std::time::Duration::from_millis(poll_ms),
            client.poll_telemetry(),
        )
        .await;
        assert!(polled.is_err(), "a quiet link returned {polled:?}");
        tokio::time::sleep(std::time::Duration::from_millis(pause_ms)).await;
    }

    drop(inject);
    broker_task.abort();
}

/// `poll_telemetry_until` keeps to its own timeout when a command's deadline passes inside it.
#[tokio::test]
async fn test_poll_telemetry_until_waits_on_past_a_command_deadline() {
    let (client, broker_task) = with_broker(SERIAL, PrinterModel::P1S, dead_printer).await;
    let mut client = client.with_timer(FastClock::new());
    client.set_command_timeout(Some(std::time::Duration::from_secs(5)));
    let handle = client.pause_print().await.expect("pause_print failed");

    let clock = FastClock::new();
    let done = client
        .poll_telemetry_until(std::time::Duration::from_secs(15), |_| false)
        .await
        .expect("poll_telemetry_until failed");
    let at_ms = clock.now_millis();
    assert!(!done);
    assert!(at_ms >= 14_000, "ended at {at_ms} ms");
    // Resolved along the way, as for any event this method reads.
    assert_eq!(
        client.await_ack(&handle).await.expect("outcome is held"),
        CommandOutcome::TimedOut
    );
    broker_task.abort();
}

/// A wait whose timeout passes while it is sending a PINGREQ or a PUBACK must not cut the write
/// off: that poisoned the session and lost every other pending command (#902).
#[tokio::test]
async fn test_timeout_during_a_blocked_write_keeps_the_session() {
    /// `with_broker`'s duplex size.
    const BUFFER: usize = 8192;
    const TIMEOUT: std::time::Duration = std::time::Duration::from_millis(100);
    /// How long the peer reads nothing: well past `TIMEOUT`, far below the 30 s write limit.
    const BLOCKED: std::time::Duration = std::time::Duration::from_millis(400);

    for (ping, await_ack) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("ping: {ping}, await_ack: {await_ack}");
        let (commands, commands_read) = tokio::sync::oneshot::channel::<()>();
        let (filled, writes_blocked) = tokio::sync::oneshot::channel::<()>();
        let (mut client, broker_task) =
            with_broker(SERIAL, PrinterModel::P1S, move |mut server| async move {
                handle_mqtt_handshake(&mut server).await;
                read_command(&mut server).await; // pause
                let (_, command, seq) = read_command(&mut server).await;
                commands.send(()).unwrap();
                writes_blocked.await.unwrap();
                let topic = bambino::mqtt::report_topic(SERIAL);
                if !ping {
                    let report = br#"{"print":{"command":"push_status","gcode_state":"RUNNING"}}"#;
                    server
                        .write_all(&build_publish(&topic, 1, report))
                        .await
                        .unwrap();
                }
                tokio::time::sleep(BLOCKED).await;

                read_packet(&mut server).await.expect("the filler");
                let (header, _) = read_packet(&mut server).await.expect("the blocked write");
                let expected = if ping {
                    PACKET_TYPE_PINGREQ
                } else {
                    PACKET_TYPE_PUBACK
                };
                assert_eq!(header >> 4, expected);
                let echo = format!(
                    r#"{{"print":{{"command":"{command}","sequence_id":"{seq}","result":"success"}}}}"#
                );
                server
                    .write_all(&build_publish(&topic, 2, echo.as_bytes()))
                    .await
                    .unwrap();
                let _ = tokio::io::copy(&mut server, &mut tokio::io::sink()).await;
            })
            .await;

        // Sent without a clock, so neither command has a deadline that could pass here.
        let pause = client.pause_print().await.expect("pause_print failed");
        let resume = client.resume_print().await.expect("resume_print failed");
        commands_read.await.unwrap();

        // One frame of exactly the buffer's size: fixed header (1 + 2), topic (2 + n), packet id
        // (2). Sent without a clock it leaves a ping due at once; with one, no ping is due.
        let filler = vec![b' '; BUFFER - 7 - bambino::mqtt::request_topic(SERIAL).len()];
        let mqtt = client.mqtt().await.unwrap();
        if ping {
            mqtt.publish_command(&filler, &DummyTimer).await
        } else {
            mqtt.publish_command(&filler, &TokioTimer::new()).await
        }
        .expect("the filler must fit the buffer");
        filled.send(()).unwrap();

        let mut client = client.with_timer(TokioTimer::new());
        let started = std::time::Instant::now();
        if await_ack {
            client.set_command_timeout(Some(TIMEOUT));
            let outcome = client.await_ack(&pause).await;
            assert!(
                matches!(outcome, Ok(CommandOutcome::TimedOut)),
                "{case}: got {outcome:?}"
            );
        } else {
            let done = client.poll_telemetry_until(TIMEOUT, |_| false).await;
            assert!(matches!(done, Ok(false)), "{case}: got {done:?}");
        }
        assert!(
            started.elapsed() > TIMEOUT * 2,
            "{case}: the wait ended before the peer read again, so no write was blocked"
        );

        // This `from_mqtt()` client can't redial, so the echo can only come over the old session.
        client.set_command_timeout(Some(std::time::Duration::from_secs(5)));
        let outcome = client.await_ack(&resume).await;
        assert!(
            matches!(outcome, Ok(CommandOutcome::Accepted)),
            "{case}: got {outcome:?}"
        );
        broker_task.abort();
    }
}

#[tokio::test]
async fn test_disconnect_resolves_pending_commands_as_connection_lost() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            read_command(&mut server_stream).await;
        })
        .await;
    let handle = client.resume_print().await.expect("resume_print failed");
    broker_task.await.expect("broker task panicked");

    client.disconnect_mqtt().await;
    // Delivered before any reconnect is attempted — this from_mqtt() client cannot redial.
    match client.poll_telemetry().await.unwrap() {
        TelemetryEvent::Command(resolution, None) => {
            assert_eq!(resolution.handle, handle);
            assert_eq!(resolution.outcome, CommandOutcome::ConnectionLost);
        }
        other => panic!("expected ConnectionLost, got {other:?}"),
    }
}

#[tokio::test]
async fn test_await_ack_after_disconnect_returns_connection_lost_without_redialing() {
    // Regression (#351): await_ack called ensure_mqtt() before take_known(), so on this
    // from_mqtt() client, which cannot redial, the known ConnectionLost outcome became an error.

    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            read_command(&mut server_stream).await;
        })
        .await;
    let handle = client.resume_print().await.expect("resume_print failed");
    broker_task.await.expect("broker task panicked");

    client.disconnect_mqtt().await;
    assert_eq!(
        client
            .await_ack(&handle)
            .await
            .expect("known outcome needs no connection"),
        CommandOutcome::ConnectionLost
    );
}

#[tokio::test]
async fn test_await_ack_returns_the_outcome_once_and_keeps_other_traffic() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let mut reports = ReportPublisher::new(SERIAL);
            let (_, command, seq) = read_command(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    r#"{"print":{"command":"push_status","sequence_id":"59","gcode_state":"RUNNING"}}"#.as_bytes(),
                )
                .await;
            reports
                .publish(
                    &mut server_stream,
                    format!(r#"{{"print":{{"command":"{command}","sequence_id":"{seq}","errno":-2,"soft_temp":45}}}}"#).as_bytes(),
                )
                .await;
            reports
                .publish(
                    &mut server_stream,
                    r#"{"print":{"command":"push_status","sequence_id":"60","gcode_state":"RUNNING"}}"#.as_bytes(),
                )
                .await;
            })
        .await;
    let handle = client
        .change_filament(0, 1, 220, 220, None)
        .await
        .expect("change_filament failed");

    let outcome = client.await_ack(&handle).await.expect("await_ack failed");
    assert!(
        matches!(
            outcome,
            CommandOutcome::Refused(CommandRefusal {
                errno: Some(-2),
                ..
            })
        ),
        "got {outcome:?}"
    );

    // The telemetry read while waiting is still delivered, and the outcome is not repeated.
    for _ in 0..2 {
        let event = client.poll_telemetry().await.unwrap();
        assert!(
            matches!(event, TelemetryEvent::Report(..)),
            "expected buffered and live telemetry, got {event:?}"
        );
    }
    assert!(
        matches!(
            client.await_ack(&handle).await,
            Err(Error::InvalidArgument(_))
        ),
        "an outcome already returned by await_ack is not held a second time"
    );

    broker_task.await.expect("broker task panicked");
}

/// The command timeout must end the wait on a link that answers pings and publishes nothing,
/// where the read itself never returns (#864).
#[tokio::test]
async fn test_await_ack_times_out_while_only_pings_are_answered() {
    // Kept alive: the broker stops once its injection channel closes.
    let (inject, inject_rx) = tokio::sync::mpsc::channel(1);
    let (acked, _) = tokio::sync::oneshot::channel();
    let (client, broker_task) = with_broker(SERIAL, PrinterModel::P1S, |server| {
        run_mock_mqtt_broker(server, SERIAL.to_string(), inject_rx, acked)
    })
    .await;
    // Longer than the 20 s ping interval, so the wait spans answered pings.
    let mut client = client.with_timer(FastClock::new());
    client.set_command_timeout(Some(std::time::Duration::from_secs(50)));

    let handle = client.pause_print().await.expect("pause_print failed");
    let outcome =
        tokio::time::timeout(std::time::Duration::from_secs(5), client.await_ack(&handle))
            .await
            .expect("await_ack outlasted its timeout (500 ms of wall time)")
            .expect("await_ack failed");
    assert_eq!(outcome, CommandOutcome::TimedOut);

    drop(inject);
    broker_task.abort();
}

/// A timeout that cuts a read off part-way through a frame must keep the bytes already read, so
/// the next poll decodes that frame whole.
#[tokio::test]
async fn test_await_ack_timeout_mid_frame_keeps_the_stream_in_step() {
    let (resume, resumed) = tokio::sync::oneshot::channel::<()>();
    let (client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            read_command(&mut server_stream).await;
            let frame = build_publish(
                &bambino::mqtt::report_topic(SERIAL),
                1,
                br#"{"print":{"command":"push_status","gcode_state":"RUNNING"}}"#,
            );
            let (first, rest) = frame.split_at(frame.len() / 2);
            server_stream.write_all(first).await.unwrap();
            resumed.await.unwrap();
            server_stream.write_all(rest).await.unwrap();
            server_stream
        })
        .await;
    let mut client = client.with_timer(bambino::io::tokio::TokioTimer::new());
    client.set_command_timeout(Some(std::time::Duration::from_millis(200)));

    let handle = client.pause_print().await.expect("pause_print failed");
    let outcome =
        tokio::time::timeout(std::time::Duration::from_secs(5), client.await_ack(&handle))
            .await
            .expect("await_ack outlasted its 200 ms timeout")
            .expect("await_ack failed");
    assert_eq!(outcome, CommandOutcome::TimedOut);

    resume.send(()).unwrap();
    match client.poll_telemetry().await.expect("the resumed frame") {
        TelemetryEvent::Report(report, _) => assert_eq!(
            report.print.and_then(|print| print.gcode_state).as_deref(),
            Some("RUNNING")
        ),
        other => panic!("expected the split report, got {other:?}"),
    }
    broker_task.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_pushall_settles_on_publish() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            read_command(&mut server_stream).await;
        })
        .await;
    let handle = client
        .request_pushall()
        .await
        .expect("request_pushall failed");
    assert_eq!(handle.ack(), AckExpectation::SettlesOnPublish);
    assert_eq!(
        client.await_ack(&handle).await.unwrap(),
        CommandOutcome::SettledOnPublish
    );

    broker_task.await.expect("broker task panicked");
}

/// Connects a lazily dialled client, publishes one echoing command, then poisons the MQTT
/// session with a failed write.
///
/// Binds `$client`, `$handle`, and `$container`, the slot the next dial draws its stream from.
macro_rules! with_pending_command_on_poisoned_session {
    ($client:ident, $handle:ident, $container:ident) => {
        let (stream_a, broker_a) = spawn_broker(|mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            read_publish_payload(&mut server_stream).await; // connect-time pushall
            read_publish_payload(&mut server_stream).await; // the request below
            read_command(&mut server_stream).await;
            // Dropping the stream makes the client's next write fail.
        });
        let (factory, $container) = MockDataStreamFactory::with_stream(stream_a);
        let mut $client =
            PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S));
        // Dials the session without `connect_all()`, which also primes the firmware version.
        $client.request_pushall().await.expect("first dial");
        let $handle = $client.resume_print().await.expect("resume_print failed");
        broker_a.await.expect("first broker panicked");
        assert!(
            $client.pause_print().await.is_err(),
            "write to a dropped peer must fail"
        );
    };
}

/// A broker that accepts a redial and then idles, so nothing can echo the lost command.
fn redial_broker() -> (TokioIo<DuplexStream>, tokio::task::JoinHandle<()>) {
    spawn_broker(|mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        read_publish_payload(&mut server_stream).await; // connect-time pushall
        // Hold the session open without echoing anything.
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            read_publish_payload(&mut server_stream),
        )
        .await;
    })
}

#[tokio::test]
async fn test_await_ack_ends_at_once_when_it_redials_a_poisoned_session() {
    // Regression (#730): the redial inside the wait resolved the command as ConnectionLost, but
    // the wait kept listening for an echo that cannot arrive and returned TimedOut, and
    // poll_telemetry() then delivered the ConnectionLost as a second outcome.
    with_pending_command_on_poisoned_session!(client, handle, container);
    let (stream_b, broker_b) = redial_broker();
    *container.lock().await = Some(stream_b);

    let outcome =
        tokio::time::timeout(std::time::Duration::from_secs(2), client.await_ack(&handle))
            .await
            .expect(
                "await_ack must end when the session is redialed, not wait out the command timeout",
            )
            .expect("await_ack failed");
    assert_eq!(outcome, CommandOutcome::ConnectionLost);

    // Exactly one outcome: poll_telemetry() has nothing for this handle.
    let next = tokio::time::timeout(
        std::time::Duration::from_millis(200),
        client.poll_telemetry(),
    )
    .await;
    assert!(
        !matches!(&next, Ok(Ok(TelemetryEvent::Command(r, _))) if r.handle == handle),
        "the outcome was delivered a second time: {next:?}"
    );
    broker_b.abort();
}
