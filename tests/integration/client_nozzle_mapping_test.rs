//! # `get_auto_nozzle_mapping` against the in-memory broker
//!
//! The reply shapes are invented from BambuStudio's `ParseAutoNozzleMapping`: no real reply was
//! ever captured, so these tests prove the client's handling, not the printer's behaviour.

use bambino::ams::{AmsMappingResult, MappingNozzles, derive_ams_mapping};
use bambino::client::{AckExpectation, SEQUENCE_ID_FLOOR, TelemetryEvent};
use bambino::error::Error;
use bambino::ftps::project::{PlateFilaments, parse_slice_info};
use bambino::models::PrinterModel;
use bambino::mqtt::PrintJobConfig;
use bambino::mqtt::commands::AutoNozzleMappingReply;

use crate::common::client::{SERIAL, with_broker};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};

/// A plate whose slicer assigned nozzles dynamically, so version 1 is the request.
const DYNAMIC_PLATE: &str = r##"<config><plate>
    <metadata key="index" value="1"/>
    <metadata key="enable_filament_dynamic_map" value="true"/>
    <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
    <nozzle id="1" extruder_id="2" nozzle_diameter="0.6" volume_type="High Flow"/>
</plate></config>"##;

/// A plate with no dynamic map and nothing on the right extruder: version 0 sends nothing.
const LEFT_ONLY_PLATE: &str = r##"<config><plate>
    <metadata key="index" value="1"/>
    <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
</plate></config>"##;

fn plate(xml: &str) -> PlateFilaments {
    parse_slice_info(xml, 1).expect("plate 1")
}

fn job() -> PrintJobConfig {
    PrintJobConfig::new("j.3mf", "Metadata/plate_1.gcode")
}

/// A result with no filaments in it, from a plate that lists none.
fn no_ams() -> AmsMappingResult {
    let empty = plate(r#"<config><plate><metadata key="index" value="1"/></plate></config>"#);
    derive_ams_mapping(&empty, None, &[], MappingNozzles::Single)
}

/// Serves one version 1 request on an H3C, answering with `reply` (the request's `sequence_id` in, the reply text out), and runs the client call.
async fn run_dynamic_plate(
    reply: impl FnOnce(&str) -> String + Send + 'static,
) -> Result<Option<Vec<i32>>, Error> {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "get_auto_nozzle_mapping");
            assert_eq!(json["print"]["version"], 1);
            assert_eq!(json["print"]["group_info"][0]["vol"], "Standard");
            assert_eq!(json["print"]["group_info"][1]["vol"], "High Flow");
            let seq = json["print"]["sequence_id"].as_str().unwrap().to_owned();
            assert_eq!(seq, (SEQUENCE_ID_FLOOR + 1).to_string());

            // A decoy for another client's request comes first and must be ignored.
            let decoy = r#"{"print":{"command":"get_auto_nozzle_mapping","sequence_id":"99999","result":"success","mapping":[7,7]}}"#;
            reports.publish(&mut server_stream, decoy.as_bytes()).await;
            reports
                .publish(&mut server_stream, reply(&seq).as_bytes())
                .await;
        })
        .await;

    let result = client
        .get_auto_nozzle_mapping(&job(), &plate(DYNAMIC_PLATE), &[], &no_ams())
        .await;
    broker_task.await.expect("Broker task panicked");
    result
}

#[tokio::test]
async fn test_get_auto_nozzle_mapping_returns_the_replys_mapping() {
    let result = run_dynamic_plate(|seq| {
        format!(
            r#"{{"print":{{"command":"get_auto_nozzle_mapping","sequence_id":"{seq}","result":"success","type":"auto","version":1,"mapping":[16,0,-1]}}}}"#
        )
    })
    .await;
    assert_eq!(result.expect("a mapping"), Some(vec![16, 0, -1]));
}

#[tokio::test]
async fn test_get_auto_nozzle_mapping_fail_reply_is_an_error_carrying_the_reason() {
    for result in ["fail", "failed"] {
        let outcome = run_dynamic_plate(move |seq| {
            format!(
                r#"{{"print":{{"command":"get_auto_nozzle_mapping","sequence_id":"{seq}","result":"{result}","reason":"no usable nozzle","errno":-5}}}}"#
            )
        })
        .await;
        match outcome {
            Err(Error::ProtocolViolation(message)) => {
                assert!(message.contains("no usable nozzle"), "{message}");
                assert!(message.contains("-5"), "{message}");
            }
            other => panic!("{result}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn test_get_auto_nozzle_mapping_missing_or_empty_mapping_is_none() {
    let empty = run_dynamic_plate(|seq| {
        format!(
            r#"{{"print":{{"command":"get_auto_nozzle_mapping","sequence_id":"{seq}","result":"success","mapping":[]}}}}"#
        )
    })
    .await;
    assert_eq!(empty.expect("not an error"), None);

    let absent = run_dynamic_plate(|seq| {
        format!(
            r#"{{"print":{{"command":"get_auto_nozzle_mapping","sequence_id":"{seq}","result":"success"}}}}"#
        )
    })
    .await;
    assert_eq!(absent.expect("not an error"), None);
}

#[tokio::test]
async fn test_get_auto_nozzle_mapping_refuses_a_printer_without_a_rack() {
    // Nothing is published, so the broker only sees the handshake.
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
        })
        .await;
    let result = client
        .get_auto_nozzle_mapping(&job(), &plate(DYNAMIC_PLATE), &[], &no_ams())
        .await;
    assert!(
        matches!(result, Err(Error::InvalidArgument(_))),
        "{result:?}"
    );
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_get_auto_nozzle_mapping_sends_nothing_when_version_0_has_nothing_to_ask() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
        })
        .await;
    let result = client
        .get_auto_nozzle_mapping(&job(), &plate(LEFT_ONLY_PLATE), &[], &no_ams())
        .await;
    assert_eq!(result.expect("not an error"), None);
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_get_auto_nozzle_mapping_malformed_matching_reply_is_a_serialization_error() {
    let outcome = run_dynamic_plate(|seq| {
        format!(
            r#"{{"print":{{"command":"get_auto_nozzle_mapping","sequence_id":"{seq}","result":"success","mapping":"x"}}}}"#
        )
    })
    .await;
    assert!(
        matches!(outcome, Err(Error::Serialization(_))),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn test_request_auto_nozzle_mapping_reply_arrives_as_a_command_event() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "get_auto_nozzle_mapping");
            let seq = json["print"]["sequence_id"].as_str().unwrap().to_owned();
            assert_eq!(seq, (SEQUENCE_ID_FLOOR + 1).to_string());
            let reply = format!(
                r#"{{"print":{{"command":"get_auto_nozzle_mapping","sequence_id":"{seq}","result":"success","mapping":[16,0]}}}}"#
            );
            reports.publish(&mut server_stream, reply.as_bytes()).await;
        })
        .await;

    let handle = client
        .request_auto_nozzle_mapping(&job(), &plate(DYNAMIC_PLATE), &[], &no_ams())
        .await
        .expect("request")
        .expect("a request is sent");
    assert_eq!(handle.ack(), AckExpectation::Echoes);
    match client.poll_telemetry().await.expect("poll_telemetry") {
        TelemetryEvent::Command(resolution, Some(msg)) => {
            assert_eq!(resolution.handle, handle);
            let reply = AutoNozzleMappingReply::from_reply(&msg.payload)
                .expect("a reply")
                .expect("parses");
            assert_eq!(reply.into_mapping().expect("verdict"), Some(vec![16, 0]));
        }
        other => panic!("expected a Command event with its message, got {other:?}"),
    }
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_request_auto_nozzle_mapping_sends_nothing_when_there_is_nothing_to_ask() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
        })
        .await;
    let handle = client
        .request_auto_nozzle_mapping(&job(), &plate(LEFT_ONLY_PLATE), &[], &no_ams())
        .await
        .expect("not an error");
    assert!(handle.is_none());
    broker_task.await.expect("Broker task panicked");
}

#[test]
fn test_auto_nozzle_mapping_from_reply_none_for_another_command_and_error_for_a_malformed_one() {
    assert!(
        AutoNozzleMappingReply::from_reply(br#"{"print":{"command":"push_status"}}"#).is_none()
    );
    assert!(AutoNozzleMappingReply::from_reply(b"not json").is_none());
    assert!(matches!(
        AutoNozzleMappingReply::from_reply(
            br#"{"print":{"command":"get_auto_nozzle_mapping","sequence_id":"1","mapping":"x"}}"#
        ),
        Some(Err(Error::Serialization(_)))
    ));
    let ok = AutoNozzleMappingReply::from_reply(
        br#"{"print":{"command":"get_auto_nozzle_mapping","sequence_id":"1","result":"fail","reason":"r"}}"#,
    )
    .expect("a reply")
    .expect("parses");
    assert!(matches!(
        ok.into_mapping(),
        Err(Error::ProtocolViolation(_))
    ));
}
