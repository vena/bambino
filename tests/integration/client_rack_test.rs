//! # Hotend rack control commands (#703)
//!
//! Wire payloads and every client-side refusal of the rack control methods.

use bambino::client::{AbRackPosition, DirectRackPosition, RackPosition};
use bambino::error::Error;
use bambino::models::PrinterModel;
use bambino::mqtt::PrintJobConfig;

use bambino::io::TokioIo;

use crate::client_negative_test::assert_nothing_published;
use crate::common::client::{SERIAL, TestClient, connect_idle_client, with_broker};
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

/// Connects a client that has polled `report` and then serves `expect` on the broker side.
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
        reports.publish(&mut server_stream, &report).await;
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
