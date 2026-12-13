//! # `PrinterClient::channels()`
//!
//! The views borrow disjoint parts of one client, so their channels can work at the same time.
//! These tests prove the overlap rather than the speed: each mock answers only once the other
//! channel has started, so a client that ran the two connects one after the other would never
//! finish.

use std::time::Duration;

use tokio::sync::oneshot;

use bambino::client::{
    Channels, DummyFactory, DummyTls, PrinterClient, TelemetryEvent, UploadStorages,
};
use bambino::error::Error;
use bambino::models::PrinterModel;

use crate::common::client::{SERIAL, spawn_broker, test_identity};
use crate::common::io::{DummyTlsConnector, MockDataStreamFactory};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};
use crate::file_tunnel_test::{
    MAGIC_CTRL, MAGIC_CTRL_REPLY, MAGIC_LOGIN, MAGIC_LOGIN_ACK, read_frame, write_frame,
};

/// Long enough for any real run, short enough that a deadlock fails the test instead of hanging.
const OVERLAP_DEADLINE: Duration = Duration::from_secs(5);

#[tokio::test]
async fn mqtt_and_file_tunnel_connect_at_once_on_one_client() {
    let (tunnel_login_seen, tunnel_login_rx) = oneshot::channel::<()>();
    let (mqtt_connected, mqtt_connected_rx) = oneshot::channel::<()>();

    // The broker accepts the MQTT CONNECT only after the tunnel has sent its login.
    let (mqtt_stream, broker) = spawn_broker(move |mut server| async move {
        tunnel_login_rx.await.expect("the tunnel never logged in");
        handle_mqtt_handshake(&mut server).await;
        mqtt_connected.send(()).unwrap();
        let pushall = read_publish_payload(&mut server).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        ReportPublisher::new(SERIAL)
            .publish(
                &mut server,
                br#"{"print":{"command":"push_status","gcode_state":"IDLE"}}"#,
            )
            .await;
    });

    // The tunnel answers its login only after the MQTT session is up.
    let (tunnel_stream, tunnel) = spawn_broker(move |mut server| async move {
        let (magic, _) = read_frame(&mut server).await;
        assert_eq!(magic, MAGIC_LOGIN);
        tunnel_login_seen.send(()).unwrap();
        mqtt_connected_rx.await.expect("MQTT never connected");
        write_frame(&mut server, MAGIC_LOGIN_ACK, &[0, 0, 0, 0]).await;
        let (magic, _) = read_frame(&mut server).await;
        assert_eq!(magic, MAGIC_CTRL);
        write_frame(
            &mut server,
            MAGIC_CTRL_REPLY,
            br#"{"mtype":12291,"sequence":0,"result":0,"reply":{}}"#,
        )
        .await;
        let (magic, _) = read_frame(&mut server).await;
        assert_eq!(magic, MAGIC_CTRL);
        write_frame(
            &mut server,
            MAGIC_CTRL_REPLY,
            br#"{"cmdtype":7,"mtype":12289,"reply":{"storage":["emmc","udisk"]},"result":0,"sequence":1}"#,
        )
        .await;
    });

    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let (tunnel_factory, _) = MockDataStreamFactory::with_stream(tunnel_stream);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, tunnel_factory);

    let Channels {
        mut mqtt,
        mut file_tunnel,
    } = printer.channels();
    let visit = async { tokio::join!(mqtt.poll_telemetry(), file_tunnel.media_ability()) };
    let (event, storages) = tokio::time::timeout(OVERLAP_DEADLINE, visit)
        .await
        .expect("the two connects must overlap: each mock waits for the other channel");

    assert!(
        matches!(event, Ok(TelemetryEvent::Report(..))),
        "expected the first report, got {event:?}"
    );
    let storages = storages.expect("media_ability");
    assert_eq!(storages, ["emmc", "udisk"]);
    assert!(UploadStorages::from_storage_list(None, &storages).internal);

    // The sessions the views opened stay on the client, and the report reached its cache.
    assert!(printer.is_mqtt_connected());
    assert!(printer.is_file_tunnel_connected());
    assert!(printer.print_status().is_some());

    broker.await.expect("broker panicked");
    tunnel.await.expect("tunnel server panicked");
}

/// `channels()` only borrows: an unused view never dials. The empty factories would fail any dial.
#[tokio::test]
async fn channels_opens_nothing() {
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        MockDataStreamFactory::empty(),
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());

    let Channels { mqtt, file_tunnel } = printer.channels();
    assert!(!file_tunnel.is_connected());
    drop((mqtt, file_tunnel));

    assert!(!printer.is_mqtt_connected());
    assert!(!printer.is_file_tunnel_connected());
}

/// The tunnel view keeps the gate: a chamber-image model's port 6000 is the camera server, so
/// the view refuses without dialing, like `PrinterClient::file_tunnel()`.
#[tokio::test]
async fn file_tunnel_view_refuses_a_chamber_image_model_without_dialing() {
    let mut printer = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S))
        .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    let result = printer.channels().file_tunnel.media_ability().await;
    assert!(
        matches!(result, Err(Error::ModelMismatch(_))),
        "expected ModelMismatch, got {result:?}"
    );
    assert!(!printer.is_file_tunnel_connected());
}
