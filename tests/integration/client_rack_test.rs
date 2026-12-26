//! # Hotend rack control commands (#703)
//!
//! Wire payloads and every client-side refusal of the rack control methods.

use bambino::client::{
    AbRackPosition, CommandHandle, DirectRackPosition, PrinterClient, RackPosition, TelemetryEvent,
};
use bambino::error::Error;
use bambino::models::PrinterModel;
use bambino::mqtt::PrintJobConfig;

use bambino::io::TokioIo;
use tokio::io::DuplexStream;

use crate::client_negative_test::assert_nothing_published;
use crate::common::client::{
    SERIAL, TestClient, connect_idle_client, connect_test_mqtt, spawn_broker, test_identity,
    with_broker,
};
use crate::common::io::{DummyTlsConnector, MockDataStreamFactory};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};

/// Rack `info2` of a directly connected type A rack, as in the H3C capture.
const DIRECT_INFO2: u32 = 16355;

/// A report with a rack holder, one hotend in dock 0 and the given print state, rack status,
/// `nozzle.state` and optional `extruder.state`.
fn rack_report(gcode_state: &str, info2: u32, stat: i32, nozzle_state: u32) -> Vec<u8> {
    format!(
        r#"{{"print":{{"gcode_state":"{gcode_state}","device":{{
            "holder":{{"info":1,"info2":{info2},"stat":{stat}}},
            "nozzle":{{"exist":65536,"state":{nozzle_state},"info":[
                {{"id":16,"addr_id":0,"type":"HS01"}}]}}}}}}}}"#
    )
    .into_bytes()
}

/// [`polled`] for an H3C.
async fn polled_h3c<F, Fut>(
    report: Vec<u8>,
    expect: F,
) -> (
    TestClient<TokioIo<tokio::io::DuplexStream>>,
    tokio::task::JoinHandle<()>,
)
where
    F: FnOnce(tokio::io::DuplexStream) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    polled(PrinterModel::H3C, report, expect).await
}

/// `report` with enough filler `print` keys to count as a full status report (more than 30).
fn full_report(report: &[u8]) -> Vec<u8> {
    let filler: String = (0..31).map(|i| format!(r#""filler{i}":0,"#)).collect();
    let report = std::str::from_utf8(report).expect("report is UTF-8");
    let padded = report.replacen(r#"{"print":{"#, &format!(r#"{{"print":{{{filler}"#), 1);
    assert_ne!(padded, report, "report has no print object to pad");
    padded.into_bytes()
}

/// Connects a client that has polled `report`, padded to a full one, and then serves `expect` on
/// the broker side.
async fn polled<F, Fut>(
    model: PrinterModel,
    report: Vec<u8>,
    expect: F,
) -> (
    TestClient<TokioIo<tokio::io::DuplexStream>>,
    tokio::task::JoinHandle<()>,
)
where
    F: FnOnce(tokio::io::DuplexStream) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (mut client, broker) = with_broker(SERIAL, model, |mut server_stream| async move {
        let mut reports = ReportPublisher::new(SERIAL);
        handle_mqtt_handshake(&mut server_stream).await;
        reports
            .publish(&mut server_stream, &full_report(&report))
            .await;
        expect(server_stream).await;
    })
    .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    (client, broker)
}

#[tokio::test]
async fn test_rack_commands_refused_without_a_rack() {
    let (mut client, broker) = connect_idle_client(PrinterModel::P1S).await;
    assert!(matches!(
        client
            .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
            .await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client
            .exchange_hotend_skipping_temper_check(RackPosition::Dock(0), RackPosition::Toolhead)
            .await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client.move_direct_rack(DirectRackPosition::Up).await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client.move_ab_rack(AbRackPosition::Home).await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client.confirm_rack_hotend(0).await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client.confirm_all_rack_hotends().await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client.refresh_rack_hotend(0).await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client.refresh_all_rack_hotends().await,
        Err(Error::ModelMismatch(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_exchange_hotend_payloads() {
    let (mut client, broker) = polled_h3c(
        rack_report("IDLE", DIRECT_INFO2, 0, 0),
        |mut s| async move {
            let json = read_publish_payload(&mut s).await;
            assert_eq!(json["print"]["command"], "nozzle_exchange");
            assert_eq!(json["print"]["from"], 0);
            assert_eq!(json["print"]["to"], 18);
            assert!(json["print"].get("temper_check").is_none());
            let json = read_publish_payload(&mut s).await;
            assert_eq!(json["print"]["from"], 17);
            assert_eq!(json["print"]["to"], 0);
            assert_eq!(json["print"]["temper_check"], false);
        },
    )
    .await;
    client
        .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(2))
        .await
        .expect("idle rack accepts a hotend exchange");
    client
        .exchange_hotend_skipping_temper_check(RackPosition::Dock(1), RackPosition::Toolhead)
        .await
        .expect("explicit skip is sent");
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_exchange_hotend_refuses_a_dock_outside_the_rack() {
    let (mut client, broker) =
        polled_h3c(rack_report("IDLE", DIRECT_INFO2, 0, 0), |_s| async move {}).await;
    // The H3C has docks 0..=8.
    assert!(matches!(
        client
            .exchange_hotend(RackPosition::Dock(9), RackPosition::Toolhead)
            .await,
        Err(Error::InvalidArgument(_))
    ));
    assert!(matches!(
        client.confirm_rack_hotend(9).await,
        Err(Error::InvalidArgument(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

/// A hotend moves between the toolhead and a dock, never dock to dock or toolhead to toolhead.
#[tokio::test]
async fn test_exchange_hotend_refuses_unless_one_side_is_the_toolhead() {
    let (mut client, broker) =
        polled_h3c(rack_report("IDLE", DIRECT_INFO2, 0, 0), |_s| async move {}).await;
    for (from, to) in [
        (RackPosition::Dock(1), RackPosition::Dock(2)),
        (RackPosition::Dock(1), RackPosition::Dock(1)),
        (RackPosition::Toolhead, RackPosition::Toolhead),
    ] {
        assert!(
            matches!(
                client.exchange_hotend(from, to).await,
                Err(Error::InvalidArgument(_))
            ),
            "{from:?} to {to:?}"
        );
        assert!(
            matches!(
                client.exchange_hotend_skipping_temper_check(from, to).await,
                Err(Error::InvalidArgument(_))
            ),
            "{from:?} to {to:?}, skipping the temperature check"
        );
    }
    drop(client);
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_rack_motion_refused_while_printing() {
    let (mut client, broker) = polled_h3c(
        rack_report("RUNNING", DIRECT_INFO2, 0, 0),
        |_s| async move {},
    )
    .await;
    assert!(matches!(
        client
            .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
            .await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.move_direct_rack(DirectRackPosition::Centre).await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.refresh_rack_hotend(0).await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.refresh_all_rack_hotends().await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_rack_motion_refused_when_rack_not_idle() {
    // Status 7 is "lifting the hotend rack".
    let (mut client, broker) =
        polled_h3c(rack_report("IDLE", DIRECT_INFO2, 7, 0), |_s| async move {}).await;
    assert!(matches!(
        client
            .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
            .await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.move_direct_rack(DirectRackPosition::Down).await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.refresh_rack_hotend(0).await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.refresh_all_rack_hotends().await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_move_rack_checks_rack_kind() {
    let (mut client, broker) = polled_h3c(
        rack_report("IDLE", DIRECT_INFO2, 0, 0),
        |mut s| async move {
            let json = read_publish_payload(&mut s).await;
            assert_eq!(json["print"]["command"], "nozzle_holder_ctrl");
            assert_eq!(json["print"]["action"], 1);
        },
    )
    .await;
    assert!(matches!(
        client.move_ab_rack(AbRackPosition::ATop).await,
        Err(Error::ModelMismatch(_))
    ));
    client
        .move_direct_rack(DirectRackPosition::Up)
        .await
        .expect("direct rack accepts a direct move");
    broker.await.expect("broker task panicked");

    // An AB rack (`info2` type 0) takes only the AB moves.
    let (mut client, broker) = polled_h3c(rack_report("IDLE", 1, 0, 0), |mut s| async move {
        let json = read_publish_payload(&mut s).await;
        assert_eq!(json["print"]["action"], 2);
    })
    .await;
    assert!(matches!(
        client.move_direct_rack(DirectRackPosition::Up).await,
        Err(Error::ModelMismatch(_))
    ));
    client
        .move_ab_rack(AbRackPosition::BTop)
        .await
        .expect("AB rack accepts an AB move");
    broker.await.expect("broker task panicked");
}

/// A report with an empty AMS list and `device` as given.
fn print_report(device: &str) -> Vec<u8> {
    format!(r#"{{"print":{{"gcode_state":"IDLE","ams":{{"ams":[]}},"device":{device}}}}}"#)
        .into_bytes()
}

fn print_job() -> PrintJobConfig {
    PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode")
        .with_ams(vec![0])
        .model_unchecked()
}

/// BambuStudio disables Send while the rack reads its hotends or moves (#880).
#[tokio::test]
async fn test_start_print_refused_while_the_rack_is_reading_or_moving() {
    for device in [
        r#"{"holder":{"stat":1}}"#,
        r#"{"holder":{"stat":11}}"#,
        r#"{"holder":{"stat":12}}"#,
        // Reading count 1 is `nozzle.state` bits 4-7, with the rack idle or unreported.
        r#"{"holder":{"stat":0},"nozzle":{"state":16}}"#,
        r#"{"nozzle":{"state":16}}"#,
    ] {
        let (mut client, broker) = polled_h3c(print_report(device), |mut s| async move {
            assert_nothing_published(&mut s).await;
        })
        .await;
        let result = client.start_print(&print_job()).await;
        assert!(
            matches!(result, Err(Error::InvalidState(_))),
            "{device}: {result:?}"
        );
        broker.await.expect("broker task panicked");
    }
}

#[tokio::test]
async fn test_start_print_sent_with_an_idle_unreported_or_absent_rack() {
    for (model, device) in [
        (
            PrinterModel::H3C,
            r#"{"holder":{"stat":0},"nozzle":{"state":0}}"#,
        ),
        (PrinterModel::H3C, "{}"),
        (PrinterModel::H3C, r#"{"holder":{"stat":-1}}"#),
        // No rack on this model, whatever the report says.
        (
            PrinterModel::P1S,
            r#"{"holder":{"stat":11},"nozzle":{"state":16}}"#,
        ),
    ] {
        let (mut client, broker) = polled(model, print_report(device), |mut s| async move {
            let json = read_publish_payload(&mut s).await;
            assert_eq!(json["print"]["command"], "project_file");
        })
        .await;
        client
            .start_print(&print_job())
            .await
            .unwrap_or_else(|e| panic!("{model} {device}: {e}"));
        broker.await.expect("broker task panicked");
    }
}

/// A second job can cancel the running print (bambuddy #2598), so none is sent during one (#894).
#[tokio::test]
async fn test_start_print_refused_during_a_print() {
    for state in ["PREPARE", "SLICING", "RUNNING", "PAUSE"] {
        let report = format!(r#"{{"print":{{"gcode_state":"{state}","ams":{{"ams":[]}}}}}}"#);
        let (mut client, broker) = polled(
            PrinterModel::A1Mini,
            report.into_bytes(),
            |mut s| async move {
                assert_nothing_published(&mut s).await;
            },
        )
        .await;
        let result = client.start_print(&print_job()).await;
        assert!(
            matches!(&result, Err(Error::InvalidState(message)) if message.contains("in progress")),
            "{state}: {result:?}"
        );
        broker.await.expect("broker task panicked");
    }
}

#[tokio::test]
async fn test_start_print_sent_after_a_print() {
    for state in ["FINISH", "FAILED"] {
        let report = format!(r#"{{"print":{{"gcode_state":"{state}","ams":{{"ams":[]}}}}}}"#);
        let (mut client, broker) = polled(
            PrinterModel::A1Mini,
            report.into_bytes(),
            |mut s| async move {
                let json = read_publish_payload(&mut s).await;
                assert_eq!(json["print"]["command"], "project_file");
            },
        )
        .await;
        client
            .start_print(&print_job())
            .await
            .unwrap_or_else(|e| panic!("{state}: {e}"));
        broker.await.expect("broker task panicked");
    }
}

/// A report with an empty AMS list, an idle print state and `ams_status` as given.
fn ams_status_report(ams_status: i32) -> Vec<u8> {
    format!(r#"{{"print":{{"gcode_state":"IDLE","ams":{{"ams":[]}},"ams_status":{ams_status}}}}}"#)
        .into_bytes()
}

/// BambuStudio disables Send during a filament change or a cold pull, on every model (#894).
#[tokio::test]
async fn test_start_print_refused_during_a_filament_change_or_cold_pull() {
    for model in [PrinterModel::P1S, PrinterModel::P3C] {
        // Main status 1 with and without a sub-status, then 7.
        for ams_status in [0x100, 0x106, 0x700] {
            let (mut client, broker) =
                polled(model, ams_status_report(ams_status), |mut s| async move {
                    assert_nothing_published(&mut s).await;
                })
                .await;
            let result = client.start_print(&print_job()).await;
            assert!(
                matches!(&result, Err(Error::InvalidState(message)) if message.contains("ams_status")),
                "{model} {ams_status}: {result:?}"
            );
            broker.await.expect("broker task panicked");
        }
    }
}

/// A sub-status of 1 or 7, and every other main status, is no filament change.
#[tokio::test]
async fn test_start_print_sent_with_another_ams_status() {
    for ams_status in [0, 0x001, 0x007, 0x200, 0x300] {
        let (mut client, broker) = polled(
            PrinterModel::P1S,
            ams_status_report(ams_status),
            |mut s| async move {
                let json = read_publish_payload(&mut s).await;
                assert_eq!(json["print"]["command"], "project_file");
            },
        )
        .await;
        client
            .start_print(&print_job())
            .await
            .unwrap_or_else(|e| panic!("{ams_status}: {e}"));
        broker.await.expect("broker task panicked");
    }
}

/// The refusal lasts through reports that omit `ams_status` and ends when it reads idle.
#[tokio::test]
async fn test_start_print_sent_once_the_filament_change_ends() {
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::P1S, |mut s| async move {
        let mut reports = ReportPublisher::new(SERIAL);
        handle_mqtt_handshake(&mut s).await;
        for report in [
            ams_status_report(0x106),
            br#"{"print":{"gcode_state":"IDLE"}}"#.to_vec(),
            ams_status_report(0),
        ] {
            reports.publish(&mut s, &report).await;
        }
        let json = read_publish_payload(&mut s).await;
        assert_eq!(json["print"]["command"], "project_file");
    })
    .await;
    for _ in 0..2 {
        client.poll_telemetry().await.expect("report");
        let result = client.start_print(&print_job()).await;
        assert!(matches!(result, Err(Error::InvalidState(_))), "{result:?}");
    }
    client.poll_telemetry().await.expect("report");
    client.start_print(&print_job()).await.expect("idle again");
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_move_rack_refused_without_reported_rack_type() {
    // Nothing observed: the kind of rack is unknown, so the move's meaning is.
    let (mut client, broker) = connect_idle_client(PrinterModel::H3C).await;
    assert!(matches!(
        client.move_direct_rack(DirectRackPosition::Up).await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

/// The rack reports idle, but a non-zero reading count says a hotend read is in progress.
#[tokio::test]
async fn test_rack_motion_refused_while_reading() {
    // Reading count 1 is `nozzle.state` bits 4-7.
    let (mut client, broker) =
        polled_h3c(rack_report("IDLE", DIRECT_INFO2, 0, 16), |_s| async move {}).await;
    let reading = |result: Result<_, Error>| matches!(result, Err(Error::InvalidState(message)) if message.contains("reading hotends"));
    assert!(reading(
        client
            .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
            .await
    ));
    assert!(reading(
        client
            .exchange_hotend_skipping_temper_check(RackPosition::Dock(0), RackPosition::Toolhead)
            .await
    ));
    assert!(reading(client.refresh_rack_hotend(0).await));
    assert!(reading(
        client.move_direct_rack(DirectRackPosition::Up).await
    ));
    drop(client);
    broker.await.expect("broker task panicked");

    // The AB rack's move shares the guard.
    let (mut client, broker) = polled_h3c(rack_report("IDLE", 1, 0, 16), |_s| async move {}).await;
    assert!(reading(client.move_ab_rack(AbRackPosition::Home).await));
    drop(client);
    broker.await.expect("broker task panicked");
}

/// A rack report with `nozzle.state`, `nozzle.exist` and `extruder.state` given as raw JSON.
fn raw_rack_report(nozzle_state: &str, exist: &str, extruder_state: &str) -> Vec<u8> {
    format!(
        r#"{{"print":{{"gcode_state":"IDLE","ams":{{"ams":[]}},"device":{{
            "holder":{{"info":1,"info2":{DIRECT_INFO2},"stat":0}},
            "extruder":{{"state":{extruder_state}}},
            "nozzle":{{"exist":{exist},"state":{nozzle_state},"info":[
                {{"id":16,"addr_id":0,"type":"HS01"}}]}}}}}}}}"#
    )
    .into_bytes()
}

/// A reading count that is present but unreadable refuses, until a readable one arrives (#829).
#[tokio::test]
async fn test_rack_refuses_an_unreadable_reading_count_until_a_readable_one() {
    for unreadable in [r#""x""#, "-1", "[]"] {
        let (mut client, broker) = polled_h3c(
            raw_rack_report(unreadable, "65536", "0"),
            |mut s| async move {
                let mut reports = ReportPublisher::new(SERIAL);
                reports
                    .publish(&mut s, br#"{"device":{"nozzle":{"state":0}}}"#)
                    .await;
                let json = read_publish_payload(&mut s).await;
                assert_eq!(json["print"]["command"], "nozzle_exchange");
            },
        )
        .await;
        let refused = [
            client
                .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
                .await
                .map(drop),
            client.refresh_all_rack_hotends().await.map(drop),
            client.start_print(&print_job()).await.map(drop),
        ];
        for result in refused {
            assert!(
                matches!(result, Err(Error::InvalidState(_))),
                "{unreadable}: {result:?}"
            );
        }
        client.poll_telemetry().await.expect("readable count");
        client
            .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
            .await
            .expect("a readable count clears the refusal");
        broker.await.expect("broker task panicked");
    }
}

/// An explicit `null` is no reading count, as an absent one is.
#[tokio::test]
async fn test_exchange_hotend_sent_with_a_null_reading_count() {
    let (mut client, broker) = polled_h3c(
        raw_rack_report("null", "65536", "null"),
        |mut s| async move {
            let json = read_publish_payload(&mut s).await;
            assert_eq!(json["print"]["command"], "nozzle_exchange");
        },
    )
    .await;
    client
        .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
        .await
        .expect("a null count passes");
    broker.await.expect("broker task panicked");
}

/// An unreadable busy-loading word or `exist` mask can't pass for a missing one (#829).
#[tokio::test]
async fn test_rack_refresh_refuses_unreadable_extruder_state_and_exist() {
    let (mut client, broker) = polled_h3c(
        raw_rack_report("0", "65536", r#""x""#),
        |mut s| async move { assert_nothing_published(&mut s).await },
    )
    .await;
    let result = client.refresh_all_rack_hotends().await;
    assert!(matches!(result, Err(Error::InvalidState(_))), "{result:?}");
    broker.await.expect("broker task panicked");

    let (mut client, broker) =
        polled_h3c(raw_rack_report("0", r#""x""#, "0"), |mut s| async move {
            assert_nothing_published(&mut s).await
        })
        .await;
    for result in [
        client.refresh_rack_hotend(0).await.map(drop),
        client.refresh_all_rack_hotends().await.map(drop),
    ] {
        assert!(matches!(result, Err(Error::InvalidState(_))), "{result:?}");
    }
    broker.await.expect("broker task panicked");
}

/// A numeric `nozzle.info` (#887) reports no hotend list, though the rest of the report counts.
#[tokio::test]
async fn test_numeric_nozzle_info_is_not_a_reported_hotend_list() {
    let report = br#"{"print":{"gcode_state":"IDLE","device":{
        "holder":{"info":1,"info2":16355,"stat":0},
        "nozzle":{"0":{"info":136,"temp":14418139},"info":7}}}}"#
        .to_vec();
    let (mut client, broker) = polled_h3c(report, |mut s| async move {
        assert_nothing_published(&mut s).await;
    })
    .await;
    assert!(client.telemetry().has_full_report());
    let result = client.refresh_all_rack_hotends().await;
    assert!(
        matches!(&result, Err(Error::InvalidState(message)) if message.contains("no hotend")),
        "{result:?}"
    );
    broker.await.expect("broker task panicked");
}

/// A report without `nozzle.state` has no reading count, which counts as no read.
#[tokio::test]
async fn test_exchange_hotend_sent_without_a_reading_count() {
    let report = br#"{"print":{"gcode_state":"IDLE","device":{
        "holder":{"info":1,"info2":16355,"stat":0},
        "nozzle":{"exist":65536,"info":[{"id":16,"addr_id":0,"type":"HS01"}]}}}}"#
        .to_vec();
    let (mut client, broker) = polled_h3c(report, |mut s| async move {
        let json = read_publish_payload(&mut s).await;
        assert_eq!(json["print"]["command"], "nozzle_exchange");
    })
    .await;
    client
        .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
        .await
        .expect("a missing reading count passes");
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_confirm_payloads() {
    let (mut client, broker) = connect_rack_client(|mut s| async move {
        let json = read_publish_payload(&mut s).await;
        assert_eq!(json["print"]["command"], "nozzle_info_confirm");
        assert_eq!(json["print"]["id"], 19);
        let json = read_publish_payload(&mut s).await;
        assert_eq!(json["print"]["id"], 255);
    })
    .await;
    client
        .confirm_rack_hotend(3)
        .await
        .expect("dock 3 confirms");
    client
        .confirm_all_rack_hotends()
        .await
        .expect("all confirms");
    broker.await.expect("broker task panicked");
}

/// An H3C client with no telemetry polled; the confirm commands need none.
async fn connect_rack_client<F, Fut>(
    expect: F,
) -> (
    TestClient<TokioIo<tokio::io::DuplexStream>>,
    tokio::task::JoinHandle<()>,
)
where
    F: FnOnce(tokio::io::DuplexStream) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
        handle_mqtt_handshake(&mut server_stream).await;
        expect(server_stream).await;
    })
    .await
}

#[tokio::test]
async fn test_refresh_single_hotend() {
    let (mut client, broker) = polled_h3c(
        rack_report("IDLE", DIRECT_INFO2, 0, 0),
        |mut s| async move {
            let json = read_publish_payload(&mut s).await;
            assert_eq!(json["print"]["command"], "holder_nozzle_refresh");
            assert_eq!(json["print"]["id"], 16);
            assert!(json["print"].get("mode").is_none());
        },
    )
    .await;
    // Dock 4 has no hotend in the report.
    assert!(matches!(
        client.refresh_rack_hotend(4).await,
        Err(Error::InvalidState(_))
    ));
    client
        .refresh_rack_hotend(0)
        .await
        .expect("a reported hotend refreshes");
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_refresh_all_hotends() {
    let (mut client, broker) = polled_h3c(
        rack_report("IDLE", DIRECT_INFO2, 0, 0),
        |mut s| async move {
            let json = read_publish_payload(&mut s).await;
            assert_eq!(json["print"]["command"], "holder_nozzle_refresh");
            assert_eq!(json["print"]["id"], 255);
            assert_eq!(json["print"]["mode"], 1);
        },
    )
    .await;
    client
        .refresh_all_rack_hotends()
        .await
        .expect("an idle rack with a hotend reads all");
    broker.await.expect("broker task panicked");
}

/// With an empty rack, only a hotend on the main extruder (id 0) lets read-all through.
#[tokio::test]
async fn test_refresh_all_counts_only_the_main_toolhead_hotend() {
    let report = |exist: u32| {
        format!(
            r#"{{"print":{{"gcode_state":"IDLE","device":{{
                "holder":{{"info":1,"stat":0}},
                "nozzle":{{"exist":{exist},"state":0,"info":[
                    {{"id":0,"type":"HS01"}},{{"id":1,"type":"HS01"}},
                    {{"id":16,"addr_id":0,"type":"HS01"}}]}}}}}}}}"#
        )
        .into_bytes()
    };

    // Only the fixed left hotend (id 1) is fitted.
    let (mut client, broker) = polled(PrinterModel::H2C, report(0b10), |_s| async move {}).await;
    assert!(matches!(
        client.refresh_all_rack_hotends().await,
        Err(Error::InvalidState(message)) if message.contains("no hotend")
    ));
    drop(client);
    broker.await.expect("broker task panicked");

    // The main extruder holds one.
    let (mut client, broker) = polled(PrinterModel::H2C, report(0b01), |mut s| async move {
        let json = read_publish_payload(&mut s).await;
        assert_eq!(json["print"]["command"], "holder_nozzle_refresh");
        assert_eq!(json["print"]["id"], 255);
    })
    .await;
    client
        .refresh_all_rack_hotends()
        .await
        .expect("a hotend on the main extruder is enough");
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_refresh_all_refuses_reading_loading_and_unknown_state() {
    // Already reading.
    let (mut client, broker) =
        polled_h3c(rack_report("IDLE", DIRECT_INFO2, 0, 16), |_s| async move {}).await;
    assert!(matches!(
        client.refresh_all_rack_hotends().await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");

    // Extruder busy loading: `device.extruder.state` bit 19.
    let report = br#"{"print":{"gcode_state":"IDLE","device":{
        "holder":{"info":1,"info2":16355,"stat":0},
        "extruder":{"state":524288},
        "nozzle":{"exist":65536,"state":0,"info":[{"id":16,"addr_id":0,"type":"HS01"}]}}}}"#
        .to_vec();
    let (mut client, broker) = polled_h3c(report, |_s| async move {}).await;
    assert!(matches!(
        client.refresh_all_rack_hotends().await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");

    // A filament change that only `ams_status` reports (#894).
    let report = String::from_utf8(rack_report("IDLE", DIRECT_INFO2, 0, 0))
        .expect("report is UTF-8")
        .replacen(r#"{"print":{"#, r#"{"print":{"ams_status":262,"#, 1)
        .into_bytes();
    let (mut client, broker) = polled_h3c(report, |_s| async move {}).await;
    assert!(matches!(
        client.refresh_all_rack_hotends().await,
        Err(Error::InvalidState(message)) if message.contains("filament change")
    ));
    drop(client);
    broker.await.expect("broker task panicked");

    // No telemetry at all: the rack status is unknown, which read-all refuses.
    let (mut client, broker) = connect_idle_client(PrinterModel::H3C).await;
    assert!(matches!(
        client.refresh_all_rack_hotends().await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

/// Stricter than BambuStudio: an unobserved print state, an absent holder and an unknown rack
/// status each refuse every motion command.
#[tokio::test]
async fn test_rack_motion_refused_on_unobserved_or_unknown_state() {
    // Nothing polled: no print state, no holder.
    let (mut client, broker) = connect_idle_client(PrinterModel::H3C).await;
    assert!(matches!(
        client
            .exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0))
            .await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.refresh_rack_hotend(0).await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");

    // Print state observed idle, but no `device.holder`.
    let report = br#"{"print":{"gcode_state":"IDLE","device":{"nozzle":{"exist":65536,"state":0,
        "info":[{"id":16,"addr_id":0,"type":"HS01"}]}}}}"#
        .to_vec();
    let (mut client, broker) = polled_h3c(report, |_s| async move {}).await;
    assert!(matches!(
        client
            .exchange_hotend(RackPosition::Dock(0), RackPosition::Toolhead)
            .await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.move_direct_rack(DirectRackPosition::Up).await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.refresh_rack_hotend(0).await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");

    // Holder present with `stat` -1 (unknown).
    let (mut client, broker) =
        polled_h3c(rack_report("IDLE", DIRECT_INFO2, -1, 0), |_s| async move {}).await;
    assert!(matches!(
        client
            .exchange_hotend(RackPosition::Dock(0), RackPosition::Toolhead)
            .await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.move_direct_rack(DirectRackPosition::Up).await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.refresh_rack_hotend(0).await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

/// Every method the rack motion guards cover.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Motion {
    Exchange,
    ExchangeSkippingCheck,
    MoveDirect,
    MoveAb,
    RefreshOne,
    RefreshAll,
}

impl Motion {
    const ALL: [Self; 6] = [
        Self::Exchange,
        Self::ExchangeSkippingCheck,
        Self::MoveDirect,
        Self::MoveAb,
        Self::RefreshOne,
        Self::RefreshAll,
    ];

    async fn send(
        self,
        client: &mut TestClient<TokioIo<DuplexStream>>,
    ) -> Result<CommandHandle, Error> {
        let (from, to) = (RackPosition::Toolhead, RackPosition::Dock(0));
        match self {
            Self::Exchange => client.exchange_hotend(from, to).await,
            Self::ExchangeSkippingCheck => {
                client.exchange_hotend_skipping_temper_check(from, to).await
            }
            Self::MoveDirect => client.move_direct_rack(DirectRackPosition::Up).await,
            Self::MoveAb => client.move_ab_rack(AbRackPosition::Home).await,
            Self::RefreshOne => client.refresh_rack_hotend(0).await,
            Self::RefreshAll => client.refresh_all_rack_hotends().await,
        }
    }

    /// The `device.holder.info2` whose rack type this motion is for.
    fn info2(self) -> u32 {
        if self == Self::MoveAb {
            1
        } else {
            DIRECT_INFO2
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::Exchange | Self::ExchangeSkippingCheck => "nozzle_exchange",
            Self::MoveDirect | Self::MoveAb => "nozzle_holder_ctrl",
            Self::RefreshOne | Self::RefreshAll => "holder_nozzle_refresh",
        }
    }
}

/// Whether `result` is the refusal that tells the caller to poll for a full report.
fn refused_as_stale(result: &Result<CommandHandle, Error>) -> bool {
    matches!(result, Err(Error::InvalidState(message)) if message.contains("has_full_report"))
}

/// Polls past command outcomes until a status report has been applied.
async fn poll_report(client: &mut TestClient<TokioIo<DuplexStream>>) {
    while !matches!(
        client
            .poll_telemetry()
            .await
            .expect("poll_telemetry failed"),
        TelemetryEvent::Report(..)
    ) {}
}

/// An H3C client that polled `before`, reconnected, and polled `after`, each padded to a full report.
async fn reattached(before: Vec<u8>, after: &[u8]) -> TestClient<TokioIo<DuplexStream>> {
    let (mut client, first) = polled_h3c(before, |_s| async move {}).await;
    first.await.expect("first broker panicked");
    client.disconnect_mqtt().await;
    let after = full_report(after);
    let (stream, _broker) = spawn_broker(move |mut s| async move {
        handle_mqtt_handshake(&mut s).await;
        read_publish_payload(&mut s).await; // the connect-time pushall
        ReportPublisher::new(SERIAL).publish(&mut s, &after).await;
        // Keeps the broker's end open for the command under test.
        std::future::pending::<()>().await;
    });
    client
        .attach_mqtt(connect_test_mqtt(stream, SERIAL).await)
        .await;
    poll_report(&mut client).await;
    client
}

/// An idle printer and rack from before a reconnect let no motion through (#886).
///
/// Not with no session, not on the new one before its first report, and not after an incremental
/// report there. A full report on the new connection does.
#[tokio::test]
async fn test_rack_motion_needs_a_full_report_on_this_connection() {
    for motion in Motion::ALL {
        let idle = rack_report("IDLE", motion.info2(), 0, 0);
        let (mut client, first) = polled_h3c(idle.clone(), |_s| async move {}).await;
        first.await.expect("first broker panicked");
        client.disconnect_mqtt().await;
        let result = motion.send(&mut client).await;
        assert!(refused_as_stale(&result), "{motion:?}: {result:?}");

        let (stream, second) = spawn_broker(move |mut s| async move {
            handle_mqtt_handshake(&mut s).await;
            let pushall = read_publish_payload(&mut s).await;
            assert_eq!(pushall["pushing"]["command"], "pushall");
            assert_nothing_published(&mut s).await;
            let mut reports = ReportPublisher::new(SERIAL);
            reports.publish(&mut s, &idle).await;
            assert_nothing_published(&mut s).await;
            reports.publish(&mut s, &full_report(&idle)).await;
            read_publish_payload(&mut s).await
        });
        client
            .attach_mqtt(connect_test_mqtt(stream, SERIAL).await)
            .await;
        let result = motion.send(&mut client).await;
        assert!(refused_as_stale(&result), "{motion:?}: {result:?}");
        poll_report(&mut client).await;
        let result = motion.send(&mut client).await;
        assert!(refused_as_stale(&result), "{motion:?}: {result:?}");
        poll_report(&mut client).await;
        motion
            .send(&mut client)
            .await
            .unwrap_or_else(|e| panic!("{motion:?}: {e}"));
        let sent = second.await.expect("second broker panicked");
        assert_eq!(sent["print"]["command"], motion.command());
    }
}

/// A full report without a print state or rack status doesn't revive the old ones (#886).
#[tokio::test]
async fn test_rack_motion_needs_each_state_reported_on_this_connection() {
    const NOZZLE: &str = r#""nozzle":{"exist":65536,"info":[{"id":16,"addr_id":0,"type":"HS01"}]}"#;
    for motion in Motion::ALL {
        let holder = format!(r#""holder":{{"info2":{},"stat":0}}"#, motion.info2());
        for (missing, report) in [
            (
                "print state",
                format!(r#"{{"print":{{"device":{{{holder},{NOZZLE}}}}}}}"#),
            ),
            (
                "rack status",
                format!(r#"{{"print":{{"gcode_state":"IDLE","device":{{{NOZZLE}}}}}}}"#),
            ),
        ] {
            let before = rack_report("IDLE", motion.info2(), 0, 0);
            let mut client = reattached(before, report.as_bytes()).await;
            assert!(client.telemetry().has_full_report());
            let result = motion.send(&mut client).await;
            assert!(
                matches!(&result, Err(Error::InvalidState(m)) if m.contains(missing)),
                "{motion:?} without a {missing}: {result:?}"
            );
        }
    }
}

/// A hotend reported only before the reconnect is not there to refresh (#886).
#[tokio::test]
async fn test_rack_refresh_ignores_a_hotend_from_an_earlier_connection() {
    let report = br#"{"print":{"gcode_state":"IDLE","device":{"holder":{"stat":0}}}}"#;
    let mut client = reattached(rack_report("IDLE", DIRECT_INFO2, 0, 0), report).await;
    for motion in [Motion::RefreshOne, Motion::RefreshAll] {
        let result = motion.send(&mut client).await;
        assert!(
            matches!(&result, Err(Error::InvalidState(m)) if m.contains("hotend")),
            "{motion:?}: {result:?}"
        );
    }
}

/// `extrude` refuses on a cold mounted hotend from before a reconnect only until the new connection has sent a full report (#889).
#[tokio::test]
async fn test_extrude_drops_an_earlier_connections_mounted_hotend_after_a_full_report() {
    let cold = br#"{"print":{"gcode_state":"IDLE","device":{
        "extruder":{"state":1,"info":[{"id":0,"temp":220}]},
        "nozzle":{"info":[{"id":0,"addr_id":5,"temp":25}]}}}}"#;
    let (mut client, broker) = polled_h3c(cold.to_vec(), |_s| async move {}).await;
    broker.await.expect("broker panicked");
    client.disconnect_mqtt().await;
    let result = client.extrude(None, None).await;
    assert!(
        matches!(&result, Err(Error::ModelMismatch(m)) if m.contains("device.nozzle.info")),
        "{result:?}"
    );

    // The new full report has no hotend list, so nothing replaces the cached one.
    let report = br#"{"print":{"gcode_state":"IDLE","device":{"extruder":{"state":1,"info":[{"id":0,"temp":220}]}}}}"#;
    let mut client = reattached(cold.to_vec(), report).await;
    assert!(client.telemetry().has_full_report());
    client
        .extrude(None, None)
        .await
        .expect("the old reading no longer counts");
}

/// Busy values from before a reconnect stop refusing after a full idle report, even those it omits (#886).
#[tokio::test]
async fn test_rack_motion_sent_after_a_stale_busy_state() {
    for motion in Motion::ALL {
        let info2 = motion.info2();
        let busy = format!(
            r#"{{"print":{{"gcode_state":"RUNNING","device":{{
                "holder":{{"info2":{info2},"stat":11}},
                "extruder":{{"state":524288}},"nozzle":{{"state":16}}}}}}}}"#
        );
        // Neither the reading count nor the extruder state is reported again.
        let idle = format!(
            r#"{{"print":{{"gcode_state":"IDLE","device":{{
                "holder":{{"info2":{info2},"stat":0}},
                "nozzle":{{"exist":65536,"info":[{{"id":16,"addr_id":0,"type":"HS01"}}]}}}}}}}}"#
        );
        let mut client = reattached(busy.into_bytes(), idle.as_bytes()).await;
        motion
            .send(&mut client)
            .await
            .unwrap_or_else(|e| panic!("{motion:?}: {e}"));
    }
}

/// On a broken session a rack motion refuses instead of redialing, and polling as the error says recovers (#886).
#[tokio::test]
async fn test_rack_motion_refused_on_a_poisoned_session_until_polled() {
    let idle = full_report(&rack_report("IDLE", DIRECT_INFO2, 0, 0));
    let report = idle.clone();
    let (stream_a, broker_a) = spawn_broker(move |mut s| async move {
        handle_mqtt_handshake(&mut s).await;
        read_publish_payload(&mut s).await; // the connect-time pushall
        read_publish_payload(&mut s).await; // request_pushall
        ReportPublisher::new(SERIAL).publish(&mut s, &report).await;
        // Dropping the stream makes the client's next write fail.
    });
    let (factory, container) = MockDataStreamFactory::with_stream(stream_a);
    let mut client =
        PrinterClient::new(DummyTlsConnector, factory, test_identity(PrinterModel::H3C));
    client.request_pushall().await.expect("first dial");
    client.poll_telemetry().await.expect("idle report");
    assert!(client.telemetry().has_full_report());
    broker_a.await.expect("first broker panicked");
    assert!(client.pause_print().await.is_err(), "the peer is gone");

    let (stream_b, broker_b) = spawn_broker(move |mut s| async move {
        handle_mqtt_handshake(&mut s).await;
        let pushall = read_publish_payload(&mut s).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        ReportPublisher::new(SERIAL).publish(&mut s, &idle).await;
        read_publish_payload(&mut s).await
    });
    *container.lock().await = Some(stream_b);

    let (from, to) = (RackPosition::Toolhead, RackPosition::Dock(0));
    let result = client.exchange_hotend(from, to).await;
    assert!(refused_as_stale(&result), "{result:?}");
    assert!(
        container.lock().await.is_some(),
        "the refused motion must not redial"
    );
    assert!(
        !client.telemetry().has_full_report(),
        "a broken session's report must not end the wait the error asks for"
    );
    let arrived = client
        .poll_telemetry_until(std::time::Duration::from_secs(5), |t| t.has_full_report())
        .await
        .expect("polling redials");
    assert!(arrived);
    client
        .exchange_hotend(from, to)
        .await
        .expect("a current idle report lets the motion through");
    let sent = broker_b.await.expect("second broker panicked");
    assert_eq!(sent["print"]["command"], "nozzle_exchange");
}
