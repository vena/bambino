//! # Port-6000 File Tunnel Through `PrinterClient`
//!
//! Exercises `PrinterClient::file_tunnel()` against a scripted tunnel server on an in-memory
//! duplex: the capability gate, lazy connect through `.with_file_tunnel()`, teardown, and
//! operations dropped part-way. The frame-level protocol is unit-tested in `src/file_tunnel/`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

use bambino::client::{DummyFactory, DummyTls, PrinterClient};
use bambino::error::Error;
use bambino::file_tunnel::{FileKind, FileTunnel, TunnelFile, UploadTestOptions, UploadTrace};
use bambino::io::{AsyncIo, RawStreamFactory, SocketError, TimerProvider, TokioIo};
use bambino::models::PrinterModel;
use bambino::upload::UploadSource;

use crate::client_negative_test::{assert_nothing_published, publish_ready_report};
use crate::common::client::{ACCESS_CODE, SERIAL, spawn_broker, test_identity};
use crate::common::io::{
    CloseCountingTlsConnector, DummyTlsConnector, MockDataStreamFactory, Yielding,
};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};
use crate::ftps_test::poll_then_drop;

pub(crate) const MAGIC_LOGIN: u32 = 0x0101_013F;
pub(crate) const MAGIC_LOGIN_ACK: u32 = 0x0001_013F;
pub(crate) const MAGIC_CTRL: u32 = 0x0102_013F;
pub(crate) const MAGIC_CTRL_REPLY: u32 = 0x0002_013F;

pub(crate) async fn read_frame(server: &mut DuplexStream) -> (u32, Vec<u8>) {
    let mut header = [0u8; 16];
    server.read_exact(&mut header).await.unwrap();
    let len = u32::from_le_bytes(header[0..4].try_into().unwrap()) as usize;
    let magic = u32::from_le_bytes(header[4..8].try_into().unwrap());
    let mut payload = vec![0u8; len];
    server.read_exact(&mut payload).await.unwrap();
    (magic, payload)
}

pub(crate) async fn write_frame(server: &mut DuplexStream, magic: u32, payload: &[u8]) {
    let mut header = [0u8; 16];
    header[0..4].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    header[4..8].copy_from_slice(&magic.to_le_bytes());
    server.write_all(&header).await.unwrap();
    server.write_all(payload).await.unwrap();
}

/// Accepts the login and setup, answers one `REQUEST_MEDIA_ABILITY`, and returns what the client sent.
async fn run_mock_tunnel(mut server: DuplexStream) -> (Vec<u8>, String) {
    let (magic, login) = read_frame(&mut server).await;
    assert_eq!(magic, MAGIC_LOGIN);
    write_frame(&mut server, MAGIC_LOGIN_ACK, &[0, 0, 0, 0]).await;

    let (magic, setup) = read_frame(&mut server).await;
    assert_eq!(magic, MAGIC_CTRL);
    assert!(
        String::from_utf8(setup)
            .unwrap()
            .contains(r#""mtype":12291"#)
    );
    write_frame(
        &mut server,
        MAGIC_CTRL_REPLY,
        br#"{"mtype":12291,"sequence":0,"result":0,"reply":{}}"#,
    )
    .await;

    let (magic, request) = read_frame(&mut server).await;
    assert_eq!(magic, MAGIC_CTRL);
    write_frame(
        &mut server,
        MAGIC_CTRL_REPLY,
        br#"{"cmdtype":7,"mtype":12289,"reply":{"storage":["emmc","udisk"]},"result":0,"sequence":1}"#,
    )
    .await;
    (login, String::from_utf8(request).unwrap())
}

/// A chamber-image printer's port 6000 is the camera server, which holds a tunnel login for 60 s.
/// The gate must refuse before dialing: the empty factory would turn a dial into `Network`.
#[tokio::test]
async fn chamber_image_model_is_refused_without_dialing() {
    let mut printer = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S))
        .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    let result = printer.file_tunnel().await.map(|_| ());
    assert!(
        matches!(result, Err(Error::ModelMismatch(_))),
        "expected ModelMismatch, got {result:?}"
    );
    assert!(!printer.is_file_tunnel_connected());
}

#[tokio::test]
async fn unconfigured_tunnel_reports_not_configured() {
    let mut printer = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S));
    let result = printer.file_tunnel().await.map(|_| ());
    assert!(
        matches!(result, Err(Error::NotConfigured(_))),
        "expected NotConfigured, got {result:?}"
    );
}

#[tokio::test]
async fn tunnel_connects_lazily_answers_and_closes_on_disconnect() {
    let (stream, server) = spawn_broker(run_mock_tunnel);
    let (factory, _) = MockDataStreamFactory::with_stream(stream);
    let (tls, closes) = CloseCountingTlsConnector::new();
    let mut printer = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S))
        .with_file_tunnel(tls, factory);

    assert!(!printer.is_file_tunnel_connected());
    let storages = printer
        .file_tunnel()
        .await
        .expect("file_tunnel should dial, log in and set up")
        .media_ability()
        .await
        .expect("media_ability should succeed");
    assert_eq!(storages, ["emmc", "udisk"]);
    assert!(printer.is_file_tunnel_connected());

    let (login, request) = server.await.expect("mock tunnel server panicked");
    assert_eq!(&login[..8], b"bblp\0\0\0\0");
    assert_eq!(&login[8..], ACCESS_CODE.as_bytes());
    assert_eq!(
        request,
        r#"{"mtype":12289,"cmdtype":7,"sequence":1,"req":{"peer":"studio","api_version":2}}"#
    );

    printer.disconnect_file_tunnel().await;
    assert_eq!(closes.load(Ordering::SeqCst), 1);
    assert!(!printer.is_file_tunnel_connected());
}

/// Accepts the login and setup on a fresh tunnel session.
pub(crate) async fn accept_session(server: &mut DuplexStream) {
    let (magic, _) = read_frame(server).await;
    assert_eq!(magic, MAGIC_LOGIN);
    write_frame(server, MAGIC_LOGIN_ACK, &[0, 0, 0, 0]).await;
    let (magic, _) = read_frame(server).await;
    assert_eq!(magic, MAGIC_CTRL);
    write_frame(
        server,
        MAGIC_CTRL_REPLY,
        br#"{"mtype":12291,"sequence":0,"result":0,"reply":{}}"#,
    )
    .await;
}

/// The bytes the mock tunnel serves for a running-job member.
fn member_bytes(member: &str) -> Vec<u8> {
    format!("image:{member}").into_bytes()
}

/// Serves three `mem:/16` `get_project_file` reads, as Studio's printer does, and returns the members asked for.
async fn run_mock_tunnel_job_members(mut server: DuplexStream) -> Vec<String> {
    accept_session(&mut server).await;
    let mut members = Vec::new();
    for _ in 0..3 {
        let (magic, payload) = read_frame(&mut server).await;
        assert_eq!(magic, MAGIC_CTRL);
        let split = payload.windows(2).position(|w| w == b"\n\n").unwrap();
        let req: serde_json::Value = serde_json::from_slice(&payload[..split]).unwrap();
        let param: serde_json::Value = serde_json::from_slice(&payload[split + 2..]).unwrap();
        assert_eq!(req["req"]["path"], "mem:/16");
        assert_eq!(param["command"], "get_project_file");
        let seq = req["sequence"].as_u64().unwrap();
        let member = param["file_rel_path"].as_str().unwrap().to_owned();

        let mut status = format!(
            r#"{{"cmdtype":4,"result":1,"sequence":{seq},"reply":{{"mem_dl_param_size":12}}}}"#
        )
        .into_bytes();
        status.extend_from_slice(b"\n\n{\"result\":0}");
        write_frame(&mut server, MAGIC_CTRL_REPLY, &status).await;

        let data = member_bytes(&member);
        let mut last = format!(
            r#"{{"cmdtype":4,"result":0,"sequence":{seq},"reply":{{"offset":0,"total":{n},"size":{n},"file_md5":"{md5:x}"}}}}"#,
            n = data.len(),
            md5 = md5::compute(&data),
        )
        .into_bytes();
        last.extend_from_slice(b"\n\n");
        last.extend_from_slice(&data);
        write_frame(&mut server, MAGIC_CTRL_REPLY, &last).await;
        members.push(member);
    }
    members
}

/// A broker that completes the handshake, takes the connect-time pushall, then reports plate 2 running.
async fn run_broker_reporting_plate_2(mut server: DuplexStream) -> DuplexStream {
    handle_mqtt_handshake(&mut server).await;
    let _pushall = read_publish_payload(&mut server).await;
    ReportPublisher::new(SERIAL)
        .publish(
            &mut server,
            br#"{"print":{"command":"push_status","gcode_state":"RUNNING","gcode_file":"job.gcode.3mf","plate_idx":2,"sequence_id":"1"}}"#,
        )
        .await;
    server
}

#[tokio::test]
async fn running_job_images_come_through_the_tunnel_by_name() {
    let (mqtt_stream, _broker) = spawn_broker(run_broker_reporting_plate_2);
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let (tunnel_stream, tunnel) = spawn_broker(run_mock_tunnel_job_members);
    let (tunnel_factory, _) = MockDataStreamFactory::with_stream(tunnel_stream);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, tunnel_factory);
    printer.poll_telemetry().await.expect("plate_idx report");

    let mut buf = [0u8; 256];
    let images = printer
        .read_running_job_images(&mut buf)
        .await
        .expect("tunnel route");
    assert_eq!(images.plate.map(|p| p.plate), Some(2));
    assert_eq!(
        images.plate_image,
        Some(member_bytes("Metadata/plate_2.png").as_slice())
    );
    assert_eq!(
        images.small_image,
        Some(member_bytes("Metadata/plate_2_small.png").as_slice())
    );
    assert_eq!(images.file, None, "the tunnel route never learns the file");
    assert_eq!(
        images.pick_image,
        Some(member_bytes("Metadata/pick_2.png").as_slice())
    );
    assert!(
        !printer.is_file_tunnel_connected(),
        "the routed read disconnects the tunnel when done"
    );
    assert_eq!(
        tunnel.await.expect("mock tunnel panicked"),
        [
            "Metadata/plate_2.png",
            "Metadata/plate_2_small.png",
            "Metadata/pick_2.png"
        ]
    );
}

/// A tunnel that can't be reached sends the read to the FTPS route, which here is unconfigured.
#[tokio::test]
async fn running_job_images_fall_back_to_ftps_when_the_tunnel_fails() {
    let (mqtt_stream, _broker) = spawn_broker(run_broker_reporting_plate_2);
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    printer.poll_telemetry().await.expect("plate_idx report");

    let mut buf = [0u8; 256];
    let result = printer.read_running_job_images(&mut buf).await.map(|_| ());
    assert!(
        matches!(result, Err(Error::NotConfigured(_))),
        "expected the FTPS route's NotConfigured after the tunnel dial failed, got {result:?}"
    );
}

/// A failed dial must leave the port-6000 config in place, so the next call retries the dial
/// rather than reporting "not configured".
#[tokio::test]
async fn failed_dial_keeps_the_config_for_a_retry() {
    let mut printer = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S))
        .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    for attempt in 1..=2 {
        let result = printer.file_tunnel().await.map(|_| ());
        assert!(
            matches!(result, Err(Error::Network(_))),
            "attempt {attempt}: expected the dial failure, got {result:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// `start_print` looks up the model of an on-printer file through the tunnel.
// **Synthetic frames:** no capture shows a printer's `LIST_INFO`/`SUB_FILE` reply for this
// read, so these test bambino's side only (#637).
// ---------------------------------------------------------------------------

use bambino::mqtt::PrintJobConfig;

fn slice_info(printer_model_id: &str) -> Vec<u8> {
    format!(
        "<config>\n  <plate>\n    <metadata key=\"index\" value=\"1\"/>\n    \
         <metadata key=\"printer_model_id\" value=\"{printer_model_id}\"/>\n  </plate>\n</config>\n"
    )
    .into_bytes()
}

fn unsupplied_job() -> PrintJobConfig {
    PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode").external_spool()
}

/// A lazy MQTT dial whose broker handshakes, takes the connect-time pushall and publishes the ready report.
///
/// `start_print` refuses a job it can't check against telemetry, so every test below that gets as
/// far as the model lookup polls this report first. The broker returns its stream.
fn ready_mqtt() -> (MockDataStreamFactory, tokio::task::JoinHandle<DuplexStream>) {
    let (stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let _pushall = read_publish_payload(&mut server).await;
        publish_ready_report(&mut server, SERIAL).await;
        server
    });
    let (factory, _) = MockDataStreamFactory::with_stream(stream);
    (factory, broker)
}

/// What the mock tunnel answers `SUB_FILE` with.
#[derive(Clone)]
enum Member {
    /// The tunnel isn't asked for a member: the lookup stops at the listing.
    NotAsked,
    Missing,
    Bytes(Vec<u8>),
}

/// Serves one `LIST_INFO` with `file_lists`, then (if asked) one `SUB_FILE`; returns the requests it saw.
async fn run_mock_listing_tunnel(
    mut server: DuplexStream,
    file_lists: String,
    member: Member,
) -> Vec<String> {
    accept_session(&mut server).await;
    let mut seen = Vec::new();
    let (magic, list) = read_frame(&mut server).await;
    assert_eq!(magic, MAGIC_CTRL);
    seen.push(String::from_utf8(list).unwrap());
    let body =
        format!(r#"{{"cmdtype":1,"result":0,"sequence":1,"reply":{{"file_lists":{file_lists}}}}}"#);
    write_frame(&mut server, MAGIC_CTRL_REPLY, body.as_bytes()).await;
    if matches!(member, Member::NotAsked) {
        return seen;
    }
    let (magic, sub) = read_frame(&mut server).await;
    assert_eq!(magic, MAGIC_CTRL);
    seen.push(String::from_utf8(sub).unwrap());
    let data = match member {
        Member::Bytes(data) => data,
        _ => Vec::new(),
    };
    let mut reply = format!(
        r#"{{"cmdtype":2,"result":0,"sequence":2,"reply":{{"path":"/m/job.3mf#Metadata/slice_info.config","size":{}}}}}"#,
        data.len()
    )
    .into_bytes();
    reply.extend_from_slice(b"\n\n");
    reply.extend_from_slice(&data);
    write_frame(&mut server, MAGIC_CTRL_REPLY, &reply).await;
    seen
}

const ONE_MODEL: &str = r#"[{"name":"job.3mf","path":"/m/job.3mf","time":1,"size":10}]"#;

/// A P2S whose tunnel serves `file_lists` and `member`, and whose broker publishes only the ready report: a start that got past the check would publish, which the test checks it didn't.
async fn start_print_refused_by_lookup(file_lists: &str, member: Member) -> (String, Vec<String>) {
    let (tunnel_stream, tunnel) = spawn_broker({
        let file_lists = file_lists.to_owned();
        move |server| run_mock_listing_tunnel(server, file_lists, member)
    });
    let (tunnel_factory, _) = MockDataStreamFactory::with_stream(tunnel_stream);
    let (mqtt_factory, broker) = ready_mqtt();
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, tunnel_factory);
    printer.poll_telemetry().await.expect("ready report");
    let result = printer.start_print(&unsupplied_job()).await;
    let Err(Error::ModelMismatch(message)) = result else {
        panic!("expected ModelMismatch, got {result:?}");
    };
    assert!(message.contains("model_unchecked"), "{message}");
    assert!(
        !printer.is_file_tunnel_connected(),
        "the lookup disconnects"
    );
    assert_nothing_published(&mut broker.await.expect("broker")).await;
    (message.to_string(), tunnel.await.expect("mock tunnel"))
}

#[tokio::test]
async fn start_print_without_a_tunnel_does_not_dial_the_tunnel() {
    // A P1S reads the card file over FTPS (#717; `client_slice_info_test`). With no FTPS
    // session to dial, that read fails, and the refusal still names both ways forward.
    let (mqtt_factory, _broker) = ready_mqtt();
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P1S),
    )
    .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    printer.poll_telemetry().await.expect("ready report");
    let result = printer.start_print(&unsupplied_job()).await;
    assert!(
        matches!(&result, Err(Error::ModelMismatch(m)) if m.contains("FTPS") && m.contains("model_unchecked")),
        "{result:?}"
    );
}

#[tokio::test]
async fn start_print_publishes_when_the_listed_file_names_an_accepted_model() {
    let (mqtt_stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let _pushall = read_publish_payload(&mut server).await;
        publish_ready_report(&mut server, SERIAL).await;
        read_publish_payload(&mut server).await
    });
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let (tunnel_stream, tunnel) = spawn_broker(|server| {
        run_mock_listing_tunnel(
            server,
            ONE_MODEL.to_owned(),
            Member::Bytes(slice_info("N7")),
        )
    });
    let (tunnel_factory, _) = MockDataStreamFactory::with_stream(tunnel_stream);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, tunnel_factory);
    printer.poll_telemetry().await.expect("ready report");

    printer
        .start_print(&unsupplied_job())
        .await
        .expect("start_print");

    let json = broker.await.expect("broker");
    assert_eq!(json["print"]["command"], "project_file");
    let seen = tunnel.await.expect("mock tunnel");
    // The card is listed with no storage label, and the member is addressed by the listed path.
    assert_eq!(
        seen[0],
        r#"{"mtype":12289,"cmdtype":1,"sequence":1,"req":{"type":"model","api_version":2,"notify":"DETAIL"}}"#
    );
    assert_eq!(
        seen[1],
        r##"{"mtype":12289,"cmdtype":2,"sequence":2,"req":{"paths":["/m/job.3mf#Metadata/slice_info.config"]}}"##
    );
    assert!(!printer.is_file_tunnel_connected());
}

#[tokio::test]
async fn start_print_refuses_when_the_member_names_another_model() {
    // N2S is the A1 file of #657.
    let (message, _) =
        start_print_refused_by_lookup(ONE_MODEL, Member::Bytes(slice_info("N2S"))).await;
    assert!(message.contains("N2S"), "{message}");
}

#[tokio::test]
async fn start_print_refuses_when_the_file_is_not_listed() {
    let (message, seen) = start_print_refused_by_lookup(
        r#"[{"name":"other.3mf","path":"/m/other.3mf","time":1,"size":10}]"#,
        Member::NotAsked,
    )
    .await;
    assert!(
        message.contains("not in the printer's model listing"),
        "{message}"
    );
    assert_eq!(seen.len(), 1, "no member is requested");
}

#[tokio::test]
async fn start_print_refuses_when_the_name_is_listed_twice() {
    let (message, _) = start_print_refused_by_lookup(
        r#"[{"name":"job.3mf","path":"/a/job.3mf","time":1,"size":10},{"name":"job.3mf","path":"/b/job.3mf","time":1,"size":10}]"#,
        Member::NotAsked,
    )
    .await;
    assert!(
        message.contains("ambiguous") && message.contains("sliced_for"),
        "{message}"
    );
}

#[tokio::test]
async fn start_print_refuses_when_the_member_is_missing() {
    let (message, _) = start_print_refused_by_lookup(ONE_MODEL, Member::Missing).await;
    assert!(
        message.contains("no Metadata/slice_info.config"),
        "{message}"
    );
}

#[tokio::test]
async fn start_print_refuses_when_the_tunnel_handshake_fails() {
    let (mqtt_factory, _broker) = ready_mqtt();
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    printer.poll_telemetry().await.expect("ready report");
    let result = printer.start_print(&unsupplied_job()).await;
    assert!(
        matches!(&result, Err(Error::ModelMismatch(m)) if m.contains("connection failed") && m.contains("model_unchecked")),
        "{result:?}"
    );
}

/// A broker that completes the handshake, takes the connect-time pushall, then reports `fun2`.
async fn run_broker_reporting_fun2(mut server: DuplexStream, fun2: &'static str) -> DuplexStream {
    handle_mqtt_handshake(&mut server).await;
    let _pushall = read_publish_payload(&mut server).await;
    let report = format!(
        r#"{{"print":{{"command":"push_status","fun2":"{fun2}","sequence_id":"1","ams":{{"ams":[]}},"vt_tray":{{"id":"254"}}}}}}"#
    );
    ReportPublisher::new(SERIAL)
        .publish(&mut server, report.as_bytes())
        .await;
    server
}

/// **Synthetic report:** `fun2` `"0"` clears bit 17; the tunnel factory is empty, so any dial
/// would fail with "the connection failed" rather than the bit-17 message.
#[tokio::test]
async fn start_print_from_internal_storage_refuses_early_when_bit_17_is_reported_clear() {
    let (mqtt_stream, _broker) = spawn_broker(|s| run_broker_reporting_fun2(s, "0"));
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    printer.poll_telemetry().await.expect("fun2 report");

    let result = printer
        .start_print(&unsupplied_job().from_internal_storage())
        .await;
    assert!(
        matches!(&result, Err(Error::ModelMismatch(m)) if m.contains("fun2 bit 17") && m.contains("model_unchecked") && !m.contains("connection failed")),
        "{result:?}"
    );
}

/// With bit 17 set the lookup proceeds, so the empty factory's dial failure is what surfaces.
#[tokio::test]
async fn start_print_from_internal_storage_tries_the_tunnel_when_bit_17_is_set() {
    let (mqtt_stream, _broker) = spawn_broker(|s| run_broker_reporting_fun2(s, "20000"));
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, MockDataStreamFactory::empty());
    printer.poll_telemetry().await.expect("fun2 report");

    let result = printer
        .start_print(&unsupplied_job().from_internal_storage())
        .await;
    assert!(
        matches!(&result, Err(Error::ModelMismatch(m)) if m.contains("connection failed")),
        "{result:?}"
    );
}

/// The listed file every operation in [`OPS`] works on.
fn listed_file() -> TunnelFile {
    TunnelFile {
        name: "job.3mf".into(),
        path: Some("/userdata/model/job.3mf".into()),
        time: 0,
        size: FILE_BYTES.len() as u64,
        storage: None,
    }
}

/// What [`serve_any_order`] serves for a download, in three fragments.
const FILE_BYTES: &[u8] = b"0123456789abcdefghijKLMNOPQRST";

/// Builds one reply frame of `cmdtype`/`seq` from `rest` (its `"result"` and `"reply"`) and `binary`.
fn reply_frame(cmdtype: u64, seq: u64, rest: &str, binary: &[u8]) -> Vec<u8> {
    let mut payload = format!(r#"{{"cmdtype":{cmdtype},"sequence":{seq},{rest}}}"#).into_bytes();
    payload.extend_from_slice(b"\n\n");
    payload.extend_from_slice(binary);
    payload
}

/// The reply frames [`serve_any_order`] answers `req` with.
fn replies_to(req: &serde_json::Value) -> Vec<Vec<u8>> {
    let seq = req["sequence"].as_u64().unwrap();
    let cmdtype = req["cmdtype"].as_u64().unwrap();
    let frame = |rest: &str, binary: &[u8]| reply_frame(cmdtype, seq, rest, binary);
    match cmdtype {
        1 => vec![frame(
            r#""result":0,"reply":{"file_lists":[{"name":"job.3mf","path":"/m/job.3mf","size":30}]}"#,
            b"",
        )],
        2 => vec![
            frame(r#""result":1,"reply":{"size":3,"continue":true}"#, b"abc"),
            frame(r#""result":0,"reply":{"size":2}"#, b"de"),
        ],
        4 => {
            let mut frames = Vec::new();
            if req["req"]["path"] == "mem:/16" {
                frames.push(frame(
                    r#""result":1,"reply":{"mem_dl_param_size":12}"#,
                    br#"{"result":0}"#,
                ));
            }
            let total = FILE_BYTES.len();
            for (i, chunk) in FILE_BYTES.chunks(10).enumerate() {
                let offset = i * 10;
                let rest = format!(
                    r#""result":{},"reply":{{"offset":{offset},"total":{total},"size":{},"file_md5":"{:x}"}}"#,
                    u8::from(offset + chunk.len() < total),
                    chunk.len(),
                    md5::compute(FILE_BYTES),
                );
                frames.push(frame(&rest, chunk));
            }
            frames
        }
        // An upload's init: over an existing file, resuming 1 KiB in.
        5 if req["req"]["total"].is_u64() => vec![frame(
            r#""result":19,"reply":{"chunk_size":1,"offset":1024}"#,
            b"",
        )],
        // A chunk: only the last one is answered.
        5 if req["req"]["file_md5"].is_null() => vec![],
        7 => vec![frame(r#""result":0,"reply":{"storage":["emmc"]}"#, b"")],
        3 | 5 | 4096 => vec![frame(r#""result":0"#, b"")],
        other => panic!("unexpected cmdtype {other}"),
    }
}

/// Accepts a session and answers any request in any order, each successfully, until the client hangs up.
///
/// A multi-frame reply goes out whole even if it is cancelled, as when its frames were already in
/// flight.
async fn serve_any_order(mut server: DuplexStream) {
    accept_session(&mut server).await;
    let mut header = [0u8; 16];
    // The client drops its end in the middle of anything, so a failed read or write is the end.
    while server.read_exact(&mut header).await.is_ok() {
        let len = u32::from_le_bytes(header[0..4].try_into().unwrap()) as usize;
        let mut payload = vec![0u8; len];
        if server.read_exact(&mut payload).await.is_err() {
            return;
        }
        let json = payload.windows(2).position(|w| w == b"\n\n");
        let req = serde_json::from_slice(&payload[..json.unwrap_or(len)]).expect("a request");
        for reply in replies_to(&req) {
            let mut frame = (reply.len() as u32).to_le_bytes().to_vec();
            frame.extend_from_slice(&MAGIC_CTRL_REPLY.to_le_bytes());
            frame.extend_from_slice(&[0; 8]);
            frame.extend_from_slice(&reply);
            if server.write_all(&frame).await.is_err() {
                return;
            }
        }
    }
}

/// Serves each dial from its own [`serve_any_order`] task, counting the dials.
struct AnyOrderFactory(Arc<AtomicUsize>);

impl RawStreamFactory<TokioIo<DuplexStream>> for AnyOrderFactory {
    async fn dial(&self, _host: &str, _port: u16) -> Result<TokioIo<DuplexStream>, SocketError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(spawn_broker(serve_any_order).0)
    }
}

/// An upload source that suspends before each read, as an SD card would.
struct SlowSource<'a>(&'a [u8]);

impl UploadSource for SlowSource<'_> {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
        tokio::task::yield_now().await;
        self.0.read_at(offset, buf).await
    }
}

/// The inner source, failing every read at or past the given offset.
struct FailsAfter<S>(S, u64);

impl<S: UploadSource> UploadSource for FailsAfter<S> {
    fn len(&self) -> u64 {
        self.0.len()
    }

    async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
        if offset >= self.1 {
            return Err(Error::Cancelled);
        }
        self.0.read_at(offset, buf).await
    }
}

/// Every tunnel operation, for [`run_op`]. The `_stopped` ones end early with a `TASK_CANCEL`.
const OPS: &[&str] = &[
    "ability",
    "list",
    "delete",
    "member",
    "member_stopped",
    "job_member",
    "job_member_into",
    "download",
    "download_stopped",
    "upload",
    "upload_stopped",
];

/// Runs one of [`OPS`] against [`serve_any_order`] and checks its result.
async fn run_op<S: AsyncIo, T: TimerProvider>(op: &str, tunnel: &mut FileTunnel<'_, S, T>) {
    let file = listed_file();
    match op {
        "ability" => assert_eq!(tunnel.media_ability().await.unwrap(), ["emmc"]),
        "list" => {
            let files = tunnel.list_files(FileKind::Model, None).await.unwrap();
            assert_eq!(files.len(), 1);
        }
        "delete" => tunnel.delete_file(&file).await.unwrap(),
        "member" => {
            let member = tunnel.read_file_member(&file, "x", 64).await.unwrap();
            assert_eq!(member.as_deref(), Some(&b"abcde"[..]));
        }
        "member_stopped" => {
            let stopped = tunnel.read_file_member(&file, "x", 2).await;
            assert!(matches!(stopped, Err(Error::InvalidProjectFile(_))));
        }
        "job_member" => {
            let member = tunnel.read_running_job_member("x", 64).await.unwrap();
            assert_eq!(member, FILE_BYTES);
        }
        "job_member_into" => {
            let mut buf = [0; 64];
            let read = tunnel.read_running_job_member_into("x", &mut buf).await;
            assert_eq!(&buf[..read.unwrap()], FILE_BYTES);
        }
        "download" => {
            let size = tunnel.download(&file, |_| Ok(())).await.unwrap();
            assert_eq!(size, file.size);
        }
        "download_stopped" => {
            let stopped = tunnel.download(&file, |_| Err(Error::Cancelled)).await;
            assert!(matches!(stopped, Err(Error::Cancelled)));
        }
        "upload" => tunnel
            .upload("emmc", "job.3mf", SlowSource(&[7; 3000]))
            .await
            .unwrap(),
        "upload_stopped" => {
            let options = UploadTestOptions {
                cancel_on_source_error: true,
                ..Default::default()
            };
            let mut trace = UploadTrace::default();
            let source = FailsAfter(SlowSource(&[7; 3000]), 2048);
            let stopped = tunnel
                .upload_traced("emmc", "job.3mf", source, options, &mut trace)
                .await;
            let err = stopped.unwrap_err();
            assert!(matches!(err.upload_cause(), Error::Cancelled), "{err:?}");
            assert_eq!(trace.sent_to, Some(2048));
        }
        other => panic!("unknown op {other}"),
    }
}

/// Issue #882: wherever an operation's future is dropped, the next call works, redialing first if
/// the drop left the session unusable. An operation that ran to its end keeps the session, one
/// that stopped itself with `TASK_CANCEL` included.
///
/// Drops each operation after 0, 1, 2, ... polls until it completes, over I/O that suspends at
/// every call, so each await is a drop point.
#[tokio::test]
async fn dropping_an_operation_never_breaks_the_next_call() {
    for op in OPS {
        let mut redials = 0;
        for polls in 0.. {
            assert!(polls < 1000, "{op} never completed");
            let at = format!("{op} dropped after {polls} polls");
            let dials = Arc::new(AtomicUsize::new(0));
            let mut printer =
                PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S))
                    .with_file_tunnel(
                        Yielding(DummyTlsConnector),
                        Yielding(AnyOrderFactory(dials.clone())),
                    );
            let mut tunnel = printer.file_tunnel().await.expect("connect");
            let outcome = poll_then_drop(run_op(op, &mut tunnel), polls).await;
            let poisoned = tunnel.is_poisoned();
            assert_eq!(printer.is_file_tunnel_connected(), !poisoned, "{at}");

            // Bounded: an unnoticed drop can leave the next call waiting for a reply that never
            // comes, and `DummyTimer` bounds nothing.
            let next = async { printer.file_tunnel().await?.media_ability().await };
            let next = tokio::time::timeout(Duration::from_secs(5), next)
                .await
                .unwrap_or_else(|_| panic!("{at}: the next call hung"));
            assert_eq!(next.expect(&at), ["emmc"], "{at}");
            let expected_dials = 1 + usize::from(poisoned);
            assert_eq!(dials.load(Ordering::SeqCst), expected_dials, "{at}");

            if polls == 0 {
                assert!(!poisoned, "{op}: nothing was sent, so nothing is owed");
            }
            if outcome.is_some() {
                assert!(!poisoned, "{op} ran to its end, so nothing is owed");
                break;
            }
            redials += usize::from(poisoned);
        }
        assert!(redials > 0, "{op}: no drop landed mid-operation");
    }
}

/// Issue #882: a session whose operation was dropped is torn down without a `close_notify`, as any
/// poisoned one is.
#[tokio::test]
async fn disconnecting_after_a_dropped_operation_skips_the_close() {
    let (tls, closes) = CloseCountingTlsConnector::new();
    let mut printer = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S))
        .with_file_tunnel(tls, AnyOrderFactory(Arc::default()));
    let mut tunnel = printer.file_tunnel().await.expect("connect");
    let dropped = poll_then_drop(tunnel.delete_file(&listed_file()), 1).await;
    assert!(dropped.is_none(), "FILE_DEL must still await its reply");
    printer.disconnect_file_tunnel().await;
    assert_eq!(closes.load(Ordering::SeqCst), 0);
}
