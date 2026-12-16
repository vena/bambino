//! # `PrinterClient::channels()`
//!
//! The views borrow disjoint parts of one client, so their channels can work at the same time.
//! These tests prove the overlap rather than the speed: each mock answers only once the other
//! channel has started, so a client that ran the two connects one after the other would never
//! finish.

use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use bambino::client::{
    Channels, DummyFactory, DummyTls, PrinterClient, TelemetryEvent, UploadStorages,
};
use bambino::error::Error;
use bambino::io::TokioIo;
use bambino::models::PrinterModel;
use bambino::upload::UploadSource;

use crate::common::client::{SERIAL, spawn_broker, test_identity};
use crate::common::io::{
    CloseCountingTlsConnector, DataContainer, DummyTlsConnector, MockDataStreamFactory,
};
use crate::common::mock_ftps::{self, Step};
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
        ..
    } = printer.channels();
    let storages = async { file_tunnel.file_tunnel().await?.media_ability().await };
    let visit = async { tokio::join!(mqtt.poll_telemetry(), storages) };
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
    assert!(printer.telemetry().print_status().is_some());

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
    .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty())
    .with_ftps(DummyTlsConnector, MockDataStreamFactory::empty());

    let Channels {
        file_tunnel, ftps, ..
    } = printer.channels();
    assert!(!file_tunnel.is_connected());
    assert!(!ftps.is_connected());

    assert!(!printer.is_mqtt_connected());
    assert!(!printer.is_file_tunnel_connected());
    assert!(!printer.is_ftps_connected());
}

/// The tunnel view keeps the gate: a chamber-image model's port 6000 is the camera server, so
/// the view refuses without dialing, like `PrinterClient::file_tunnel()`.
#[tokio::test]
async fn file_tunnel_view_refuses_a_chamber_image_model_without_dialing() {
    let mut printer = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S))
        .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    let result = printer
        .channels()
        .file_tunnel
        .file_tunnel()
        .await
        .map(|_| ());
    assert!(
        matches!(result, Err(Error::ModelMismatch(_))),
        "expected ModelMismatch, got {result:?}"
    );
    assert!(!printer.is_file_tunnel_connected());
}

/// Queues one scripted FTPS session in a fresh factory, for the client's first dial.
async fn ftps_session(steps: Vec<Step>) -> (MockDataStreamFactory, DataContainer, JoinHandle<()>) {
    let factory = MockDataStreamFactory::empty();
    let slot = factory.active_stream.clone();
    let (client_control, server_control) = tokio::io::duplex(8192);
    *slot.lock().await = Some(TokioIo::new(client_control));
    let server = tokio::spawn(mock_ftps::run_script(server_control, slot.clone(), steps));
    (factory, slot, server)
}

#[tokio::test]
async fn mqtt_and_ftps_work_at_once_on_one_client() {
    let (ftps_up, ftps_up_rx) = oneshot::channel::<()>();
    let (report_sent, report_sent_rx) = oneshot::channel::<()>();

    // The broker accepts the MQTT CONNECT only after the FTPS session has logged in.
    let (mqtt_stream, broker) = spawn_broker(move |mut server| async move {
        ftps_up_rx.await.expect("FTPS never connected");
        handle_mqtt_handshake(&mut server).await;
        let pushall = read_publish_payload(&mut server).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        ReportPublisher::new(SERIAL)
            .publish(
                &mut server,
                br#"{"print":{"command":"push_status","gcode_state":"IDLE"}}"#,
            )
            .await;
        report_sent.send(()).unwrap();
    });

    // The FTPS server answers its first command only after the report went out.
    let (ftps_factory, _, ftps_server) = ftps_session(vec![
        Step::Notify(ftps_up),
        Step::WaitFor(report_sent_rx),
        Step::expect("SIZE /job.3mf", "213 5"),
    ])
    .await;

    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P1S),
    )
    .with_ftps(DummyTlsConnector, ftps_factory);

    let Channels {
        mut mqtt, mut ftps, ..
    } = printer.channels();
    let size = async { ftps.ftps().await?.get_file_size("/job.3mf").await };
    let visit = async { tokio::join!(mqtt.poll_telemetry(), size) };
    let (event, size) = tokio::time::timeout(OVERLAP_DEADLINE, visit)
        .await
        .expect("MQTT and FTPS must overlap: each mock waits for the other channel");

    assert!(
        matches!(event, Ok(TelemetryEvent::Report(..))),
        "expected the first report, got {event:?}"
    );
    assert_eq!(size.expect("SIZE"), 5);
    assert!(printer.is_mqtt_connected());
    assert!(printer.is_ftps_connected());

    broker.await.expect("broker panicked");
    ftps_server.await.expect("FTPS mock panicked");
}

/// An upload source that announces its first read, then waits for the test before handing out data.
struct GatedSource {
    data: Vec<u8>,
    started: Option<oneshot::Sender<()>>,
    release: Option<oneshot::Receiver<()>>,
}

impl UploadSource for GatedSource {
    fn len(&self) -> u64 {
        self.data.len() as u64
    }

    async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
        if let Some(started) = self.started.take() {
            started.send(()).unwrap();
        }
        if let Some(release) = self.release.take() {
            release.await.expect("the broker never saw the stop");
        }
        let rest = &self.data[offset as usize..];
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

/// A stop goes out through the MQTT view while an upload on the FTPS view is mid-transfer.
#[tokio::test]
async fn stop_print_is_published_while_an_ftps_upload_runs() {
    let (upload_started, upload_started_rx) = oneshot::channel::<()>();
    let (stop_seen, stop_seen_rx) = oneshot::channel::<()>();

    let (mqtt_stream, broker) = spawn_broker(move |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let pushall = read_publish_payload(&mut server).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        let stop = read_publish_payload(&mut server).await;
        assert_eq!(stop["print"]["command"], "stop");
        stop_seen.send(()).unwrap();
    });

    let data = vec![0x5a; 1024];
    let (ftps_factory, _, ftps_server) = ftps_session(vec![
        Step::Stor("/job.3mf".into(), data.len()),
        Step::expect("SIZE /job.3mf", &format!("213 {}", data.len())),
    ])
    .await;

    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P1S),
    )
    .with_ftps(DummyTlsConnector, ftps_factory);

    let Channels {
        mut mqtt, mut ftps, ..
    } = printer.channels();
    // The source holds the upload open until the broker has the stop.
    let source = GatedSource {
        data,
        started: Some(upload_started),
        release: Some(stop_seen_rx),
    };
    let upload = async { ftps.ftps().await?.upload_from("/job.3mf", source).await };
    let stop = async {
        upload_started_rx.await.expect("the upload never started");
        mqtt.stop_print().await
    };
    let (uploaded, stopped) =
        tokio::time::timeout(OVERLAP_DEADLINE, async { tokio::join!(upload, stop) })
            .await
            .expect("the stop must go out while the upload is in progress");

    uploaded.expect("upload");
    stopped.expect("stop_print");
    broker.await.expect("broker panicked");
    ftps_server.await.expect("FTPS mock panicked");
}

/// The view's disconnect closes the session through the FTPS connector, which stays in place, so a later `ftps()` redials.
#[tokio::test]
async fn ftps_view_disconnect_closes_and_keeps_the_connector() {
    let (tls, closes) = CloseCountingTlsConnector::new();
    let (client_control, server_control) = tokio::io::duplex(8192);
    let (factory, slot) = MockDataStreamFactory::with_stream(TokioIo::new(client_control));
    let first = tokio::spawn(mock_ftps::run_mock_server_disconnect(server_control));

    let mut printer = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S))
        .with_ftps(tls, factory);

    let mut ftps = printer.channels().ftps;
    ftps.connect().await.expect("first connect");
    assert!(ftps.is_connected());
    ftps.disconnect().await;
    assert!(!ftps.is_connected());
    first.await.expect("first FTPS mock panicked");
    assert_eq!(
        closes.load(Ordering::SeqCst),
        1,
        "the disconnect closes TLS"
    );

    let (fresh_control, fresh_server_control) = tokio::io::duplex(8192);
    *slot.lock().await = Some(TokioIo::new(fresh_control));
    let second = tokio::spawn(mock_ftps::run_mock_server_disconnect(fresh_server_control));
    printer.ftps().await.expect("the connector is still there");
    assert!(printer.is_ftps_connected());
    printer.disconnect_ftps().await;
    second.await.expect("second FTPS mock panicked");
    assert_eq!(closes.load(Ordering::SeqCst), 2);
}
