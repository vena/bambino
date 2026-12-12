//! # `upload_file` and `download_file` keep the MQTT session alive (#716)
//!
//! A file call runs to completion on the task that would otherwise read MQTT, so it sends the
//! keep-alive and buffers inbound frames between chunks (`.claude/rules/transfer-keepalive.md`).
//! Every test here drives a transfer against a scripted broker and checks what the broker saw and
//! what `poll_raw()` returns afterwards.
//!
//! **What this cannot show:** whether a real broker keeps the session open, or that the drain
//! read doesn't slow a transfer on a real link. A mock reads the stream however it was written
//! (`.claude/rules/wire-framing-hardware-verification.md`); that is a hardware check.
//!
//! The clock is [`SteppedTimer`]: the keep-alive interval is 20 s, so the transfer's source or
//! sink advances it 25 s a chunk instead of the test waiting. Its `sleep` is a real sleep, which
//! the drain's 10 ms read deadline needs.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use bambino::client::{DummyTimer, FileKind, FolderEntry, ModelCheck, PrinterClient, StorageKind};
use bambino::error::Error;
use bambino::io::{TimerError, TimerProvider, TokioIo};
use bambino::models::PrinterModel;
use bambino::upload::UploadSource;

use crate::client_files_tunnel_test::{
    Step as TunnelStep, entry, requests, serve, upload_final_reply, upload_init_reply,
};
use crate::common::client::{SERIAL, spawn_broker, test_identity};
use crate::common::io::{DataContainer, DummyTlsConnector, MockDataStreamFactory};
use crate::common::mock_ftps::{self, Step};
use crate::common::mock_mqtt::{
    PACKET_TYPE_PINGREQ, PACKET_TYPE_PUBACK, PACKET_TYPE_PUBLISH, build_publish,
    handle_mqtt_handshake, read_packet, read_publish_payload,
};

/// How far the source or sink moves the clock per chunk, past the 20 s keep-alive interval.
const CLOCK_STEP_MS: u64 = 25_000;

/// The reports the broker publishes right after the connect-time pushall.
const TELEMETRY: [&[u8]; 3] = [
    br#"{"print":{"n":1}}"#,
    br#"{"print":{"n":2}}"#,
    br#"{"print":{"n":3}}"#,
];

/// A real-clock timer whose reading the test moves by hand, and whose `sleep` really sleeps.
#[derive(Clone)]
struct SteppedTimer(Arc<AtomicU64>);

impl SteppedTimer {
    fn new() -> (Self, Arc<AtomicU64>) {
        let clock = Arc::new(AtomicU64::new(0));
        (Self(clock.clone()), clock)
    }
}

impl TimerProvider for SteppedTimer {
    async fn sleep(&self, duration: Duration) -> Result<(), TimerError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn now_millis(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// An upload source that moves `clock` forward on every read, as a slow transfer would.
struct SteppedSource {
    data: Vec<u8>,
    clock: Arc<AtomicU64>,
}

impl UploadSource for SteppedSource {
    fn len(&self) -> u64 {
        self.data.len() as u64
    }

    async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
        self.clock.fetch_add(CLOCK_STEP_MS, Ordering::SeqCst);
        let rest = &self.data[offset as usize..];
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

/// What the scripted broker saw from the client after the handshake and the pushall.
struct BrokerLog {
    pings: usize,
    pubacks: usize,
}

/// The broker side of one MQTT session: handshake, the connect-time pushall, then `TELEMETRY`.
///
/// Counts what the client sends until it hangs up. Each PINGREQ is also announced on `ping_tx`
/// when it arrives, so a test can see it before it does anything else. With `hang_up`, returns
/// right after the pushall, which closes the session.
async fn observe(
    mut server: DuplexStream,
    ping_tx: mpsc::UnboundedSender<()>,
    hang_up: bool,
) -> BrokerLog {
    let mut log = BrokerLog {
        pings: 0,
        pubacks: 0,
    };
    handle_mqtt_handshake(&mut server).await;
    let pushall = read_publish_payload(&mut server).await;
    assert_eq!(pushall["pushing"]["command"], "pushall");
    if hang_up {
        return log;
    }
    let topic = bambino::mqtt::report_topic(SERIAL);
    for (id, report) in (100u16..).zip(TELEMETRY) {
        server
            .write_all(&build_publish(&topic, id, report))
            .await
            .expect("publish telemetry");
    }
    server.flush().await.expect("flush telemetry");
    while let Ok((header, _)) = read_packet(&mut server).await {
        match header >> 4 {
            PACKET_TYPE_PINGREQ => {
                log.pings += 1;
                let _ = ping_tx.send(());
                server
                    .write_all(&[0xD0, 0x00])
                    .await
                    .expect("write PINGRESP");
            }
            PACKET_TYPE_PUBACK => log.pubacks += 1,
            // The firmware-version request `connect_mqtt()` publishes after the pushall.
            PACKET_TYPE_PUBLISH => {}
            other => panic!("unexpected MQTT packet type {other} during a transfer"),
        }
    }
    log
}

/// The scripted MQTT side: its dial factory, the slot the factory dials from, and its observers.
struct MqttSide {
    factory: MockDataStreamFactory,
    slot: DataContainer,
    broker: JoinHandle<BrokerLog>,
    pings: mpsc::UnboundedReceiver<()>,
}

fn mqtt_side(hang_up: bool) -> MqttSide {
    let (ping_tx, pings) = mpsc::unbounded_channel();
    let (stream, broker) = spawn_broker(move |server| observe(server, ping_tx, hang_up));
    let (factory, slot) = MockDataStreamFactory::with_stream(stream);
    MqttSide {
        factory,
        slot,
        broker,
        pings,
    }
}

/// The FTPS side: the factory the client dials, and its slot for each session's control stream.
struct FtpsSide {
    factory: Option<MockDataStreamFactory>,
    slot: DataContainer,
}

impl FtpsSide {
    fn new() -> Self {
        let factory = MockDataStreamFactory::empty();
        let slot = factory.active_stream.clone();
        Self {
            factory: Some(factory),
            slot,
        }
    }

    fn factory(&mut self) -> MockDataStreamFactory {
        self.factory.take().expect("the factory is handed out once")
    }

    /// Queues one FTPS session running `steps`, for the client's next dial.
    async fn session(&self, steps: Vec<Step>) -> JoinHandle<()> {
        let (client_control, server_control) = tokio::io::duplex(8192);
        *self.slot.lock().await = Some(TokioIo::new(client_control));
        tokio::spawn(mock_ftps::run_script(
            server_control,
            self.slot.clone(),
            steps,
        ))
    }
}

/// Asserts the broker saw a PINGREQ already, before the test did anything with the session.
async fn assert_pinged(pings: &mut mpsc::UnboundedReceiver<()>) {
    tokio::time::timeout(Duration::from_secs(2), pings.recv())
        .await
        .expect("no PINGREQ reached the broker during the transfer")
        .expect("broker task ended");
}

#[tokio::test]
async fn test_ftps_upload_pings_and_buffers_telemetry_for_later_polls() {
    let (timer, clock) = SteppedTimer::new();
    let mut mqtt = mqtt_side(false);
    let mut ftps = FtpsSide::new();
    let mut client = PrinterClient::new(
        DummyTlsConnector,
        mqtt.factory,
        test_identity(PrinterModel::P1S),
    )
    .with_timer(timer)
    .with_ftps(DummyTlsConnector, ftps.factory(), DummyTimer);
    // Dials the session without `connect_mqtt()`, whose version request waits out its timeout.
    client.request_pushall().await.expect("mqtt");
    let data = vec![0x5a; 3 * 65536];
    let server = ftps
        .session(vec![
            Step::Stor("/job.3mf".into(), data.len()),
            Step::expect("SIZE /job.3mf", &format!("213 {}", data.len())),
            Step::expect("MDTM /job.3mf", "213 20230415101530"),
        ])
        .await;

    client
        .upload_file(
            StorageKind::External,
            "job.3mf",
            SteppedSource { data, clock },
            ModelCheck::Skip,
        )
        .await
        .expect("upload");
    server.await.expect("FTPS mock panicked");

    // Nothing else could have written the PINGREQ: the client has read no MQTT since connecting.
    assert_pinged(&mut mqtt.pings).await;
    for expected in TELEMETRY {
        let message = client.poll_raw().await.expect("buffered report");
        assert_eq!(message.payload, expected);
    }
    drop(client);
    let log = mqtt.broker.await.expect("broker task");
    assert!(log.pings >= 1);
    assert_eq!(log.pubacks, TELEMETRY.len(), "each QoS 1 report is acked");
}

#[tokio::test]
async fn test_ftps_download_pings_and_buffers_telemetry_for_later_polls() {
    let (timer, clock) = SteppedTimer::new();
    let mut mqtt = mqtt_side(false);
    let mut ftps = FtpsSide::new();
    let mut client = PrinterClient::new(
        DummyTlsConnector,
        mqtt.factory,
        test_identity(PrinterModel::P1S),
    )
    .with_timer(timer)
    .with_ftps(DummyTlsConnector, ftps.factory(), DummyTimer);
    // Dials the session without `connect_mqtt()`, whose version request waits out its timeout.
    client.request_pushall().await.expect("mqtt");
    let body = vec![7u8; 20_000];
    let server = ftps
        .session(vec![
            Step::List(
                "/".into(),
                b"-rw-r--r--    1 1000     1000        20000 Jun 17  2025 job.gcode.3mf\r\n"
                    .to_vec(),
            ),
            Step::Retr("/job.gcode.3mf".into(), body.clone()),
            Step::expect("SIZE /job.gcode.3mf", "213 20000"),
        ])
        .await;
    let listing = client.list_folder("/").await.expect("listing");
    let file = listing
        .entries
        .iter()
        .find_map(|entry| match entry {
            FolderEntry::File(file) => Some(file),
            _ => None,
        })
        .expect("one file");

    let mut got = Vec::new();
    let size = client
        .download_file(file, |chunk| {
            got.extend_from_slice(chunk);
            clock.fetch_add(CLOCK_STEP_MS, Ordering::SeqCst);
            Ok(())
        })
        .await
        .expect("download");
    server.await.expect("FTPS mock panicked");

    assert_eq!(size, 20_000);
    assert_eq!(got, body);
    assert_pinged(&mut mqtt.pings).await;
    for expected in TELEMETRY {
        let message = client.poll_raw().await.expect("buffered report");
        assert_eq!(message.payload, expected);
    }
}

#[tokio::test]
async fn test_upload_survives_an_mqtt_failure_and_the_next_command_redials() {
    let (timer, clock) = SteppedTimer::new();
    let mqtt = mqtt_side(true);
    let mut ftps = FtpsSide::new();
    let dialed = mqtt.factory.dialed.clone();
    let mut client = PrinterClient::new(
        DummyTlsConnector,
        mqtt.factory,
        test_identity(PrinterModel::P1S),
    )
    .with_timer(timer)
    .with_ftps(DummyTlsConnector, ftps.factory(), DummyTimer);
    // Dials the session without `connect_mqtt()`, whose version request waits out its timeout.
    client.request_pushall().await.expect("mqtt");
    // The broker has hung up: the first PINGREQ the transfer sends fails to write.
    mqtt.broker.await.expect("broker task");
    let data = vec![0x5a; 3 * 65536];
    let server = ftps
        .session(vec![
            Step::Stor("/job.3mf".into(), data.len()),
            Step::expect("SIZE /job.3mf", &format!("213 {}", data.len())),
            Step::expect("MDTM /job.3mf", "213 20230415101530"),
        ])
        .await;

    let uploaded = client
        .upload_file(
            StorageKind::External,
            "job.3mf",
            SteppedSource { data, clock },
            ModelCheck::Skip,
        )
        .await;
    server.await.expect("FTPS mock panicked");
    assert!(uploaded.is_ok(), "{uploaded:?}");

    // The next command dials a fresh session, because the failed write poisoned the old one.
    let (stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let pushall = read_publish_payload(&mut server).await;
        assert_eq!(pushall["pushing"]["command"], "pushall");
        read_publish_payload(&mut server).await
    });
    *mqtt.slot.lock().await = Some(stream);
    client.send_gcode("G28").await.expect("send_gcode");
    let command = broker.await.expect("second broker");
    assert_eq!(command["print"]["param"], "G28\n");
    assert_eq!(dialed.lock().await.len(), 2, "the session was redialed");
}

#[tokio::test]
async fn test_ftps_upload_without_an_mqtt_session_dials_none() {
    let (timer, clock) = SteppedTimer::new();
    let mqtt = MockDataStreamFactory::empty();
    let dialed = mqtt.dialed.clone();
    let mut ftps = FtpsSide::new();
    let mut client = PrinterClient::new(DummyTlsConnector, mqtt, test_identity(PrinterModel::P1S))
        .with_timer(timer)
        .with_ftps(DummyTlsConnector, ftps.factory(), DummyTimer);
    let data = vec![0x5a; 2 * 65536];
    let server = ftps
        .session(vec![
            Step::Stor("/job.3mf".into(), data.len()),
            Step::expect("SIZE /job.3mf", &format!("213 {}", data.len())),
            Step::expect("MDTM /job.3mf", "213 20230415101530"),
        ])
        .await;

    client
        .upload_file(
            StorageKind::External,
            "job.3mf",
            SteppedSource { data, clock },
            ModelCheck::Skip,
        )
        .await
        .expect("upload");
    server.await.expect("FTPS mock panicked");

    assert!(!client.is_mqtt_connected());
    assert!(
        dialed.lock().await.is_empty(),
        "the transfer must not dial MQTT"
    );
}

#[tokio::test]
async fn test_tunnel_upload_pings_and_buffers_telemetry_for_later_polls() {
    let (timer, clock) = SteppedTimer::new();
    let mut mqtt = mqtt_side(false);
    // 1 KiB chunks, so 3 KiB is three chunk requests: the first two are not answered.
    let (tunnel, tunnel_server) = serve(vec![
        upload_init_reply(),
        TunnelStep::silent(),
        TunnelStep::silent(),
        upload_final_reply(),
        TunnelStep::listing(&format!("[{}]", entry("job.3mf", "/h/job.3mf", 1, 3072))),
    ]);
    let mut client = PrinterClient::new(
        DummyTlsConnector,
        mqtt.factory,
        test_identity(PrinterModel::P2S),
    )
    .with_timer(timer)
    .with_file_tunnel(DummyTlsConnector, tunnel);
    // Dials the session without `connect_mqtt()`, whose version request waits out its timeout.
    client.request_pushall().await.expect("mqtt");

    client
        .upload_file(
            StorageKind::Internal,
            "job.3mf",
            SteppedSource {
                data: vec![1; 3072],
                clock,
            },
            ModelCheck::Skip,
        )
        .await
        .expect("internal upload");
    let seen = requests(tunnel_server).await;
    assert_eq!(seen[0]["cmdtype"], 5, "the init");

    assert_pinged(&mut mqtt.pings).await;
    for expected in TELEMETRY {
        let message = client.poll_raw().await.expect("buffered report");
        assert_eq!(message.payload, expected);
    }
}

#[tokio::test]
async fn test_tunnel_download_pings_and_buffers_telemetry_for_later_polls() {
    let (timer, clock) = SteppedTimer::new();
    let mut mqtt = mqtt_side(false);
    let data = vec![9u8; 5000];
    let (tunnel, tunnel_server) = serve(vec![
        TunnelStep::listing(&format!(
            "[{}]",
            entry(
                "a.3mf",
                "/media/usb0/a.3mf",
                1_700_000_000,
                data.len() as u64
            )
        )),
        TunnelStep::unavailable(),
        TunnelStep::download(&data, 1000),
    ]);
    let mut client = PrinterClient::new(
        DummyTlsConnector,
        mqtt.factory,
        test_identity(PrinterModel::P2S),
    )
    .with_timer(timer)
    .with_file_tunnel(DummyTlsConnector, tunnel);
    // Dials the session without `connect_mqtt()`, whose version request waits out its timeout.
    client.request_pushall().await.expect("mqtt");
    let files = client
        .tunnel_list_files(FileKind::Model, StorageKind::External)
        .await
        .expect("listing");
    let file = files.first().expect("one file");
    // Internal storage's `17` is the script's second reply.
    assert!(
        client
            .tunnel_list_files(FileKind::Model, StorageKind::Internal)
            .await
            .is_err()
    );

    let mut got = Vec::new();
    let size = client
        .download_file(file, |chunk| {
            got.extend_from_slice(chunk);
            clock.fetch_add(CLOCK_STEP_MS, Ordering::SeqCst);
            Ok(())
        })
        .await
        .expect("tunnel download");
    requests(tunnel_server).await;

    assert_eq!(size, 5000);
    assert_eq!(got, data);
    assert_pinged(&mut mqtt.pings).await;
    for expected in TELEMETRY {
        let message = client.poll_raw().await.expect("buffered report");
        assert_eq!(message.payload, expected);
    }
}
