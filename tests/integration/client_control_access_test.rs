//! # Control Access Tests
//!
//! Whether the printer accepts this client's commands (`ControlAccess`): what the connect
//! returns, and when `poll_telemetry()` delivers a change (issue #908). The rules that need no
//! connection are unit tests in `src/client/access.rs`.

use std::time::Duration;

use bambino::client::{
    CommandOutcome, ControlAccess, LedNode, PrinterClient, ReadOnlyReason, SigningRefusal,
    TelemetryEvent,
};
use bambino::error::Error;
use bambino::io::tokio::TokioTimer;
use bambino::models::PrinterModel;
use tokio::io::DuplexStream;

use crate::common::client::{
    SERIAL, connect_idle_client, connect_test_mqtt, spawn_broker, test_identity, with_broker,
};
use crate::common::io::{DummyTlsConnector, MockDataStreamFactory};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};

const READ_ONLY: ControlAccess = ControlAccess::ReadOnly(ReadOnlyReason::SigningKeyRequired);

const DEVELOPER_MODE_ON: &str = r#"{"print":{"command":"push_status","fun":"0"}}"#;
const DEVELOPER_MODE_OFF: &str = r#"{"print":{"command":"push_status","fun":"20000000"}}"#;
/// A report that says nothing about the mode.
const PLAIN_REPORT: &str = r#"{"print":{"command":"push_status","mc_percent":1}}"#;

/// How a P1S with Developer Mode off refuses a `print` command: no `result`, no `reason`.
const NOT_SIGNED: &str = r#","err_code":84033543"#;
const ACCEPTED: &str = r#","result":"success""#;

/// Reads the client's next command and answers it with its own name and id plus `verdict`.
async fn answer(server: &mut DuplexStream, reports: &mut ReportPublisher, verdict: &str) {
    let json = read_publish_payload(server).await;
    let (wrapper, inner) = json.as_object().unwrap().iter().next().unwrap();
    let (command, seq) = (&inner["command"], &inner["sequence_id"]);
    let reply = format!(r#"{{"{wrapper}":{{"command":{command},"sequence_id":{seq}{verdict}}}}}"#);
    reports.publish(server, reply.as_bytes()).await;
}

/// A broker that publishes `payloads` straight after the handshake.
async fn publishes(mut server: DuplexStream, payloads: &'static [&'static str]) {
    handle_mqtt_handshake(&mut server).await;
    let mut reports = ReportPublisher::new(SERIAL);
    for payload in payloads {
        reports.publish(&mut server, payload.as_bytes()).await;
    }
}

/// Polls once; the timeout turns a missing event into a failure instead of a hang.
macro_rules! next_event {
    ($client:expr) => {
        tokio::time::timeout(Duration::from_secs(5), $client.poll_telemetry())
            .await
            .expect("an event was due")
            .expect("poll failed")
    };
}

macro_rules! assert_report {
    ($client:expr) => {
        let event = next_event!($client);
        assert!(matches!(event, TelemetryEvent::Report(..)), "{event:?}");
    };
}

macro_rules! assert_access {
    ($client:expr, $access:expr) => {
        match next_event!($client) {
            TelemetryEvent::ControlAccess(access) => assert_eq!(access, $access),
            other => panic!("expected {:?}, got {other:?}", $access),
        }
    };
}

macro_rules! assert_outcome {
    ($client:expr, $outcome:pat) => {
        let event = next_event!($client);
        assert!(
            matches!(&event, TelemetryEvent::Command(r, _) if matches!(r.outcome, $outcome)),
            "{event:?}"
        );
    };
}

/// Asserts that no event is waiting; the broker must keep the connection open and quiet.
macro_rules! assert_quiet {
    ($client:expr) => {
        let polled =
            tokio::time::timeout(Duration::from_millis(50), $client.poll_telemetry()).await;
        assert!(polled.is_err(), "unexpected event: {polled:?}");
    };
}

#[tokio::test]
async fn test_connect_returns_unknown_and_the_first_report_changes_it_once() {
    for (report, access) in [
        (DEVELOPER_MODE_ON, ControlAccess::Full),
        (DEVELOPER_MODE_OFF, READ_ONLY),
    ] {
        let (mut client, broker) =
            with_broker(SERIAL, PrinterModel::H2D, move |mut server| async move {
                handle_mqtt_handshake(&mut server).await;
                let mut reports = ReportPublisher::new(SERIAL);
                answer(&mut server, &mut reports, "").await; // connect_mqtt's get_version
                reports.publish(&mut server, report.as_bytes()).await;
                reports.publish(&mut server, report.as_bytes()).await;
                answer(&mut server, &mut reports, "").await; // the second connect_mqtt's
                server
            })
            .await;
        assert_eq!(client.connect_mqtt().await.unwrap(), ControlAccess::Unknown);
        assert_report!(client);
        let event = next_event!(client);
        assert!(event.raw().is_none() && event.report().is_none() && event.command().is_none());
        assert!(matches!(&event, TelemetryEvent::ControlAccess(a) if *a == access));
        assert!(event.into_raw().is_none());
        assert_report!(client);
        assert_eq!(client.connect_mqtt().await.unwrap(), access);
        assert_quiet!(client);
        drop(broker.await.expect("broker panicked"));
    }
}

#[tokio::test]
async fn test_a_quiet_session_never_delivers_the_initial_unknown() {
    let (mut client, _broker) = connect_idle_client(PrinterModel::P1S).await;
    assert_quiet!(client);
}

#[tokio::test]
async fn test_the_hms_alert_does_not_change_the_access() {
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::P1S, |server| {
        publishes(
            server,
            &[
                r#"{"print":{"command":"push_status","hms":[{"attr":83887360,"code":65543}]}}"#,
                PLAIN_REPORT,
            ],
        )
    })
    .await;
    assert_report!(client);
    assert_report!(client);
    broker.await.expect("broker panicked");
}

#[tokio::test]
async fn test_evidence_does_not_survive_a_reconnect() {
    let (mut client, _broker) = with_broker(SERIAL, PrinterModel::H2D, |server| {
        publishes(server, &[DEVELOPER_MODE_ON])
    })
    .await;
    assert_report!(client);
    assert_access!(client, ControlAccess::Full);

    let (stream, _second) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await; // attach_mqtt's pushall
        ReportPublisher::new(SERIAL)
            .publish(&mut server, DEVELOPER_MODE_ON.as_bytes())
            .await;
    });
    client
        .attach_mqtt(connect_test_mqtt(stream, SERIAL).await)
        .await;
    assert_access!(client, ControlAccess::Unknown);
    assert_report!(client);
    assert_access!(client, ControlAccess::Full);
}

#[tokio::test]
async fn test_a_failed_connect_tells_nothing_so_the_change_is_still_delivered() {
    let (stream, first) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await; // the connect-time pushall
        ReportPublisher::new(SERIAL)
            .publish(&mut server, DEVELOPER_MODE_ON.as_bytes())
            .await;
    });
    let (factory, container) = MockDataStreamFactory::with_stream(stream);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::H2D));
    assert_report!(client);
    assert_access!(client, ControlAccess::Full);
    first.await.expect("first broker panicked");
    assert!(client.pause_print().await.is_err(), "poisons the session");

    // The old evidence is gone, and the error told the consumer nothing.
    assert!(client.connect_mqtt().await.is_err());
    let (stream, second) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await;
        server
    });
    *container.lock().await = Some(stream);
    assert_access!(client, ControlAccess::Unknown);
    assert_quiet!(client);
    drop(second.await.expect("second broker panicked"));
}

#[tokio::test]
async fn test_a_poll_redialing_a_poisoned_session_reports_unknown() {
    let (stream, first) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await;
        ReportPublisher::new(SERIAL)
            .publish(&mut server, DEVELOPER_MODE_ON.as_bytes())
            .await;
    });
    let (factory, container) = MockDataStreamFactory::with_stream(stream);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::H2D));
    assert_report!(client);
    assert_access!(client, ControlAccess::Full);
    first.await.expect("first broker panicked");
    assert!(
        client.request_pushall().await.is_err(),
        "poisons the session"
    );

    let (stream, second) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await;
        server
    });
    *container.lock().await = Some(stream);
    // This poll does the redial itself; the new session then says nothing.
    assert_access!(client, ControlAccess::Unknown);
    drop(second.await.expect("second broker panicked"));
}

#[tokio::test]
async fn test_the_override_decides_and_a_change_of_it_is_delivered() {
    // Nothing can be dialled: a poll that touched the network would fail.
    let mut client = PrinterClient::new(
        DummyTlsConnector,
        MockDataStreamFactory::empty(),
        test_identity(PrinterModel::P1S),
    )
    .with_developer_mode_override(Some(true));
    assert_access!(client, ControlAccess::Full);
    client.set_developer_mode_override(Some(false));
    assert_access!(client, READ_ONLY);
    client.set_developer_mode_override(None);
    assert_access!(client, ControlAccess::Unknown);
    client.poll_telemetry().await.expect_err("nothing to dial");
}

#[tokio::test]
async fn test_the_override_outranks_the_printer_and_survives_a_reconnect() {
    let (client, _broker) = with_broker(SERIAL, PrinterModel::H2D, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let mut reports = ReportPublisher::new(SERIAL);
        answer(&mut server, &mut reports, "").await; // get_version
        reports
            .publish(&mut server, DEVELOPER_MODE_ON.as_bytes())
            .await;
        server
    })
    .await;
    let mut client = client.with_developer_mode_override(Some(false));
    assert_eq!(client.connect_mqtt().await.unwrap(), READ_ONLY);
    assert_report!(client);
    assert_quiet!(client);

    client.disconnect_mqtt().await;
    client.poll_telemetry().await.expect_err("nothing to dial");
}

#[tokio::test]
async fn test_connect_all_carries_the_access_and_counts_as_telling() {
    let (stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await; // the connect-time pushall
        let mut reports = ReportPublisher::new(SERIAL);
        answer(&mut server, &mut reports, "").await; // get_version
        server
    });
    let (factory, _) = MockDataStreamFactory::with_stream(stream);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S))
            .with_developer_mode_override(Some(false));
    let outcome = client.connect_all().await;
    assert_eq!(outcome.mqtt.unwrap().unwrap(), READ_ONLY);
    assert_quiet!(client);
    drop(broker.await.expect("broker panicked"));
}

#[tokio::test]
async fn test_replies_that_show_nothing_and_a_refusal_before_its_change() {
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::P1S, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let mut reports = ReportPublisher::new(SERIAL);
        // A P1S accepts `system` commands with Developer Mode off.
        answer(&mut server, &mut reports, ACCEPTED).await;
        answer(&mut server, &mut reports, "").await;
        // On an H2D this code has another meaning, told apart by the reason.
        answer(
            &mut server,
            &mut reports,
            r#","result":"failed","err_code":84033543,"reason":"failed to load filament""#,
        )
        .await;
        // Another client's commands.
        for verdict in [NOT_SIGNED, ACCEPTED] {
            let foreign =
                format!(r#"{{"print":{{"command":"pause","sequence_id":"7"{verdict}}}}}"#);
            reports.publish(&mut server, foreign.as_bytes()).await;
        }
        answer(&mut server, &mut reports, NOT_SIGNED).await;
        answer(&mut server, &mut reports, ACCEPTED).await;
    })
    .await;
    client.set_led(LedNode::Chamber, true).await.unwrap();
    assert_outcome!(client, CommandOutcome::Accepted);
    client.stop_print().await.unwrap();
    assert_outcome!(client, CommandOutcome::NoVerdict);
    client.stop_print().await.unwrap();
    assert_outcome!(client, CommandOutcome::Refused(_));
    for _ in 0..2 {
        let event = next_event!(client);
        assert!(matches!(event, TelemetryEvent::Unknown(_)), "{event:?}");
    }

    client.stop_print().await.unwrap();
    let event = next_event!(client);
    match &event.command().expect("an outcome").outcome {
        CommandOutcome::Refused(refusal) => {
            assert_eq!(refusal.signing_refusal(), Some(SigningRefusal::NotSigned));
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_access!(client, READ_ONLY);

    // Developer Mode turned on since: the latest reply wins.
    client.stop_print().await.unwrap();
    assert_outcome!(client, CommandOutcome::Accepted);
    assert_access!(client, ControlAccess::Full);
    broker.await.expect("broker panicked");
}

#[tokio::test]
async fn test_a_refused_get_k_profiles_counts() {
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::P1S, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let mut reports = ReportPublisher::new(SERIAL);
        answer(&mut server, &mut reports, NOT_SIGNED).await;
    })
    .await;
    client.set_k_profile_primed(true);
    let refused = client.get_k_profiles(None, None).await;
    assert!(
        matches!(&refused, Err(Error::ProtocolViolation(m)) if m.contains("signed")),
        "{refused:?}"
    );
    assert_access!(client, READ_ONLY);
    broker.await.expect("broker panicked");
}

/// `await_ack` reads the second reply ahead of the first, still buffered. Applied out of wire
/// order, the older one would win.
#[tokio::test]
async fn test_a_reply_claimed_by_await_ack_keeps_wire_order() {
    for (older, newer, access) in [
        (ACCEPTED, NOT_SIGNED, READ_ONLY),
        (NOT_SIGNED, ACCEPTED, ControlAccess::Full),
    ] {
        let (mut client, broker) =
            with_broker(SERIAL, PrinterModel::P1S, move |mut server| async move {
                handle_mqtt_handshake(&mut server).await;
                let mut reports = ReportPublisher::new(SERIAL);
                let mut seqs = Vec::new();
                for _ in 0..2 {
                    let sent = read_publish_payload(&mut server).await;
                    seqs.push(sent["print"]["sequence_id"].clone());
                }
                for (seq, verdict) in seqs.iter().zip([older, newer]) {
                    let reply =
                        format!(r#"{{"print":{{"command":"stop","sequence_id":{seq}{verdict}}}}}"#);
                    reports.publish(&mut server, reply.as_bytes()).await;
                }
            })
            .await;
        client.stop_print().await.unwrap();
        let second = client.stop_print().await.unwrap();
        client.await_ack(&second).await.unwrap();
        assert!(next_event!(client).command().is_some());
        assert_access!(client, access);
        broker.await.expect("broker panicked");
    }
}

/// Reads one `extrusion_cali_get` and returns its `sequence_id`, as JSON.
async fn read_query(server: &mut DuplexStream) -> serde_json::Value {
    let sent = read_publish_payload(server).await;
    assert_eq!(sent["print"]["command"], "extrusion_cali_get");
    assert_eq!(sent["print"]["nozzle_diameter"], "0.4");
    sent["print"]["sequence_id"].clone()
}

async fn reply_to_query(
    server: &mut DuplexStream,
    reports: &mut ReportPublisher,
    seq: &serde_json::Value,
    verdict: &str,
) {
    let reply =
        format!(r#"{{"print":{{"command":"extrusion_cali_get","sequence_id":{seq}{verdict}}}}}"#);
    reports.publish(server, reply.as_bytes()).await;
}

#[tokio::test]
async fn test_connect_asks_a_p1s_whether_developer_mode_is_on() {
    for (verdict, access) in [
        (NOT_SIGNED, READ_ONLY),
        (r#","err_code":84033543,"reason":"""#, READ_ONLY),
        // No profiles stored.
        (r#","result":"fail","reason":"""#, ControlAccess::Full),
        (r#","result":"success","filaments":[]"#, ControlAccess::Full),
        ("", ControlAccess::Unknown),
    ] {
        let (client, broker) =
            with_broker(SERIAL, PrinterModel::P1S, move |mut server| async move {
                handle_mqtt_handshake(&mut server).await;
                let mut reports = ReportPublisher::new(SERIAL);
                answer(&mut server, &mut reports, "").await; // get_version
                let prime = read_query(&mut server).await;
                let query = read_query(&mut server).await;
                // Not ignored this time: its reply must stay hidden too.
                reply_to_query(&mut server, &mut reports, &prime, verdict).await;
                reply_to_query(&mut server, &mut reports, &query, verdict).await;
                // The connection is primed, so the caller's query is the next thing sent.
                let own = read_query(&mut server).await;
                reply_to_query(&mut server, &mut reports, &own, verdict).await;
                server
            })
            .await;
        let mut client = client.with_timer(TokioTimer::new());
        assert_eq!(client.connect_mqtt().await.unwrap(), access, "{verdict}");
        assert_quiet!(client);
        let profiles = client.get_k_profiles(None, Some("0.4")).await;
        match profiles {
            Ok(reply) => assert!(access != READ_ONLY && reply.print.filaments.is_empty()),
            Err(Error::ProtocolViolation(_)) => assert_eq!(access, READ_ONLY),
            Err(e) => panic!("{verdict}: {e:?}"),
        }
        assert_quiet!(client);
        drop(broker.await.expect("broker panicked"));
    }
}

#[tokio::test]
async fn test_connect_all_asks_too() {
    let (stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        read_publish_payload(&mut server).await; // the connect-time pushall
        let mut reports = ReportPublisher::new(SERIAL);
        answer(&mut server, &mut reports, "").await; // get_version
        read_query(&mut server).await; // ignored, as firmware does
        let query = read_query(&mut server).await;
        reply_to_query(&mut server, &mut reports, &query, NOT_SIGNED).await;
    });
    let (factory, _) = MockDataStreamFactory::with_stream(stream);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::A1))
            .with_timer(TokioTimer::new());
    let outcome = client.connect_all().await;
    assert_eq!(outcome.mqtt.unwrap().unwrap(), READ_ONLY);
    broker.await.expect("broker panicked");
}

/// No answer in time must not fail the connect, surface as a timed-out command, or be shown to
/// the caller when it comes after all. What it says still counts.
#[tokio::test]
async fn test_an_unanswered_developer_mode_test_stays_hidden_and_a_late_reply_counts() {
    let (go, wait) = tokio::sync::oneshot::channel::<()>();
    let (client, broker) = with_broker(SERIAL, PrinterModel::P1S, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let mut reports = ReportPublisher::new(SERIAL);
        answer(&mut server, &mut reports, "").await; // get_version
        read_query(&mut server).await;
        let query = read_query(&mut server).await;
        wait.await.unwrap();
        reply_to_query(&mut server, &mut reports, &query, NOT_SIGNED).await;
        reports.publish(&mut server, PLAIN_REPORT.as_bytes()).await;
        server
    })
    .await;
    let mut client = client.with_timer(TokioTimer::new());
    client.set_command_timeout(Some(Duration::from_millis(1500)));
    let started = std::time::Instant::now();
    assert_eq!(client.connect_mqtt().await.unwrap(), ControlAccess::Unknown);
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(900) && took < Duration::from_secs(3));
    // Past the command timeout too: no TimedOut outcome.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_quiet!(client);
    go.send(()).unwrap();
    assert_access!(client, READ_ONLY);
    assert_report!(client);
    drop(broker.await.expect("broker panicked"));
}

/// Nothing but `get_version` may go out: the broker ends after it, and the connect must not wait.
#[tokio::test]
async fn test_the_developer_mode_test_is_skipped_when_it_has_no_use() {
    for (model, developer_mode, clock, access) in [
        // Reports the mode itself.
        (PrinterModel::H2D, None, true, ControlAccess::Unknown),
        (PrinterModel::A2L, None, true, ControlAccess::Unknown),
        (PrinterModel::Unknown, None, true, ControlAccess::Unknown),
        (PrinterModel::P1S, Some(true), true, ControlAccess::Full),
        // Nothing could bound the wait.
        (PrinterModel::P1S, None, false, ControlAccess::Unknown),
    ] {
        let (client, broker) = with_broker(SERIAL, model, |mut server| async move {
            handle_mqtt_handshake(&mut server).await;
            let mut reports = ReportPublisher::new(SERIAL);
            answer(&mut server, &mut reports, "").await;
            // Whatever comes next must be the caller's own command.
            let next = read_publish_payload(&mut server).await;
            assert_eq!(next["print"]["command"], "stop", "{next}");
        })
        .await;
        let mut client = client.with_developer_mode_override(developer_mode);
        if clock {
            let mut client = client.with_timer(TokioTimer::new());
            assert_eq!(client.connect_mqtt().await.unwrap(), access, "{model:?}");
            client.stop_print().await.unwrap();
        } else {
            assert_eq!(client.connect_mqtt().await.unwrap(), access, "{model:?}");
            client.stop_print().await.unwrap();
        }
        broker.await.expect("broker panicked");
    }
}

/// A caller that primes K-profile queries itself gets no automatic prime, here either.
#[tokio::test]
async fn test_the_developer_mode_test_leaves_priming_to_a_caller_that_does_it() {
    let (client, broker) = with_broker(SERIAL, PrinterModel::P1S, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let mut reports = ReportPublisher::new(SERIAL);
        answer(&mut server, &mut reports, "").await;
        let query = read_query(&mut server).await;
        reply_to_query(&mut server, &mut reports, &query, ACCEPTED).await;
    })
    .await;
    let mut client = client.with_timer(TokioTimer::new());
    client.set_k_profile_primed(true);
    assert_eq!(client.connect_mqtt().await.unwrap(), ControlAccess::Full);
    broker.await.expect("broker panicked");
}

#[tokio::test]
async fn test_waits_that_drop_events_and_raw_polls_keep_the_change() {
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::H2D, |server| {
        publishes(server, &[DEVELOPER_MODE_OFF, PLAIN_REPORT, PLAIN_REPORT])
    })
    .await;
    let mut checks = 0;
    let done = client
        .poll_telemetry_until(Duration::from_secs(5), |_| {
            checks += 1;
            checks > 2
        })
        .await
        .unwrap();
    assert!(done);
    let raw = client.poll_raw().await.unwrap();
    assert_eq!(raw.payload, PLAIN_REPORT.as_bytes());
    assert_access!(client, READ_ONLY);
    broker.await.expect("broker panicked");
}

#[tokio::test]
async fn test_a_cancelled_poll_neither_loses_nor_repeats_a_change() {
    let (go, wait) = tokio::sync::oneshot::channel::<()>();
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::H2D, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        wait.await.unwrap();
        ReportPublisher::new(SERIAL)
            .publish(&mut server, DEVELOPER_MODE_OFF.as_bytes())
            .await;
        server
    })
    .await;
    assert_quiet!(client);
    go.send(()).unwrap();
    assert_report!(client);
    // Made and dropped without being polled.
    drop(client.poll_telemetry());
    assert_access!(client, READ_ONLY);
    assert_quiet!(client);
    drop(broker.await.expect("broker panicked"));
}
