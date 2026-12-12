//! # `read_project`, `read_slice_info` and `start_print`'s model lookup over FTPS (#717, #724)
//!
//! A printer without the file tunnel (P1, A1) has its file's `slice_info.config` read from a
//! stream of the whole file, keeping only the members asked for. These tests drive that against a
//! scripted FTPS session: the archive is built with the slicers' flag bit 3 on every entry and
//! the members after the G-code, and the mock sends the file as a P1S does once the client resets
//! the data channel (`Step::RetrStopped`, or `Step::RetrCounted` where the test needs to see how
//! far the client read). A script holds one `RETR`: a second read would find the session over.
//!
//! **What this cannot show:** how long the read takes on a printer, or that the printer ends the
//! session as it did in #629 for this read. Both are hardware checks.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::DuplexStream;
use tokio::task::JoinHandle;

use bambino::client::{DummyTimer, FolderEntry, PrinterClient};
use bambino::error::Error;
use bambino::ftps::project::{ImageKind, ImageKinds, PlateSelection, ProjectReadOptions};
use bambino::io::TokioIo;
use bambino::models::PrinterModel;
use bambino::mqtt::{BedType, JobFileLocation, PrintJobConfig};

use crate::client_negative_test::{assert_nothing_published, publish_ready_report};
use crate::common::client::{SERIAL, connect_idle_client, spawn_broker, test_identity};
use crate::common::io::{DataContainer, DummyTlsConnector, MockDataStreamFactory};
use crate::common::mock_ftps::{self, Step};
use crate::common::mock_mqtt::{handle_mqtt_handshake, read_publish_payload};

/// A P1S's own type id, and the A1's (the file of #657).
const P1S_ID: &str = "C12";
const A1_ID: &str = "N2S";
/// The caller's buffer for a read: room for every member of the files below.
const READ_BUFFER_BYTES: usize = 256 * 1024;

fn slice_info(printer_model_id: &str) -> String {
    format!(
        "<config>\n  <plate>\n    <metadata key=\"index\" value=\"1\"/>\n    \
         <metadata key=\"printer_model_id\" value=\"{printer_model_id}\"/>\n  </plate>\n</config>\n"
    )
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut crc, &b| {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
        crc
    })
}

/// Appends an entry as the slicers write it: flag bit 3, then a signed data descriptor.
fn entry(out: &mut Vec<u8>, name: &str, deflate: bool, raw: &[u8]) {
    let data = if deflate {
        miniz_oxide::deflate::compress_to_vec(raw, 6)
    } else {
        raw.to_vec()
    };
    out.extend_from_slice(b"PK\x03\x04\x14\x00\x08\x08");
    out.extend_from_slice(&(if deflate { 8u16 } else { 0 }).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&data);
    out.extend_from_slice(b"PK\x07\x08");
    out.extend_from_slice(&crc32(raw).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
}

/// Bytes that don't compress, so the G-code is as big as it says.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9u32;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect()
}

/// A `.3mf` in the slicers' order: images, G-code, then the member, then the central directory.
fn three_mf(xml: &str) -> Vec<u8> {
    let mut out = Vec::new();
    entry(&mut out, "[Content_Types].xml", true, b"<Types/>");
    entry(&mut out, "Metadata/plate_1.png", false, &noise(3000));
    entry(&mut out, "Metadata/plate_1.gcode", true, &noise(60_000));
    entry(&mut out, "Metadata/slice_info.config", true, xml.as_bytes());
    // Something after the member, which a stopped read never takes.
    entry(
        &mut out,
        "Metadata/model_settings.config",
        true,
        &noise(30_000),
    );
    out.extend_from_slice(b"PK\x01\x02");
    out.extend_from_slice(&[0; 42]);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 18]);
    out
}

/// The FTPS side: the factory the client dials and the slot each session's control stream goes in.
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

/// The `LIST` line for the card's `job.3mf`.
fn listing_line(size: usize) -> Vec<u8> {
    format!("-rw-r--r--    1 1000     1000    {size:>8} Jun 17  2025 job.3mf\r\n").into_bytes()
}

/// Steps that list `job.3mf` (`/cache`, then the root), then `RETR` it and stop reading.
fn list_then_stopped_retr(file: &[u8]) -> Vec<Step> {
    vec![
        Step::List("/".into(), listing_line(file.len())),
        Step::RetrStopped("/job.3mf".into(), file.to_vec()),
    ]
}

/// A P1S client whose MQTT dials `$mqtt` and whose FTPS dials `$ftps`'s sessions.
macro_rules! p1s_client {
    ($mqtt:expr, $ftps:expr) => {
        PrinterClient::new(DummyTlsConnector, $mqtt, test_identity(PrinterModel::P1S)).with_ftps(
            DummyTlsConnector,
            $ftps.factory(),
            DummyTimer,
        )
    };
}

/// The one file `job.3mf` the scripted listing shows.
macro_rules! listed_file {
    ($client:expr) => {
        $client
            .list_folder("/")
            .await
            .expect("listing")
            .entries
            .into_iter()
            .find_map(|entry| match entry {
                FolderEntry::File(file) => Some(file),
                _ => None,
            })
            .expect("one file")
    };
}

fn job() -> PrintJobConfig {
    PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode").external_spool()
}

/// A lazy MQTT dial whose broker handshakes, takes the connect-time pushall and publishes the ready report.
///
/// The broker returns its stream, so a test can check that the client published nothing.
fn ready_mqtt() -> (MockDataStreamFactory, JoinHandle<DuplexStream>) {
    let (stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let _pushall = read_publish_payload(&mut server).await;
        publish_ready_report(&mut server, SERIAL).await;
        server
    });
    let (factory, _) = MockDataStreamFactory::with_stream(stream);
    (factory, broker)
}

#[tokio::test]
async fn test_read_slice_info_streams_the_member_and_the_client_reconnects() {
    let xml = slice_info(P1S_ID);
    let file = three_mf(&xml);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    // The listing leaves the session open, and the read goes down the same one.
    let read = ftps.session(list_then_stopped_retr(&file)).await;
    let listed = listed_file!(client);

    let mut buf = vec![0u8; READ_BUFFER_BYTES];
    let text = client
        .read_slice_info(&listed, &mut buf)
        .await
        .expect("read_slice_info");
    assert_eq!(text, xml);
    assert_eq!(
        bambino::ftps::project::parse_sliced_for(text)
            .unwrap()
            .as_deref(),
        Some(P1S_ID)
    );
    read.await.expect("read session");

    // The early stop ended the session (#629); the next FTPS call dials a new one.
    assert!(!client.is_ftps_connected());
    let third = ftps
        .session(vec![Step::List("/".into(), listing_line(file.len()))])
        .await;
    assert_eq!(client.list_folder("/").await.unwrap().entries.len(), 1);
    third.await.expect("third session");
}

#[tokio::test]
async fn test_read_slice_info_refuses_a_member_over_its_cap() {
    // Past the 2 MiB cap; it deflates to a few KB, so the file stays small.
    let big = format!("<config>{}</config>", " ".repeat(2 * 1024 * 1024 + 1));
    let file = three_mf(&big);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let read = ftps.session(list_then_stopped_retr(&file)).await;
    let listed = listed_file!(client);

    // Room for more than the cap, so it is the cap that refuses.
    let mut buf = vec![0u8; 3 * 1024 * 1024];
    let result = client.read_slice_info(&listed, &mut buf).await;
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("Metadata/slice_info.config") && m.contains("2 097 152")),
        "{result:?}"
    );
    read.await.expect("read session");
}

#[tokio::test]
async fn test_read_project_with_nothing_asked_sends_nothing() {
    let file = three_mf(&slice_info(P1S_ID));
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    // The script's RETR is never taken.
    let read = ftps.session(list_then_stopped_retr(&file)).await;
    let listed = listed_file!(client);
    let result = client
        .read_project(&listed, &ProjectReadOptions::default(), &mut [])
        .await
        .expect("empty read");
    assert_eq!(result.gcode_plates, None);
    read.abort();
}

#[tokio::test]
async fn test_read_slice_info_of_a_file_without_the_member_keeps_the_session() {
    let mut file = Vec::new();
    entry(&mut file, "Metadata/plate_1.gcode", true, &noise(9000));
    file.extend_from_slice(b"PK\x01\x02");
    file.extend_from_slice(&[0; 42]);
    file.extend_from_slice(b"PK\x05\x06");
    file.extend_from_slice(&[0; 18]);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let session = ftps
        .session(vec![
            Step::List("/".into(), listing_line(file.len())),
            Step::Retr("/job.3mf".into(), file.clone()),
            Step::expect("SIZE /job.3mf", &format!("213 {}", file.len())),
        ])
        .await;
    let listed = listed_file!(client);

    let mut buf = vec![0u8; READ_BUFFER_BYTES];
    let result = client.read_slice_info(&listed, &mut buf).await;
    assert!(
        matches!(&result, Err(Error::NotSliced(m)) if m.contains("no Metadata/slice_info.config")),
        "{result:?}"
    );
    session.await.expect("session");
    // The transfer ran to its end, so nothing was reset.
    assert!(client.is_ftps_connected());
}

#[tokio::test]
async fn test_start_print_on_a_p1s_reads_the_card_file_and_accepts_its_own_model() {
    let file = three_mf(&slice_info(P1S_ID));
    let (mqtt_stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let _pushall = read_publish_payload(&mut server).await;
        publish_ready_report(&mut server, SERIAL).await;
        read_publish_payload(&mut server).await
    });
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(mqtt_factory, &mut ftps);
    client.poll_telemetry().await.expect("ready report");
    let session = ftps
        .session(vec![Step::RetrStopped("/job.3mf".into(), file)])
        .await;

    client.start_print(&job()).await.expect("start_print");

    session.await.expect("session");
    let json = broker.await.expect("broker");
    assert_eq!(json["print"]["command"], "project_file");
    assert_eq!(json["print"]["url"], "ftp://job.3mf");
}

#[tokio::test]
async fn test_start_print_on_a_p1s_refuses_an_a1_file_and_publishes_nothing() {
    let file = three_mf(&slice_info(A1_ID));
    let (mqtt_factory, broker) = ready_mqtt();
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(mqtt_factory, &mut ftps);
    client.poll_telemetry().await.expect("ready report");
    let session = ftps
        .session(vec![Step::RetrStopped("/job.3mf".into(), file)])
        .await;

    let result = client.start_print(&job()).await;
    let Err(Error::ModelMismatch(message)) = result else {
        panic!("expected ModelMismatch, got {result:?}");
    };
    assert!(
        message.contains(A1_ID) || message.contains("model_unchecked"),
        "{message}"
    );
    session.await.expect("session");
    assert_nothing_published(&mut broker.await.expect("broker")).await;
}

#[tokio::test]
async fn test_start_print_on_a_p1s_refuses_when_the_read_fails() {
    let (mqtt_factory, broker) = ready_mqtt();
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(mqtt_factory, &mut ftps);
    client.poll_telemetry().await.expect("ready report");
    let session = ftps
        .session(vec![Step::RetrMissing("/job.3mf".into())])
        .await;

    let result = client.start_print(&job()).await;
    let Err(Error::ModelMismatch(message)) = result else {
        panic!("expected ModelMismatch, got {result:?}");
    };
    assert!(
        message.contains("FTPS")
            && message.contains("sliced_for")
            && message.contains("model_unchecked"),
        "{message}"
    );
    session.await.expect("session");
    assert_nothing_published(&mut broker.await.expect("broker")).await;
}

#[tokio::test]
async fn test_start_print_with_a_supplied_id_reads_nothing() {
    let (mqtt_stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let _pushall = read_publish_payload(&mut server).await;
        publish_ready_report(&mut server, SERIAL).await;
        read_publish_payload(&mut server).await
    });
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    // An FTPS factory with no session: any dial would fail the call.
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(mqtt_factory, &mut ftps);
    client.poll_telemetry().await.expect("ready report");

    client
        .start_print(&job().sliced_for(Some(P1S_ID.to_owned())))
        .await
        .expect("start_print");
    assert_eq!(
        broker.await.expect("broker")["print"]["command"],
        "project_file"
    );
}

#[tokio::test]
async fn test_start_print_from_internal_storage_without_a_tunnel_is_refused() {
    let (mqtt_factory, _broker) = ready_mqtt();
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(mqtt_factory, &mut ftps);
    client.poll_telemetry().await.expect("ready report");
    let result = client.start_print(&job().from_internal_storage()).await;
    assert!(
        matches!(&result, Err(Error::ModelMismatch(m)) if m.contains("internal storage") && m.contains("model_unchecked")),
        "{result:?}"
    );
}

// ---- One read for a print dialog (#724) ----

const PROJECT_JSON: &str = r#"{"curr_bed_type": "Textured PEI Plate", "layer_height": "0.2"}"#;
const MODEL_SETTINGS: &str = "<config>\n  <plate>\n    <metadata key=\"plater_id\" value=\"1\"/>\n  </plate>\n  \
    <plate>\n    <metadata key=\"plater_id\" value=\"2\"/>\n    \
    <metadata key=\"bed_type\" value=\"Cool Plate\"/>\n  </plate>\n</config>\n";

/// A `slice_info.config` of two plates sliced for a P1S: plate 1 prints PLA, plate 2 PETG and PLA.
fn dialog_slice_info() -> String {
    "<config>\n  <plate>\n    <metadata key=\"index\" value=\"1\"/>\n    \
     <metadata key=\"printer_model_id\" value=\"C12\"/>\n    \
     <filament id=\"1\" tray_info_idx=\"GFA00\" type=\"PLA\" color=\"#FF0000\"/>\n  </plate>\n  \
     <plate>\n    <metadata key=\"index\" value=\"2\"/>\n    \
     <metadata key=\"printer_model_id\" value=\"C12\"/>\n    \
     <filament id=\"1\" tray_info_idx=\"GFG00\" type=\"PETG\" color=\"#00FF00\"/>\n    \
     <filament id=\"2\" tray_info_idx=\"GFA00\" type=\"PLA\" color=\"#0000FF\"/>\n  </plate>\n</config>\n"
        .to_owned()
}

/// A two-plate `.3mf` in BambuStudio's order, and the bytes of the images it holds.
struct DialogFile {
    bytes: Vec<u8>,
    plate_1: Vec<u8>,
    small_1: Vec<u8>,
    plate_2: Vec<u8>,
    small_2: Vec<u8>,
}

/// Plate images, project settings and the G-code list in front; the G-code, then `model_settings` and `slice_info`.
///
/// `with_settings` false leaves out both bed-type members.
fn dialog_3mf(with_settings: bool) -> DialogFile {
    let (plate_1, small_1, plate_2, small_2) = (noise(3000), noise(500), noise(2000), noise(400));
    let mut out = Vec::new();
    entry(&mut out, "[Content_Types].xml", true, b"<Types/>");
    entry(&mut out, "Metadata/plate_1.png", false, &plate_1);
    entry(&mut out, "Metadata/plate_1_small.png", false, &small_1);
    entry(&mut out, "Metadata/plate_2.png", false, &plate_2);
    entry(&mut out, "Metadata/plate_2_small.png", false, &small_2);
    entry(&mut out, "Metadata/plate_1.json", true, b"{}");
    entry(&mut out, "3D/3dmodel.model", true, b"<model/>");
    if with_settings {
        entry(
            &mut out,
            "Metadata/project_settings.config",
            true,
            PROJECT_JSON.as_bytes(),
        );
    }
    entry(
        &mut out,
        "Metadata/plate_1.gcode.md5",
        false,
        b"0123456789abcdef",
    );
    entry(
        &mut out,
        "Metadata/plate_2.gcode.md5",
        false,
        b"fedcba9876543210",
    );
    entry(&mut out, "Metadata/plate_1.gcode", true, &noise(60_000));
    entry(&mut out, "Metadata/plate_2.gcode", true, &noise(60_000));
    if with_settings {
        entry(
            &mut out,
            "Metadata/model_settings.config",
            true,
            MODEL_SETTINGS.as_bytes(),
        );
    }
    entry(
        &mut out,
        "Metadata/slice_info.config",
        true,
        dialog_slice_info().as_bytes(),
    );
    // Something after the last wanted member, which a stopped read never takes.
    entry(
        &mut out,
        "Metadata/filament_sequence.json",
        true,
        &noise(30_000),
    );
    out.extend_from_slice(b"PK\x01\x02");
    out.extend_from_slice(&[0; 42]);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 18]);
    DialogFile {
        bytes: out,
        plate_1,
        small_1,
        plate_2,
        small_2,
    }
}

/// A P1S client and a session that lists `dialog.3mf` as `job.3mf` and serves one counted `RETR` of it.
async fn dialog_session(ftps: &FtpsSide, file: &[u8]) -> (JoinHandle<()>, Arc<AtomicUsize>) {
    let written = Arc::new(AtomicUsize::new(0));
    let session = ftps
        .session(vec![
            Step::List("/".into(), listing_line(file.len())),
            Step::RetrCounted("/job.3mf".into(), file.to_vec(), written.clone()),
        ])
        .await;
    (session, written)
}

#[tokio::test]
async fn test_read_print_dialog_reads_everything_in_one_retr() {
    let dialog = dialog_3mf(true);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let (session, written) = dialog_session(&ftps, &dialog.bytes).await;
    let listed = listed_file!(client);

    let mut buf = vec![0u8; READ_BUFFER_BYTES];
    let read = client
        .read_print_dialog(&listed, &mut buf)
        .await
        .expect("dialog");

    // The script holds one RETR and ends there: it finished, so the call made exactly one.
    session.await.expect("one RETR");
    assert_eq!(read.gcode_plates, Some(vec![1, 2]));
    assert_eq!(read.sliced_for().unwrap().as_deref(), Some(P1S_ID));
    let one = read.plate_filaments(1).unwrap();
    assert_eq!(
        one.filaments
            .iter()
            .map(|f| f.filament_type.as_str())
            .collect::<Vec<_>>(),
        ["PLA"]
    );
    let two = read.plate_filaments(2).unwrap();
    assert_eq!(
        two.filaments
            .iter()
            .map(|f| f.filament_type.as_str())
            .collect::<Vec<_>>(),
        ["PETG", "PLA"]
    );
    // Plate 1 follows the project; plate 2 overrides it.
    assert_eq!(read.bed_type(1), Some(BedType::TexturedPeiPlate));
    assert_eq!(read.bed_type(2), Some(BedType::CoolPlate));
    // The dialog's default image is the small thumbnail.
    assert_eq!(
        read.image(1, ImageKind::Small),
        Some(dialog.small_1.as_slice())
    );
    assert_eq!(
        read.image(2, ImageKind::Small),
        Some(dialog.small_2.as_slice())
    );
    assert_eq!(read.image(1, ImageKind::Plate), None, "not asked for");
    // The transfer stopped after `slice_info.config`: the 30 KB member behind it wasn't taken.
    assert!(
        written.load(Ordering::SeqCst) < dialog.bytes.len() - 20_000,
        "{} of {}",
        written.load(Ordering::SeqCst),
        dialog.bytes.len()
    );
    assert!(!client.is_ftps_connected(), "the stop ends the session");
}

#[tokio::test]
async fn test_read_project_for_plates_and_images_stops_in_the_front() {
    let dialog = dialog_3mf(true);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let (session, written) = dialog_session(&ftps, &dialog.bytes).await;
    let listed = listed_file!(client);

    let options = ProjectReadOptions::default()
        .gcode_plates()
        .images(PlateSelection::All, ImageKinds::PLATE | ImageKinds::SMALL);
    let mut buf = vec![0u8; READ_BUFFER_BYTES];
    let read = client
        .read_project(&listed, &options, &mut buf)
        .await
        .expect("read");

    session.await.expect("one RETR");
    assert_eq!(read.gcode_plates, Some(vec![1, 2]));
    assert_eq!(
        read.image(1, ImageKind::Plate),
        Some(dialog.plate_1.as_slice())
    );
    assert_eq!(
        read.image(2, ImageKind::Plate),
        Some(dialog.plate_2.as_slice())
    );
    assert!(read.image(1, ImageKind::Small).is_some());
    assert_eq!(read.slice_info_text(), None);
    // Both G-code members (120 KB) lie behind the front: the read stops before them.
    assert!(
        written.load(Ordering::SeqCst) < 40_000,
        "{}",
        written.load(Ordering::SeqCst)
    );
    assert!(!client.is_ftps_connected());
}

#[tokio::test]
async fn test_read_project_for_slice_info_stops_after_it() {
    let dialog = dialog_3mf(true);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let (session, written) = dialog_session(&ftps, &dialog.bytes).await;
    let listed = listed_file!(client);

    let mut buf = vec![0u8; READ_BUFFER_BYTES];
    let read = client
        .read_project(
            &listed,
            &ProjectReadOptions::default().slice_info(),
            &mut buf,
        )
        .await
        .expect("read");

    session.await.expect("one RETR");
    assert_eq!(read.slice_info_text(), Some(dialog_slice_info().as_str()));
    assert_eq!(read.gcode_plates, None);
    assert_eq!(read.bed_type(1), None, "not asked for");
    assert!(
        written.load(Ordering::SeqCst) < dialog.bytes.len() - 20_000,
        "{}",
        written.load(Ordering::SeqCst)
    );
}

#[tokio::test]
async fn test_read_print_dialog_without_the_bed_members_has_no_bed_type() {
    let dialog = dialog_3mf(false);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    // Neither bed-type member exists, so only the central directory settles them: the read
    // runs to the end of the file, which keeps the session.
    let session = ftps
        .session(vec![
            Step::List("/".into(), listing_line(dialog.bytes.len())),
            Step::Retr("/job.3mf".into(), dialog.bytes.clone()),
            Step::expect("SIZE /job.3mf", &format!("213 {}", dialog.bytes.len())),
        ])
        .await;
    let listed = listed_file!(client);

    let mut buf = vec![0u8; READ_BUFFER_BYTES];
    let read = client
        .read_print_dialog(&listed, &mut buf)
        .await
        .expect("dialog");

    session.await.expect("session");
    assert_eq!(read.bed_type(1), None);
    assert_eq!(read.bed_type(2), None);
    assert_eq!(read.gcode_plates, Some(vec![1, 2]));
    assert_eq!(read.sliced_for().unwrap().as_deref(), Some(P1S_ID));
    assert!(client.is_ftps_connected());
}

#[tokio::test]
async fn test_read_project_images_of_a_file_with_no_gcode_stop_before_the_meshes() {
    // An unsliced project: the front, the model, then a large mesh member and no G-code.
    let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &noise(500)].concat();
    let mut file = Vec::new();
    entry(&mut file, "[Content_Types].xml", true, b"<Types/>");
    entry(&mut file, "Metadata/plate_1.png", false, &png);
    entry(&mut file, "Metadata/plate_1.json", true, b"{}");
    entry(&mut file, "3D/3dmodel.model", true, b"<model/>");
    entry(
        &mut file,
        "3D/Objects/object_1.model",
        false,
        &noise(300_000),
    );
    file.extend_from_slice(b"PK\x01\x02");
    file.extend_from_slice(&[0; 42]);
    file.extend_from_slice(b"PK\x05\x06");
    file.extend_from_slice(&[0; 18]);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let (session, written) = dialog_session(&ftps, &file).await;
    let listed = listed_file!(client);

    let options = ProjectReadOptions::default().images(PlateSelection::All, ImageKinds::PLATE);
    let mut buf = vec![0u8; READ_BUFFER_BYTES];
    let read = client
        .read_project(&listed, &options, &mut buf)
        .await
        .expect("read");

    session.await.expect("one RETR");
    assert_eq!(read.image(1, ImageKind::Plate), Some(png.as_slice()));
    // The mesh is 300 KB: the read was cut at the model, long before it.
    assert!(
        written.load(Ordering::SeqCst) < 40_000,
        "{}",
        written.load(Ordering::SeqCst)
    );
    assert!(!client.is_ftps_connected());
}

#[tokio::test]
async fn test_read_project_into_a_buffer_too_small_names_the_part_and_into_owned_outlives_it() {
    let dialog = dialog_3mf(true);
    // plate_1.png precedes project_settings.config in the archive, so it is the part that runs out
    // of room first (project_settings.config borrows a 32 KiB window rather than being kept).
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let (session, _) = dialog_session(&ftps, &dialog.bytes).await;
    let listed = listed_file!(client);
    let mut small = vec![0u8; 1000];
    let result = client
        .read_project(
            &listed,
            &ProjectReadOptions::default().images(PlateSelection::All, ImageKinds::PLATE),
            &mut small,
        )
        .await;
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m))
            if m.contains("Metadata/plate_1.png") && m.contains("doesn't fit")
                && m.contains("of the 1 000-byte buffer are left")),
        "{:?}",
        result.map(|_| ())
    );
    drop(session);

    // The same read into a big enough buffer, copied out of it.
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let (session, _) = dialog_session(&ftps, &dialog.bytes).await;
    let listed = listed_file!(client);
    let owned = {
        let mut buf = vec![0u8; READ_BUFFER_BYTES];
        client
            .read_print_dialog(&listed, &mut buf)
            .await
            .expect("dialog")
            .into_owned()
    };
    session.await.expect("one RETR");
    assert_eq!(
        owned.image(2, ImageKind::Small),
        Some(dialog.small_2.as_slice())
    );
    assert_eq!(owned.bed_type(2), Some(BedType::CoolPlate));
}

#[tokio::test]
async fn test_read_project_print_dialog_with_other_image_kinds() {
    let dialog = dialog_3mf(true);
    // `images` chained onto `print_dialog` replaces its small thumbnails.
    for (kinds, plate, small) in [
        (ImageKinds::PLATE, true, false),
        (ImageKinds::NONE, false, false),
    ] {
        let mut ftps = FtpsSide::new();
        let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
        let (session, _) = dialog_session(&ftps, &dialog.bytes).await;
        let listed = listed_file!(client);
        let options = ProjectReadOptions::print_dialog().images(PlateSelection::All, kinds);
        let mut buf = vec![0u8; READ_BUFFER_BYTES];
        let read = client
            .read_project(&listed, &options, &mut buf)
            .await
            .expect("dialog");
        session.await.expect("one RETR");
        assert_eq!(read.image(1, ImageKind::Plate).is_some(), plate);
        assert_eq!(read.image(1, ImageKind::Small).is_some(), small);
        assert_eq!(read.images().count(), if plate { 2 } else { 0 });
        assert_eq!(read.bed_type(2), Some(BedType::CoolPlate));
        if plate {
            assert_eq!(
                read.image(2, ImageKind::Plate),
                Some(dialog.plate_2.as_slice())
            );
        }
    }
}

/// A `LIST` line for a card file called `x.3mf`.
fn x_listing_line(size: usize) -> Vec<u8> {
    format!("-rw-r--r--    1 1000     1000    {size:>8} Jun 17  2025 x.3mf\r\n").into_bytes()
}

#[tokio::test]
async fn test_start_print_for_file_prints_the_cache_file_not_the_root_file_of_that_name() {
    let file = three_mf(&slice_info(P1S_ID));
    let (mqtt_stream, broker) = spawn_broker(|mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        let _pushall = read_publish_payload(&mut server).await;
        publish_ready_report(&mut server, SERIAL).await;
        read_publish_payload(&mut server).await
    });
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(mqtt_factory, &mut ftps);
    client.poll_telemetry().await.expect("ready report");
    // The listing leaves the session open, and the model lookup reads down the same one.
    let session = ftps
        .session(vec![
            Step::List("/cache".into(), x_listing_line(file.len())),
            Step::List("/".into(), x_listing_line(file.len())),
            Step::RetrStopped("/cache/x.3mf".into(), file.clone()),
        ])
        .await;
    // The old flat listing merged `/cache` and the root; list each and keep the paths apart.
    let mut files = Vec::new();
    for dir in ["/cache", "/"] {
        let listing = client.list_folder(dir).await.expect("listing");
        files.extend(listing.entries.into_iter().filter_map(|entry| match entry {
            FolderEntry::File(file) => Some(file),
            _ => None,
        }));
    }
    let paths: Vec<&str> = files.iter().map(|f| f.path()).collect();
    assert_eq!(paths, ["/cache/x.3mf", "/x.3mf"]);

    let config = PrintJobConfig::for_file(&files[0], "Metadata/plate_1.gcode")
        .expect("for_file")
        .external_spool();
    client.start_print(&config).await.expect("start_print");

    session.await.expect("session");
    let json = broker.await.expect("broker");
    // #765: a P1S starts a card file in a folder only from `file:///sdcard/<path>`.
    assert_eq!(json["print"]["url"], "file:///sdcard/cache/x.3mf");
    assert_eq!(json["print"]["file"], "x.3mf");
    assert_eq!(json["print"]["subtask_name"], "x");
}

#[tokio::test]
async fn test_start_print_refuses_a_card_folder_file_where_the_card_mount_is_unknown() {
    // Without a known mount the url would be `ftp://cache/x.3mf`, which reaches only the card
    // root (#765): refused before anything is read or published.
    let (mut client, broker) = connect_idle_client(PrinterModel::P2S).await;
    let mut config = PrintJobConfig::new("x.3mf", "Metadata/plate_1.gcode")
        .external_spool()
        .sliced_for(Some(String::from("N7")));
    config.file_location = JobFileLocation::CardPath;
    config.job_filename = String::from("/cache/x.3mf");
    let result = client.start_print(&config).await;
    let Err(Error::ModelMismatch(message)) = result else {
        panic!("expected ModelMismatch, got {result:?}");
    };
    assert!(
        message.contains("/cache/x.3mf") && message.contains("root"),
        "{message}"
    );
    assert_nothing_published(&mut broker.await.expect("broker")).await;
    drop(client);
}

#[tokio::test]
async fn test_read_project_stopped_by_its_caller_ends_the_session_and_the_next_read_works() {
    let dialog = dialog_3mf(true);
    let mut ftps = FtpsSide::new();
    let mut client = p1s_client!(MockDataStreamFactory::empty(), &mut ftps);
    let (session, written) = dialog_session(&ftps, &dialog.bytes).await;
    let listed = listed_file!(client);

    let mut reports: Vec<u64> = Vec::new();
    let mut buf = vec![0u8; READ_BUFFER_BYTES];
    let result = client
        .read_project_with_progress(
            &listed,
            &ProjectReadOptions::print_dialog(),
            &mut buf,
            |read| {
                reports.push(read);
                // Give up once 20 KB are in: inside the G-code, far from slice_info.config.
                if read >= 20_000 {
                    core::ops::ControlFlow::Break(())
                } else {
                    core::ops::ControlFlow::Continue(())
                }
            },
        )
        .await
        .map(|_| ());

    session.await.expect("one RETR");
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert!(reports.windows(2).all(|w| w[0] < w[1]), "{reports:?}");
    let last = *reports.last().expect("reports");
    assert!(last >= 20_000, "{last}");
    // The transfer stopped there: the G-code and everything after it weren't taken.
    let taken = written.load(Ordering::SeqCst);
    assert!(
        taken < dialog.bytes.len() - 60_000,
        "{taken} of {}",
        dialog.bytes.len()
    );
    assert!(!client.is_ftps_connected(), "the stop ends the session");

    // The next read dials a new session and runs to its result.
    let next = ftps
        .session(vec![Step::RetrCounted(
            "/job.3mf".into(),
            dialog.bytes.clone(),
            Arc::new(AtomicUsize::new(0)),
        )])
        .await;
    let read = client
        .read_print_dialog(&listed, &mut buf)
        .await
        .expect("the next read");
    next.await.expect("second session");
    assert_eq!(read.gcode_plates, Some(vec![1, 2]));
}
