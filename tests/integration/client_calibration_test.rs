//! # Starting and cancelling a calibration around other jobs (#904)
//!
//! Which reported states refuse `start_calibration` and `cancel_calibration`, and that
//! `stop_print` is refused by none of them.

use bambino::client::{CalibrationOption, PrinterClient};
use bambino::error::Error;
use bambino::models::PrinterModel;

use bambino::io::TokioIo;
use tokio::io::DuplexStream;
use tokio::task::JoinHandle;

use crate::client_negative_test::assert_nothing_published;
use crate::common::client::{SERIAL, TestClient, spawn_broker, test_identity, with_broker};
use crate::common::io::{DummyTlsConnector, MockDataStreamFactory};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};

const BUSY: [&str; 4] = ["PREPARE", "SLICING", "RUNNING", "PAUSE"];
const NOT_BUSY: [&str; 3] = ["IDLE", "FINISH", "FAILED"];

/// A P1S client that polled a report with these `print` fields, whose broker then expects `sent` or nothing.
async fn polled(
    fields: &str,
    sent: Option<&'static str>,
) -> (TestClient<TokioIo<DuplexStream>>, JoinHandle<()>) {
    let report = format!(r#"{{"print":{{{fields}}}}}"#);
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::P1S, move |mut s| async move {
        handle_mqtt_handshake(&mut s).await;
        ReportPublisher::new(SERIAL)
            .publish(&mut s, report.as_bytes())
            .await;
        match sent {
            Some(command) => {
                let json = read_publish_payload(&mut s).await;
                assert_eq!(json["print"]["command"], command);
            }
            None => assert_nothing_published(&mut s).await,
        }
    })
    .await;
    client.poll_telemetry().await.expect("report");
    (client, broker)
}

fn job(state: &str, print_type: &str) -> String {
    format!(r#""gcode_state":"{state}","print_type":"{print_type}""#)
}

async fn check_start(fields: &str, sent: bool) {
    let (mut client, broker) = polled(fields, sent.then_some("calibration")).await;
    let result = client
        .start_calibration(CalibrationOption::BED_LEVELING)
        .await;
    if sent {
        result.unwrap_or_else(|e| panic!("{fields}: {e}"));
    } else {
        assert!(
            matches!(&result, Err(Error::InvalidState(m)) if m.contains("start a calibration")),
            "{fields}: {result:?}"
        );
    }
    broker.await.expect("broker panicked");
}

/// Cancels through the client and through the MQTT view.
async fn check_cancel(fields: &str, sent: bool) {
    for view in [false, true] {
        let (mut client, broker) = polled(fields, sent.then_some("stop")).await;
        let result = if view {
            client.channels().mqtt.cancel_calibration().await
        } else {
            client.cancel_calibration().await
        };
        if sent {
            result.unwrap_or_else(|e| panic!("{fields}: {e}"));
        } else {
            assert!(
                matches!(&result, Err(Error::InvalidState(m)) if m.contains("not a calibration")),
                "{fields}: {result:?}"
            );
        }
        broker.await.expect("broker panicked");
    }
}

#[tokio::test]
async fn test_start_calibration_refused_while_busy() {
    for state in BUSY {
        check_start(&job(state, "local"), false).await;
    }
    // A filament change and a cold pull leave the print state idle.
    for ams_status in [0x106, 0x700] {
        let fields = format!(r#""gcode_state":"IDLE","ams_status":{ams_status}"#);
        check_start(&fields, false).await;
    }
}

#[tokio::test]
async fn test_start_calibration_sent_while_not_busy_or_unreported() {
    for state in NOT_BUSY {
        check_start(&job(state, "idle"), true).await;
    }
    check_start(r#""mc_percent":5"#, true).await;
}

#[tokio::test]
async fn test_cancel_calibration_refused_during_a_print() {
    for state in BUSY {
        for print_type in ["local", "cloud"] {
            check_cancel(&job(state, print_type), false).await;
        }
    }
}

#[tokio::test]
async fn test_cancel_calibration_sent_for_a_calibration_or_an_unknown_job() {
    for state in BUSY {
        check_cancel(&job(state, "system"), true).await;
        // Left over from before the job, so it doesn't say what the job is.
        check_cancel(&job(state, "idle"), true).await;
        check_cancel(&format!(r#""gcode_state":"{state}""#), true).await;
    }
    for state in NOT_BUSY {
        check_cancel(&job(state, "local"), true).await;
    }
    check_cancel(r#""print_type":"local""#, true).await;
    check_cancel(r#""mc_percent":5"#, true).await;
}

/// A `print_type` reported before a reconnect says nothing about the job running now.
#[tokio::test]
async fn test_cancel_calibration_ignores_a_print_type_from_an_earlier_connection() {
    let (stream_a, broker_a) = spawn_broker(|mut s| async move {
        handle_mqtt_handshake(&mut s).await;
        read_publish_payload(&mut s).await; // the connect-time pushall
        ReportPublisher::new(SERIAL)
            .publish(
                &mut s,
                br#"{"print":{"gcode_state":"RUNNING","print_type":"local"}}"#,
            )
            .await;
        s
    });
    let (factory, container) = MockDataStreamFactory::with_stream(stream_a);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::P1S));
    client.poll_telemetry().await.expect("first report");
    let result = client.cancel_calibration().await;
    assert!(matches!(result, Err(Error::InvalidState(_))), "{result:?}");
    client.disconnect_mqtt().await;
    drop(broker_a.await.expect("first broker panicked"));

    let (stream_b, broker_b) = spawn_broker(|mut s| async move {
        handle_mqtt_handshake(&mut s).await;
        read_publish_payload(&mut s).await; // the connect-time pushall
        ReportPublisher::new(SERIAL)
            .publish(&mut s, br#"{"print":{"gcode_state":"RUNNING"}}"#)
            .await;
        read_publish_payload(&mut s).await
    });
    *container.lock().await = Some(stream_b);
    client.poll_telemetry().await.expect("second report");
    client.cancel_calibration().await.expect("unknown job type");
    let sent = broker_b.await.expect("second broker panicked");
    assert_eq!(sent["print"]["command"], "stop");
}

#[tokio::test]
async fn test_stop_print_sent_in_every_state() {
    for state in BUSY.into_iter().chain(NOT_BUSY) {
        for print_type in ["local", "cloud", "system", "idle"] {
            let fields = job(state, print_type);
            let (mut client, broker) = polled(&fields, Some("stop")).await;
            client
                .stop_print()
                .await
                .unwrap_or_else(|e| panic!("{fields}: {e}"));
            broker.await.expect("broker panicked");
        }
    }
    let (mut client, broker) = polled(r#""mc_percent":5"#, Some("stop")).await;
    client.stop_print().await.expect("stop_print");
    broker.await.expect("broker panicked");
}
