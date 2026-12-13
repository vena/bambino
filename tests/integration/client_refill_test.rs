//! # `refill` against the in-memory broker
//!
//! **No request, reply or populated `RefillInfo` was ever captured.** The reply shapes are invented from
//! BambuStudio's `DevFilaAutoRefillMgrCtrl.cpp`, so these tests prove the client's handling, not
//! the printer's behaviour.

use bambino::client::{AckExpectation, SEQUENCE_ID_FLOOR, TelemetryEvent};
use bambino::error::Error;
use bambino::models::PrinterModel;
use bambino::mqtt::commands::{RefillBlockCode, RefillBlockLevel, RefillReply, RefillResult};
use bambino::types::RefillSlot;

use crate::common::client::{SERIAL, TestClient, with_broker};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};

/// `fun2` with bits 25 and 26 set.
const FUN2_REFILL: &str = "6000000";
/// `fun2` with bit 25 only.
const FUN2_REFILL_INFO_ONLY: &str = "2000000";

type Handler = Box<dyn FnOnce(serde_json::Value) -> String + Send>;

/// A client whose broker reports `fun2` (when given) and answers one request with what `handler` returns.
///
/// `handler` receives the request, asserts on it, and returns the reply text. Pass `None` for a
/// call the client must refuse before publishing.
async fn refill_client(
    model: PrinterModel,
    fun2: Option<&'static str>,
    handler: Option<Handler>,
) -> (
    TestClient<bambino::io::TokioIo<tokio::io::DuplexStream>>,
    tokio::task::JoinHandle<()>,
) {
    let (mut client, broker_task) = with_broker(SERIAL, model, move |mut server_stream| async move {
        let mut reports = ReportPublisher::new(SERIAL);
        handle_mqtt_handshake(&mut server_stream).await;
        if let Some(fun2) = fun2 {
            let status = format!(r#"{{"print":{{"command":"push_status","fun2":"{fun2}"}}}}"#);
            reports.publish(&mut server_stream, status.as_bytes()).await;
        }
        if let Some(handler) = handler {
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "refill");
            let reply = handler(json);
            // A decoy for another client's request comes first and must be ignored.
            let decoy = r#"{"print":{"command":"refill","sequence_id":"99999","refill_command":3,"result":-3}}"#;
            reports.publish(&mut server_stream, decoy.as_bytes()).await;
            reports.publish(&mut server_stream, reply.as_bytes()).await;
        }
    })
    .await;
    if fun2.is_some() {
        client
            .poll_telemetry()
            .await
            .expect("poll_telemetry failed");
    }
    (client, broker_task)
}

/// A reply to the request `json`, echoing its `sequence_id` and `refill_command`.
fn reply_to(json: &serde_json::Value, extra: &str) -> String {
    format!(
        r#"{{"print":{{"command":"refill","sequence_id":"{}","refill_command":{}{extra}}}}}"#,
        json["print"]["sequence_id"].as_str().unwrap(),
        json["print"]["refill_command"],
    )
}

#[tokio::test]
async fn test_refill_query_returns_the_blocked_slots() {
    let handler: Handler = Box::new(|json| {
        assert_eq!(json["print"]["refill_command"], 5);
        assert_eq!(json["print"]["version"], 0);
        assert_eq!(
            json["print"]["sequence_id"],
            (SEQUENCE_ID_FLOOR + 1).to_string()
        );
        assert!(json["print"].get("to_pos").is_none());
        reply_to(
            &json,
            r#","result":0,"blocked":[{"pos":1,"block":1},{"pos":259,"block":27}]"#,
        )
    });
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    let query = client.refill_query().await.expect("a query result");
    assert_eq!(query.result, RefillResult::Success);
    assert_eq!(
        query.blocks_of(RefillSlot::new(0, 1)),
        [RefillBlockCode::EmptySlot]
    );
    assert_eq!(query.blocked[1].slot, RefillSlot::new(1, 3));
    assert_eq!(query.blocked[1].level(), RefillBlockLevel::Warning);
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_refill_query_next_sends_the_picked_slot() {
    let handler: Handler = Box::new(|json| {
        assert_eq!(json["print"]["refill_command"], 6);
        assert_eq!(json["print"]["to_pos"], 259);
        reply_to(&json, r#","result":1"#)
    });
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    let query = client
        .refill_query_next(RefillSlot::new(1, 3))
        .await
        .expect("a query result");
    assert_eq!(query.result, RefillResult::SuccessWithWarning);
    assert!(query.blocked.is_empty());
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_refill_edit_sends_pos_to_pos_and_as_head() {
    let handler: Handler = Box::new(|json| {
        assert_eq!(json["print"]["refill_command"], 3);
        assert_eq!(json["print"]["version"], 0);
        assert_eq!(json["print"]["pos"], 2);
        assert_eq!(json["print"]["to_pos"], 259);
        assert_eq!(json["print"]["as_head"], false);
        reply_to(&json, r#","result":1"#)
    });
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    let result = client
        .refill_edit(RefillSlot::new(0, 2), RefillSlot::new(1, 3), false)
        .await
        .expect("accepted");
    assert_eq!(result, RefillResult::SuccessWithWarning);
    broker_task.await.expect("Broker task panicked");
}

/// An integer `result` of `-3` is a refusal naming BambuStudio's meaning, not "no verdict".
#[tokio::test]
async fn test_refill_refusal_carries_the_codes_meaning() {
    let handler: Handler = Box::new(|json| reply_to(&json, r#","result":-3"#));
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    match client.refill_remove(RefillSlot::new(0, 2)).await {
        Err(Error::ProtocolViolation(message)) => {
            assert!(
                message.contains("invalid pos, to_pos, or group_tag"),
                "{message}"
            );
            assert!(message.contains("-3"), "{message}");
        }
        other => panic!("{other:?}"),
    }
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_refill_reply_without_an_integer_result_is_an_error() {
    let handler: Handler = Box::new(|json| reply_to(&json, r#","result":"success""#));
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    let outcome = client.refill_reset("GFA00_2_1").await;
    assert!(
        matches!(outcome, Err(Error::ProtocolViolation(_))),
        "{outcome:?}"
    );
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_refill_reset_sends_the_group_tag() {
    let handler: Handler = Box::new(|json| {
        assert_eq!(json["print"]["refill_command"], 1);
        assert_eq!(json["print"]["group_tag"], "GFA00_2_1");
        reply_to(&json, r#","result":0"#)
    });
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    assert_eq!(
        client.refill_reset("GFA00_2_1").await.expect("accepted"),
        RefillResult::Success
    );
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_refill_create_group_uses_version_1_for_members() {
    let handler: Handler = Box::new(|json| {
        assert_eq!(json["print"]["refill_command"], 3);
        assert_eq!(json["print"]["version"], 1);
        assert_eq!(json["print"]["to_pos"], 0);
        assert_eq!(json["print"]["pos"], serde_json::json!([1, 256]));
        assert!(json["print"].get("as_head").is_none());
        reply_to(&json, r#","result":0"#)
    });
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    client
        .refill_create_group(
            RefillSlot::new(0, 0),
            &[RefillSlot::new(0, 1), RefillSlot::new(1, 0)],
        )
        .await
        .expect("accepted");
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_refill_create_group_without_members_opens_a_chain_on_the_head() {
    let handler: Handler = Box::new(|json| {
        assert_eq!(json["print"]["version"], 0);
        assert_eq!(json["print"]["pos"], 2);
        assert_eq!(json["print"]["to_pos"], 2);
        assert_eq!(json["print"]["as_head"], true);
        reply_to(&json, r#","result":0"#)
    });
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    client
        .refill_create_group(RefillSlot::new(0, 2), &[])
        .await
        .expect("accepted");
    broker_task.await.expect("Broker task panicked");
}

/// Without both `fun2` bits every method is refused, with nothing published.
#[tokio::test]
async fn test_refill_is_gated_on_fun2_bits_25_and_26() {
    for fun2 in [None, Some(FUN2_REFILL_INFO_ONLY), Some("4000000")] {
        let (mut client, broker_task) = refill_client(PrinterModel::H2D, fun2, None).await;
        let slot = RefillSlot::new(0, 0);
        assert!(matches!(
            client.refill_query().await,
            Err(Error::ModelMismatch(_))
        ));
        assert!(matches!(
            client.refill_query_next(slot).await,
            Err(Error::ModelMismatch(_))
        ));
        assert!(matches!(
            client.refill_edit(slot, slot, true).await,
            Err(Error::ModelMismatch(_))
        ));
        assert!(matches!(
            client.refill_create_group(slot, &[]).await,
            Err(Error::ModelMismatch(_))
        ));
        assert!(matches!(
            client.refill_remove(slot).await,
            Err(Error::ModelMismatch(_))
        ));
        assert!(matches!(
            client.refill_reset("tag").await,
            Err(Error::ModelMismatch(_))
        ));
        broker_task.await.expect("Broker task panicked");
    }
}

#[tokio::test]
async fn test_refill_refuses_a_slot_no_unit_answers_to() {
    let (mut client, broker_task) = refill_client(PrinterModel::H2D, Some(FUN2_REFILL), None).await;
    for slot in [
        RefillSlot::new(0, 4),
        RefillSlot::new(4, 0),
        RefillSlot::new(128, 1),
        RefillSlot::new(255, 1),
    ] {
        let result = client.refill_edit(slot, slot, true).await;
        assert!(matches!(result, Err(Error::InvalidArgument(_))), "{slot:?}");
    }
    assert!(matches!(
        client.refill_reset("").await,
        Err(Error::InvalidArgument(_))
    ));
    broker_task.await.expect("Broker task panicked");
}

/// Issue #271's rule: the A2L-attached AMS Lite is accepted as `6` or `16` and sent as `16`.
#[tokio::test]
async fn test_refill_addresses_ams_lite_on_a2l_as_16() {
    for ams_id in [6u8, 16] {
        let handler: Handler = Box::new(|json| {
            // `(16 << 8) | 1`.
            assert_eq!(json["print"]["pos"], 4097);
            assert_eq!(json["print"]["to_pos"], 4097);
            reply_to(&json, r#","result":0"#)
        });
        let (mut client, broker_task) =
            refill_client(PrinterModel::A2L, Some(FUN2_REFILL), Some(handler)).await;
        client
            .refill_remove(RefillSlot::new(ams_id, 1))
            .await
            .unwrap_or_else(|e| panic!("refill_remove({ams_id}) failed: {e:?}"));
        broker_task.await.expect("Broker task panicked");
    }
}

/// `print.RefillInfo` is cached and replaced wholesale by the next push that carries it.
#[tokio::test]
async fn test_refill_info_is_cached_and_replaced() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            for frame in [
                r#"{"print":{"command":"push_status","RefillInfo":[{"tag":"a","spool":[{"pos":0},{"pos":1}]},{"tag":"b","spool":[{"pos":256}]}]}}"#,
                r#"{"print":{"command":"push_status","gcode_state":"IDLE"}}"#,
                r#"{"print":{"command":"push_status","RefillInfo":[{"tag":"c","spool":[{"pos":512}]}]}}"#,
            ] {
                reports.publish(&mut server_stream, frame.as_bytes()).await;
            }
        })
        .await;
    assert!(client.telemetry().refill_info().is_none());

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert_eq!(
        client
            .telemetry()
            .refill_info()
            .expect("cached")
            .groups
            .len(),
        2
    );

    // A push without the key leaves the cache alone.
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert_eq!(
        client
            .telemetry()
            .refill_info()
            .expect("cached")
            .groups
            .len(),
        2
    );

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    let info = client.telemetry().refill_info().expect("cached");
    assert_eq!(info.groups.len(), 1);
    assert_eq!(info.groups[0].tag.as_deref(), Some("c"));
    assert_eq!(info.groups[0].head(), Some(RefillSlot::new(2, 0)));
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_request_refill_edit_reply_arrives_as_a_command_event() {
    let handler: Handler = Box::new(|json| {
        assert_eq!(json["print"]["refill_command"], 3);
        reply_to(&json, r#","result":1"#)
    });
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    let handle = client
        .request_refill_edit(RefillSlot::new(0, 2), RefillSlot::new(1, 3), false)
        .await
        .expect("request");
    assert_eq!(handle.ack(), AckExpectation::Echoes);
    // The broker's decoy for another client comes first.
    assert!(matches!(
        client.poll_telemetry().await.expect("poll_telemetry"),
        TelemetryEvent::Unknown(_)
    ));
    match client.poll_telemetry().await.expect("poll_telemetry") {
        TelemetryEvent::Command(resolution, Some(msg)) => {
            assert_eq!(resolution.handle, handle);
            let reply = RefillReply::from_reply(&msg.payload)
                .expect("a refill reply")
                .expect("parses");
            assert_eq!(
                reply.verdict().expect("accepted"),
                RefillResult::SuccessWithWarning
            );
        }
        other => panic!("expected a Command event with its message, got {other:?}"),
    }
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_request_refill_query_reply_decodes_with_query_verdict() {
    let handler: Handler =
        Box::new(|json| reply_to(&json, r#","result":0,"blocked":[{"pos":1,"block":1}]"#));
    let (mut client, broker_task) =
        refill_client(PrinterModel::H2D, Some(FUN2_REFILL), Some(handler)).await;

    let handle = client.request_refill_query().await.expect("request");
    assert_eq!(handle.ack(), AckExpectation::Echoes);
    let _decoy = client.poll_telemetry().await.expect("poll_telemetry");
    match client.poll_telemetry().await.expect("poll_telemetry") {
        TelemetryEvent::Command(resolution, Some(msg)) => {
            assert_eq!(resolution.handle, handle);
            let query = RefillReply::from_reply(&msg.payload)
                .expect("a refill reply")
                .expect("parses")
                .query_verdict()
                .expect("a query result");
            assert_eq!(
                query.blocks_of(RefillSlot::new(0, 1)),
                [RefillBlockCode::EmptySlot]
            );
        }
        other => panic!("expected a Command event with its message, got {other:?}"),
    }
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_request_refill_refuses_before_publishing() {
    // Without the fun2 bits, and for an empty tag, nothing is published.
    let (mut client, broker_task) = refill_client(PrinterModel::H2D, None, None).await;
    assert!(matches!(
        client.request_refill_query().await,
        Err(Error::ModelMismatch(_))
    ));
    broker_task.await.expect("Broker task panicked");

    let (mut client, broker_task) = refill_client(PrinterModel::H2D, Some(FUN2_REFILL), None).await;
    assert!(matches!(
        client.request_refill_reset("").await,
        Err(Error::InvalidArgument(_))
    ));
    broker_task.await.expect("Broker task panicked");
}

#[test]
fn test_refill_from_reply_none_for_another_command_and_error_for_a_malformed_one() {
    assert!(RefillReply::from_reply(br#"{"print":{"command":"push_status"}}"#).is_none());
    assert!(RefillReply::from_reply(b"not json").is_none());
    // Names the command but lacks its `sequence_id`.
    assert!(matches!(
        RefillReply::from_reply(br#"{"print":{"command":"refill","result":0}}"#),
        Some(Err(Error::Serialization(_)))
    ));
}
