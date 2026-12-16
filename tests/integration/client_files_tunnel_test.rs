//! # File operations routed through the port-6000 tunnel
//!
//! `tunnel_list_files`, `download_file`, `delete_file`, `read_thumbnail`, `read_plate_images`,
//! `read_gcode_plates`, `job_file`, `upload_file(Internal)` and `upload_storages` against a scripted tunnel server on
//! an in-memory duplex. **Synthetic frames:** no printer has been run against these routes
//! (#637), so the tests check bambino's side: the request JSON it sends and what it makes of the
//! replies. Each test asserts the requests the mock received, not only the results.

use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::task::JoinHandle;

use bambino::client::{
    DummyFactory, DummyTls, FileKind, FileTime, ModelCheck, PrinterClient, StorageKind,
    UploadStorages,
};
use bambino::error::Error;
use bambino::models::PrinterModel;

use crate::common::client::{SERIAL, spawn_broker, test_identity};
use crate::common::io::{DummyTlsConnector, MockDataStreamFactory};
use crate::common::mock_ftps::{self, Step as FtpStep};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};
use crate::file_tunnel_test::{MAGIC_CTRL, MAGIC_CTRL_REPLY, accept_session, read_frame};

/// The `result` a file tunnel reply carries for a storage that isn't there.
const STORAGE_UNAVAILABLE: i64 = 17;
/// The `TASK_CANCEL` command type.
const TASK_CANCEL: u64 = 0x1000;

/// What the mock tunnel sends back for one request: zero or more frames.
pub(crate) struct Step {
    /// Each frame's JSON, with `@SEQ@` standing for the request's `sequence`, and its binary part.
    frames: Vec<(String, Option<Vec<u8>>)>,
}

impl Step {
    /// One JSON frame.
    fn json(body: &str) -> Self {
        Self {
            frames: vec![(body.to_owned(), None)],
        }
    }

    /// No reply: the request is read and recorded only (a `TASK_CANCEL`, or an upload's chunks).
    pub(crate) fn silent() -> Self {
        Self { frames: Vec::new() }
    }

    /// A `LIST_INFO` reply listing `files`, a JSON array.
    pub(crate) fn listing(files: &str) -> Self {
        Self::json(&format!(
            r#"{{"cmdtype":1,"result":0,"sequence":@SEQ@,"reply":{{"file_lists":{files}}}}}"#
        ))
    }

    /// A `LIST_INFO` reply of `17`, `STORAGE_UNAVAILABLE`.
    pub(crate) fn unavailable() -> Self {
        Self::json(&format!(
            r#"{{"cmdtype":1,"result":{STORAGE_UNAVAILABLE},"sequence":@SEQ@}}"#
        ))
    }

    /// A `SUB_FILE` reply carrying `data`; empty data is the printer's "no such member".
    fn member(data: &[u8]) -> Self {
        Self {
            frames: vec![(
                format!(
                    r#"{{"cmdtype":2,"result":0,"sequence":@SEQ@,"reply":{{"size":{}}}}}"#,
                    data.len()
                ),
                Some(data.to_vec()),
            )],
        }
    }

    /// A `FILE_DOWNLOAD` reply of `data` in fragments of `fragment` bytes, the last carrying the MD5.
    pub(crate) fn download(data: &[u8], fragment: usize) -> Self {
        let total = data.len();
        let md5 = format!("{:x}", md5::compute(data));
        let chunks: Vec<&[u8]> = data.chunks(fragment).collect();
        let mut frames = Vec::new();
        let mut offset = 0;
        for (i, chunk) in chunks.iter().enumerate() {
            let size = chunk.len();
            let json = if i + 1 == chunks.len() {
                format!(
                    r#"{{"cmdtype":4,"result":0,"sequence":@SEQ@,"reply":{{"offset":{offset},"total":{total},"size":{size},"file_md5":"{md5}"}}}}"#
                )
            } else {
                format!(
                    r#"{{"cmdtype":4,"result":1,"sequence":@SEQ@,"reply":{{"offset":{offset},"total":{total},"size":{size}}}}}"#
                )
            };
            frames.push((json, Some(chunk.to_vec())));
            offset += size;
        }
        Self { frames }
    }
}

/// One `LIST_INFO` entry.
pub(crate) fn entry(name: &str, path: &str, time: u64, size: u64) -> String {
    format!(r#"{{"name":"{name}","path":"{path}","time":{time},"size":{size}}}"#)
}

/// Accepts a session, then answers each request with the next step, and returns the requests' JSON.
async fn run_steps(mut server: DuplexStream, steps: Vec<Step>) -> Vec<Value> {
    accept_session(&mut server).await;
    let mut seen = Vec::new();
    for step in steps {
        let (magic, payload) = read_frame(&mut server).await;
        assert_eq!(magic, MAGIC_CTRL);
        let json_end = payload
            .windows(2)
            .position(|w| w == b"\n\n")
            .unwrap_or(payload.len());
        let request: Value = serde_json::from_slice(&payload[..json_end]).unwrap();
        let sequence = request["sequence"].as_u64().unwrap().to_string();
        seen.push(request);
        // A client that cancels and closes a long download leaves the rest of the frames
        // unread: stop writing then, but still read what it sent before it went.
        let mut writable = true;
        for (json, data) in step.frames {
            if !writable {
                break;
            }
            let mut frame = json.replace("@SEQ@", &sequence).into_bytes();
            if let Some(data) = data {
                frame.extend_from_slice(b"\n\n");
                frame.extend_from_slice(&data);
            }
            let mut header = [0u8; 16];
            header[0..4].copy_from_slice(&(frame.len() as u32).to_le_bytes());
            header[4..8].copy_from_slice(&MAGIC_CTRL_REPLY.to_le_bytes());
            writable =
                server.write_all(&header).await.is_ok() && server.write_all(&frame).await.is_ok();
        }
    }
    seen
}

/// A tunnel factory whose one session runs `steps`, and the task returning the requests it saw.
pub(crate) fn serve(steps: Vec<Step>) -> (MockDataStreamFactory, JoinHandle<Vec<Value>>) {
    let (stream, server) = spawn_broker(move |s| run_steps(s, steps));
    let (factory, _) = MockDataStreamFactory::with_stream(stream);
    (factory, server)
}

/// The requests the mock saw, once the session's script has run out.
pub(crate) async fn requests(server: JoinHandle<Vec<Value>>) -> Vec<Value> {
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("mock tunnel stalled: the client sent fewer requests than the script expects")
        .expect("mock tunnel panicked")
}

/// A P2S (which serves the tunnel with no `fun` report) with the tunnel on `$factory` and no FTPS.
macro_rules! p2s {
    ($factory:expr) => {
        PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S))
            .with_file_tunnel(DummyTlsConnector, $factory)
    };
}

/// The `storage` of a `LIST_INFO` or `SUB_FILE` request, or `None` when it has no such key.
fn storage_of(request: &Value) -> Option<&str> {
    request["req"].get("storage").and_then(Value::as_str)
}

/// Lists `$kind` on external storage, then expects internal storage's `17`, and returns the external files.
///
/// The mock script for the call holds two `LIST_INFO` replies: the files, then `Step::unavailable()`.
macro_rules! list_card_then_unavailable_internal {
    ($printer:expr, $kind:expr) => {{
        let files = $printer
            .tunnel_list_files($kind, StorageKind::External)
            .await
            .expect("listing");
        assert!(matches!(
            $printer
                .tunnel_list_files($kind, StorageKind::Internal)
                .await,
            Err(Error::TunnelReply {
                result: STORAGE_UNAVAILABLE,
                ..
            })
        ));
        files
    }};
}

#[tokio::test]
async fn test_tunnel_listing_covers_both_storages_and_never_touches_ftps() {
    let (factory, server) = serve(vec![
        Step::listing(&format!(
            "[{}]",
            entry("a.3mf", "/media/usb0/a.3mf", 1_700_000_000, 10)
        )),
        Step::listing(&format!(
            "[{}]",
            entry("b.3mf", "/userdata/model/bbl/b.3mf", 0, 20)
        )),
    ]);
    // The probe is on and FTPS is not configured: any FTPS use, the probe's included, would be
    // `NotConfigured`.
    let mut printer = p2s!(factory).with_printer_clock_probe(true);

    let external_files = printer
        .tunnel_list_files(FileKind::Model, StorageKind::External)
        .await
        .expect("external listing");
    let internal_files = printer
        .tunnel_list_files(FileKind::Model, StorageKind::Internal)
        .await
        .expect("internal listing");

    let ([external], [internal]) = (external_files.as_slice(), internal_files.as_slice()) else {
        panic!("expected one file per storage, got {external_files:?} and {internal_files:?}");
    };
    assert_eq!(external.name, "a.3mf");
    assert_eq!(external.path(), "/media/usb0/a.3mf");
    assert_eq!(external.storage, StorageKind::External);
    assert_eq!(external.modified, FileTime::Unix(1_700_000_000));
    assert_eq!(external.size, 10);
    assert_eq!(internal.path(), "/userdata/model/bbl/b.3mf");
    assert_eq!(internal.storage, StorageKind::Internal);
    assert_eq!(internal.modified, FileTime::Unknown, "a time of 0 is none");
    assert!(!printer.is_ftps_connected());
    assert!(printer.is_file_tunnel_connected(), "the session stays open");

    let seen = requests(server).await;
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0]["cmdtype"], 1);
    assert_eq!(seen[0]["req"]["type"], "model");
    assert_eq!(
        storage_of(&seen[0]),
        None,
        "the card sends no storage label"
    );
    assert_eq!(seen[1]["req"]["type"], "model");
    assert_eq!(storage_of(&seen[1]), Some("emmc"));
}

#[tokio::test]
async fn test_tunnel_listing_sends_the_label_for_each_kind() {
    let mut steps = Vec::new();
    for _ in 0..4 {
        steps.push(Step::listing("[]"));
    }
    let (factory, server) = serve(steps);
    let mut printer = p2s!(factory);

    for kind in [FileKind::Timelapse, FileKind::Video] {
        for storage in [StorageKind::External, StorageKind::Internal] {
            let files = printer
                .tunnel_list_files(kind, storage)
                .await
                .expect("tunnel listing");
            assert!(files.is_empty());
        }
    }

    let seen = requests(server).await;
    let sent: Vec<_> = seen
        .iter()
        .map(|r| (r["req"]["type"].as_str().unwrap(), storage_of(r)))
        .collect();
    // Studio's Internal tab sends `internal` for timelapses and videos; `emmc` is for models.
    assert_eq!(
        sent,
        [
            ("timelapse", None),
            ("timelapse", Some("internal")),
            ("video", None),
            ("video", Some("internal")),
        ]
    );
}

#[tokio::test]
async fn test_tunnel_listing_reports_an_unavailable_storage_and_lists_the_other() {
    // Each storage is its own call: a `17` is that call's error and the other still lists.
    let cases: [(Step, Step, Option<&str>, Option<&str>); 3] = [
        (
            Step::listing(&format!("[{}]", entry("a.3mf", "/media/usb0/a.3mf", 5, 1))),
            Step::unavailable(),
            Some("a.3mf"),
            None,
        ),
        (
            Step::unavailable(),
            Step::listing(&format!("[{}]", entry("b.3mf", "/userdata/b.3mf", 5, 1))),
            None,
            Some("b.3mf"),
        ),
        (Step::unavailable(), Step::unavailable(), None, None),
    ];
    for (external, internal, external_name, internal_name) in cases {
        let (factory, server) = serve(vec![external, internal]);
        let mut printer = p2s!(factory);

        for (storage, name) in [
            (StorageKind::External, external_name),
            (StorageKind::Internal, internal_name),
        ] {
            match (
                printer.tunnel_list_files(FileKind::Model, storage).await,
                name,
            ) {
                (Ok(files), Some(name)) => {
                    let listed: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
                    assert_eq!(listed, [name]);
                }
                (
                    Err(Error::TunnelReply {
                        result: STORAGE_UNAVAILABLE,
                        ..
                    }),
                    None,
                ) => {}
                (other, name) => panic!("{storage:?}: expected {name:?}, got {other:?}"),
            }
            assert!(
                printer.is_file_tunnel_connected(),
                "17 leaves the session working"
            );
        }
        assert_eq!(requests(server).await.len(), 2, "each storage is asked");
    }
}

#[tokio::test]
async fn test_tunnel_download_and_delete_address_the_listed_path() {
    let data = b"tunnel file contents".to_vec();
    let (factory, server) = serve(vec![
        Step::listing(&format!(
            "[{}]",
            entry(
                "a.3mf",
                "/media/usb0/a.3mf",
                1_700_000_000,
                data.len() as u64
            )
        )),
        Step::unavailable(),
        Step::download(&data, 8),
        // The file is already gone: FILE_NO_EXIST counts as deleted.
        Step::json(r#"{"cmdtype":3,"result":10,"sequence":@SEQ@}"#),
    ]);
    let mut printer = p2s!(factory);
    let files = list_card_then_unavailable_internal!(printer, FileKind::Model);
    let [file] = files.as_slice() else {
        panic!("expected one file, got {files:?}");
    };

    let mut got = Vec::new();
    let size = printer
        .download_file(file, |chunk| {
            got.extend_from_slice(chunk);
            Ok(())
        })
        .await
        .expect("tunnel download");
    printer
        .delete_file(file)
        .await
        .expect("delete of a gone file");

    assert_eq!(got, data);
    assert_eq!(size, data.len() as u64);
    let seen = requests(server).await;
    assert_eq!(seen[2]["cmdtype"], 4);
    assert_eq!(seen[2]["req"]["path"], "/media/usb0/a.3mf");
    assert_eq!(seen[3]["cmdtype"], 3);
    assert_eq!(seen[3]["req"]["paths"][0], "/media/usb0/a.3mf");
    assert!(
        printer.is_file_tunnel_connected(),
        "10 leaves the session working"
    );
}

/// A sink error cancels the download with `TASK_CANCEL` and keeps the session: the client's
/// own poisoning is the only policy (#797), and the next call skips the late frames.
#[tokio::test]
async fn test_tunnel_download_stopped_by_its_sink_cancels_and_keeps_the_session() {
    let data = b"tunnel file contents".to_vec();
    let (factory, server) = serve(vec![
        Step::listing(&format!(
            "[{}]",
            entry(
                "a.3mf",
                "/media/usb0/a.3mf",
                1_700_000_000,
                data.len() as u64
            )
        )),
        Step::unavailable(),
        Step::download(&data, 8),
        Step::silent(),
        Step::json(r#"{"cmdtype":3,"result":0,"sequence":@SEQ@}"#),
    ]);
    // One scripted session: a redial after the sink error would find no stream and fail.
    let mut printer = p2s!(factory);
    let files = list_card_then_unavailable_internal!(printer, FileKind::Model);
    let [file] = files.as_slice() else {
        panic!("expected one file, got {files:?}");
    };

    let result = printer
        .download_file(file, |_| Err(Error::InvalidArgument("sink full".into())))
        .await;
    assert!(
        matches!(result, Err(Error::InvalidArgument(_))),
        "the sink's error is returned: {result:?}"
    );
    assert!(
        printer.is_file_tunnel_connected(),
        "the cancel keeps the session"
    );
    printer
        .delete_file(file)
        .await
        .expect("delete on the same session, past the cancelled download's frames");

    let seen = requests(server).await;
    assert_eq!(seen[2]["cmdtype"], 4);
    assert_eq!(seen[3]["cmdtype"], TASK_CANCEL, "the rest is cancelled");
    assert_eq!(seen[4]["cmdtype"], 3);
}

#[tokio::test]
async fn test_tunnel_thumbnail_reads_the_thumbnail_member() {
    let video = entry("v.avi", "/media/usb0/timelapse/v.avi", 5, 1000);
    let (factory, server) = serve(vec![
        Step::listing(&format!("[{video}]")),
        Step::unavailable(),
        Step::member(b"JPEG"),
        Step::member(b""),
    ]);
    let mut printer = p2s!(factory);
    let files = list_card_then_unavailable_internal!(printer, FileKind::Timelapse);
    let [file] = files.as_slice() else {
        panic!("expected one file, got {files:?}");
    };

    let mut got = Vec::new();
    let size = printer
        .read_thumbnail(file, |chunk| {
            got.extend_from_slice(chunk);
            Ok(())
        })
        .await
        .expect("tunnel thumbnail");
    let mut delivered = false;
    let missing = printer
        .read_thumbnail(file, |_| {
            delivered = true;
            Ok(())
        })
        .await
        .expect("a missing member is not an error");

    assert_eq!((size, got.as_slice()), (Some(4), &b"JPEG"[..]));
    assert_eq!(missing, None);
    assert!(!delivered);
    let seen = requests(server).await;
    for request in &seen[2..] {
        assert_eq!(request["cmdtype"], 2);
        assert_eq!(
            request["req"]["paths"][0],
            "/media/usb0/timelapse/v.avi#thumbnail"
        );
        assert_eq!(storage_of(request), None);
    }
}

/// Incompressible bytes, so a deflated entry stays long.
fn noise_bytes(len: usize) -> Vec<u8> {
    let mut state = 0x1234_5678u32;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect()
}

/// Lists one `job.3mf` on the card (internal storage unavailable) and returns the client with it.
macro_rules! listed_job {
    ($printer:ident, $file:ident, $server:ident, $steps:expr) => {
        let mut steps = vec![
            Step::listing(&format!(
                "[{}]",
                entry("job.3mf", "/media/usb0/job.3mf", 5, 1000)
            )),
            Step::unavailable(),
        ];
        steps.extend($steps);
        let (factory, $server) = serve(steps);
        let mut $printer = p2s!(factory);
        let files = list_card_then_unavailable_internal!($printer, FileKind::Model);
        let $file = files.into_iter().next().expect("one file");
    };
}

#[tokio::test]
async fn test_tunnel_plate_images_are_three_sub_file_requests() {
    let plate = mock_ftps::test_png(b"plate 2");
    let pick = mock_ftps::test_png(b"pick 2");
    listed_job!(
        printer,
        file,
        server,
        [
            Step::member(&plate),
            // A missing member ends only its own request.
            Step::member(b""),
            Step::member(&pick),
        ]
    );

    let mut buf = vec![0u8; 4096];
    let images = printer
        .read_plate_images(&file, Some(2), &mut buf)
        .await
        .expect("tunnel plate images");

    assert_eq!(images.plate, Some(2));
    assert!(!images.from_file);
    assert_eq!(images.plate_image, Some(plate.as_slice()));
    assert_eq!(images.small_image, None);
    assert_eq!(images.pick_image, Some(pick.as_slice()));
    assert_eq!(images.gcode_plates, None);
    let seen = requests(server).await;
    let paths: Vec<_> = seen[2..]
        .iter()
        .map(|r| {
            assert_eq!(r["cmdtype"], 2);
            r["req"]["paths"].as_array().unwrap().len()
        })
        .collect();
    assert_eq!(paths, [1, 1, 1], "never one request for several members");
    assert_eq!(
        seen[2]["req"]["paths"][0],
        "/media/usb0/job.3mf#Metadata/plate_2.png"
    );
    assert_eq!(
        seen[3]["req"]["paths"][0],
        "/media/usb0/job.3mf#Metadata/plate_2_small.png"
    );
    assert_eq!(
        seen[4]["req"]["paths"][0],
        "/media/usb0/job.3mf#Metadata/pick_2.png"
    );
}

#[tokio::test]
async fn test_tunnel_plate_images_over_the_member_cap_is_an_error() {
    // One byte more than a `SUB_FILE` reply may carry (the cap the image read is held to).
    let plate = vec![0u8; 262_144 + 1];
    listed_job!(printer, file, server, [Step::member(&plate)]);

    let mut buf = vec![0u8; 512 * 1024];
    let result = printer
        .read_plate_images(&file, Some(2), &mut buf)
        .await
        .map(|_| ());

    assert!(result.is_err(), "{result:?}");
    drop(server);
}

#[tokio::test]
async fn test_tunnel_plate_images_too_small_a_buffer_is_an_error() {
    let plate = mock_ftps::test_png(b"plate 2");
    listed_job!(printer, file, server, [Step::member(&plate)]);

    let mut buf = vec![0u8; plate.len() - 1];
    let result = printer
        .read_plate_images(&file, Some(2), &mut buf)
        .await
        .map(|_| ());

    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("plate_2.png") && m.contains(&plate.len().to_string())),
        "{result:?}"
    );
    drop(server);
}

/// A sent file of two plates' images with G-code for plate 2 only, small enough for one duplex.
fn plate_2_file() -> Vec<u8> {
    let mut file = Vec::new();
    mock_ftps::zip_entry(&mut file, "[Content_Types].xml", 8, b"\x8d\x8eK");
    for plate in [1, 2] {
        let image = mock_ftps::test_png(format!("plate {plate}").as_bytes());
        mock_ftps::stored_entry(&mut file, &format!("Metadata/plate_{plate}.png"), &image);
        let small = mock_ftps::test_png(format!("small {plate}").as_bytes());
        mock_ftps::stored_entry(
            &mut file,
            &format!("Metadata/plate_{plate}_small.png"),
            &small,
        );
    }
    for plate in [1, 2] {
        let image = mock_ftps::test_png(format!("pick {plate}").as_bytes());
        mock_ftps::stored_entry(&mut file, &format!("Metadata/pick_{plate}.png"), &image);
    }
    mock_ftps::zip_entry(&mut file, "Metadata/plate_2.gcode.md5", 8, b"md5");
    mock_ftps::zip_entry(&mut file, "Metadata/plate_2.gcode", 8, &[b';'; 2500]);
    file
}

#[tokio::test]
async fn test_tunnel_plate_images_without_a_plate_read_the_front_and_cancel_the_rest() {
    let file_bytes = plate_2_file();
    listed_job!(
        printer,
        file,
        server,
        [Step::download(&file_bytes, 600), Step::silent()]
    );

    let mut buf = vec![0u8; 64 * 1024];
    let images = printer
        .read_plate_images(&file, None, &mut buf)
        .await
        .expect("prefix read");

    assert_eq!(images.plate, Some(2));
    assert!(images.from_file);
    assert_eq!(images.gcode_plates, Some(vec![2]));
    let expected = |name: &str| mock_ftps::test_png(name.as_bytes());
    assert_eq!(images.plate_image, Some(expected("plate 2").as_slice()));
    assert_eq!(images.small_image, Some(expected("small 2").as_slice()));
    assert_eq!(images.pick_image, Some(expected("pick 2").as_slice()));
    assert!(
        printer.is_file_tunnel_connected(),
        "a cancelled stream leaves the session working"
    );
    let seen = requests(server).await;
    assert_eq!(seen[2]["cmdtype"], 4);
    assert_eq!(seen[2]["req"]["path"], "/media/usb0/job.3mf");
    assert_eq!(seen[3]["cmdtype"], TASK_CANCEL, "the rest is cancelled");
}

#[tokio::test]
async fn test_tunnel_front_longer_than_128_kib_still_reads_its_plates_and_images() {
    // Five plates of 30 KB images: a front of 150 KB, past what the tunnel read once held.
    let mut file_bytes = Vec::new();
    mock_ftps::zip_entry(&mut file_bytes, "[Content_Types].xml", 8, b"\x8d\x8eK");
    for plate in 1..=5u8 {
        let image = mock_ftps::test_png(&vec![plate; 30_000]);
        mock_ftps::stored_entry(
            &mut file_bytes,
            &format!("Metadata/plate_{plate}.png"),
            &image,
        );
    }
    mock_ftps::zip_entry(&mut file_bytes, "Metadata/plate_5.gcode.md5", 8, b"md5");
    // G-code behind the front, so the transfer is still running when the list is complete.
    mock_ftps::zip_entry(
        &mut file_bytes,
        "Metadata/plate_5.gcode",
        8,
        &noise_bytes(40_000),
    );
    assert!(file_bytes.len() > 128 * 1024);
    listed_job!(
        printer,
        file,
        server,
        [Step::download(&file_bytes, 4096), Step::silent()]
    );

    let mut buf = vec![0u8; 512 * 1024];
    let images = printer
        .read_plate_images(&file, None, &mut buf)
        .await
        .expect("front read");

    assert_eq!(images.gcode_plates, Some(vec![5]));
    assert_eq!(images.plate, Some(5));
    assert!(images.from_file);
    assert_eq!(
        images.plate_image,
        Some(mock_ftps::test_png(&vec![5u8; 30_000]).as_slice())
    );
    assert!(printer.is_file_tunnel_connected());
    // The mock is still writing frames the cancelled read left unread: closing the session
    // lets it go on to read the cancel.
    printer.disconnect_file_tunnel().await;
    let seen = requests(server).await;
    assert_eq!(seen[3]["cmdtype"], TASK_CANCEL, "the rest is cancelled");
}

#[tokio::test]
async fn test_tunnel_print_dialog_is_a_front_read_and_one_sub_file_per_member() {
    let file_bytes = plate_2_file();
    let slice_info = "<config>\n  <plate>\n    <metadata key=\"index\" value=\"2\"/>\n    \
        <metadata key=\"printer_model_id\" value=\"C12\"/>\n    \
        <filament id=\"1\" tray_info_idx=\"GFA00\" type=\"PLA\" color=\"#FF0000\"/>\n  </plate>\n</config>\n";
    let model_settings = "<config>\n  <plate>\n    <metadata key=\"plater_id\" value=\"2\"/>\n    \
        <metadata key=\"bed_type\" value=\"Default Plate\"/>\n  </plate>\n</config>\n";
    let project_settings = r#"{"curr_bed_type": "Supertack Plate"}"#;
    listed_job!(
        printer,
        file,
        server,
        [
            Step::download(&file_bytes, 600),
            Step::silent(),
            Step::member(slice_info.as_bytes()),
            Step::member(model_settings.as_bytes()),
            Step::member(project_settings.as_bytes()),
        ]
    );

    let mut buf = vec![0u8; 256 * 1024];
    let read = printer
        .read_print_dialog(&file, &mut buf)
        .await
        .expect("dialog");

    assert_eq!(read.gcode_plates, Some(vec![2]));
    assert_eq!(read.sliced_for().unwrap().as_deref(), Some("C12"));
    assert_eq!(read.plate_filaments(2).unwrap().filaments.len(), 1);
    // "Default Plate" follows the project's.
    assert_eq!(
        read.bed_type(2),
        Some(bambino::mqtt::BedType::SupertackPlate)
    );
    // The dialog's default image is the small thumbnail, not `plate_<N>.png`.
    let png = |name: &str| mock_ftps::test_png(name.as_bytes());
    assert_eq!(
        read.image(1, bambino::ftps::project::ImageKind::Small),
        Some(png("small 1").as_slice())
    );
    assert_eq!(
        read.image(2, bambino::ftps::project::ImageKind::Small),
        Some(png("small 2").as_slice())
    );
    assert_eq!(
        read.image(1, bambino::ftps::project::ImageKind::Plate),
        None
    );
    assert!(printer.is_file_tunnel_connected());
    let seen = requests(server).await;
    // The front is downloaded once and cancelled, then one SUB_FILE per member.
    assert_eq!(seen[2]["cmdtype"], 4);
    assert_eq!(seen[3]["cmdtype"], TASK_CANCEL);
    let members: Vec<_> = seen[4..]
        .iter()
        .map(|r| {
            assert_eq!(r["cmdtype"], 2);
            assert_eq!(r["req"]["paths"].as_array().unwrap().len(), 1);
            r["req"]["paths"][0].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        members,
        [
            "/media/usb0/job.3mf#Metadata/slice_info.config",
            "/media/usb0/job.3mf#Metadata/model_settings.config",
            "/media/usb0/job.3mf#Metadata/project_settings.config",
        ]
    );
}

#[tokio::test]
async fn test_tunnel_read_project_without_slice_info_is_not_a_sliced_file() {
    listed_job!(printer, file, server, [Step::member(b"")]);

    let mut buf = vec![0u8; 4096];
    let result = printer
        .read_project(
            &file,
            &bambino::ftps::project::ProjectReadOptions::default().slice_info(),
            &mut buf,
        )
        .await
        .map(|_| ());

    assert!(
        matches!(&result, Err(Error::NotSliced(m)) if m.contains("no Metadata/slice_info.config")),
        "{result:?}"
    );
    drop(server);
}

/// A broker that reports `job.gcode.3mf` running with no plate, as a P1/A1-style push does.
async fn run_broker_reporting_job(mut server: DuplexStream) -> DuplexStream {
    handle_mqtt_handshake(&mut server).await;
    let _pushall = read_publish_payload(&mut server).await;
    ReportPublisher::new(SERIAL)
        .publish(
            &mut server,
            br#"{"print":{"command":"push_status","gcode_state":"RUNNING","gcode_file":"job.gcode.3mf","sequence_id":"1"}}"#,
        )
        .await;
    server
}

/// Runs `job_file()` on a P2S whose tunnel lists `external` and `internal`, and returns the file and the requests.
async fn job_file_over_tunnel(
    external: &[String],
    internal: &[String],
) -> (Option<bambino::client::PrinterFile>, Vec<Value>) {
    let (mqtt_stream, _broker) = spawn_broker(run_broker_reporting_job);
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let (factory, server) = serve(vec![
        Step::listing(&format!("[{}]", external.join(","))),
        Step::listing(&format!("[{}]", internal.join(","))),
    ]);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, factory);
    printer.poll_telemetry().await.expect("gcode_file report");
    let file = printer.job_file().await.expect("job_file");
    (file, requests(server).await)
}

#[tokio::test]
async fn test_job_file_over_the_tunnel_is_the_one_listed_match() {
    let (file, seen) = job_file_over_tunnel(
        &[entry("other.3mf", "/media/usb0/other.3mf", 5, 1)],
        &[entry(
            "job.gcode.3mf",
            "/userdata/model/bbl/job.gcode.3mf",
            7,
            99,
        )],
    )
    .await;

    let file = file.expect("the internal copy is the job's file");
    assert_eq!(file.path(), "/userdata/model/bbl/job.gcode.3mf");
    assert_eq!(file.storage, StorageKind::Internal);
    assert_eq!(file.size, 99);
    assert_eq!(seen[0]["req"]["type"], "model");
    assert_eq!(storage_of(&seen[0]), None);
    assert_eq!(storage_of(&seen[1]), Some("emmc"));
}

#[tokio::test]
async fn test_job_file_over_the_tunnel_is_none_when_the_name_is_listed_twice() {
    let (file, _) = job_file_over_tunnel(
        &[entry("job.gcode.3mf", "/media/usb0/job.gcode.3mf", 5, 1)],
        &[entry(
            "job.gcode.3mf",
            "/userdata/model/bbl/job.gcode.3mf",
            7,
            99,
        )],
    )
    .await;
    assert_eq!(file, None, "two files of the name can't be told apart");

    let (file, _) = job_file_over_tunnel(&[], &[]).await;
    assert_eq!(file, None, "a name nobody lists is not found");
}

/// A broker that reports a `project_file` start echo with `url` for `job.gcode.3mf`, then that file running.
async fn run_broker_reporting_start(mut server: DuplexStream, url: String) -> DuplexStream {
    handle_mqtt_handshake(&mut server).await;
    let _pushall = read_publish_payload(&mut server).await;
    let mut reports = ReportPublisher::new(SERIAL);
    let echo = format!(
        r#"{{"print":{{"command":"project_file","param":"Metadata/plate_1.gcode","file":"job.gcode.3mf","url":"{url}","subtask_name":"job","sequence_id":"20003","reason":"success","result":"success"}}}}"#
    );
    reports.publish(&mut server, echo.as_bytes()).await;
    reports
        .publish(
            &mut server,
            br#"{"print":{"command":"push_status","gcode_state":"RUNNING","gcode_file":"job.gcode.3mf","sequence_id":"1"}}"#,
        )
        .await;
    server
}

/// Runs `job_file()` on a P2S, with no FTPS, that saw a start echo with `url`, against a tunnel running `steps`.
async fn job_file_after_start(
    url: &str,
    steps: Vec<Step>,
) -> (Option<bambino::client::PrinterFile>, Vec<Value>) {
    let url = url.to_owned();
    let (mqtt_stream, _broker) = spawn_broker(move |s| run_broker_reporting_start(s, url));
    let (mqtt_factory, _) = MockDataStreamFactory::with_stream(mqtt_stream);
    let (factory, server) = serve(steps);
    let mut printer = PrinterClient::new(
        DummyTlsConnector,
        mqtt_factory,
        test_identity(PrinterModel::P2S),
    )
    .with_file_tunnel(DummyTlsConnector, factory);
    printer.poll_telemetry().await.expect("start echo");
    printer.poll_telemetry().await.expect("gcode_file report");
    // A second `LIST_INFO` would wait for a reply the script doesn't have.
    let file = tokio::time::timeout(Duration::from_secs(5), printer.job_file())
        .await
        .expect("job_file sent a request the script doesn't expect")
        .expect("job_file");
    (file, requests(server).await)
}

#[tokio::test]
async fn test_job_file_from_a_card_url_without_ftps_looks_the_name_up_through_the_tunnel() {
    // No FTPS configured: the card url can't be confirmed, so the name lookup runs instead of
    // failing `NotConfigured`.
    let (file, seen) = job_file_after_start(
        "ftp://job.gcode.3mf",
        vec![
            Step::listing(&format!(
                "[{}]",
                entry("job.gcode.3mf", "/media/usb0/job.gcode.3mf", 7, 99)
            )),
            Step::unavailable(),
        ],
    )
    .await;

    let file = file.expect("the tunnel-listed card file");
    assert_eq!(file.path(), "/media/usb0/job.gcode.3mf");
    assert_eq!(file.storage, StorageKind::External);
    assert_eq!(seen.len(), 2, "both storages are listed: {seen:?}");
    assert_eq!(storage_of(&seen[0]), None);
    assert_eq!(storage_of(&seen[1]), Some("emmc"));
}

#[tokio::test]
async fn test_job_file_from_an_internal_url_lists_internal_storage_only() {
    for url in [
        "brtc://emmc/job.gcode.3mf",
        "file:///userdata/model/history/job.gcode.3mf",
    ] {
        let (file, seen) = job_file_after_start(
            url,
            vec![Step::listing(&format!(
                "[{},{}]",
                entry(
                    "job.gcode.3mf",
                    "/userdata/model/history/job.gcode.3mf",
                    7,
                    99
                ),
                entry("other.3mf", "/userdata/model/history/other.3mf", 7, 5)
            ))],
        )
        .await;

        let file = file.unwrap_or_else(|| panic!("{url}: the internal copy is the job's file"));
        assert_eq!(
            file.path(),
            "/userdata/model/history/job.gcode.3mf",
            "{url}"
        );
        assert_eq!(file.storage, StorageKind::Internal, "{url}");
        assert_eq!(seen.len(), 1, "{url}: one LIST_INFO, not one per storage");
        assert_eq!(seen[0]["req"]["type"], "model", "{url}");
        assert_eq!(storage_of(&seen[0]), Some("emmc"), "{url}");
    }
}

#[tokio::test]
async fn test_job_file_from_an_internal_url_is_none_when_internal_storage_is_unavailable() {
    let (file, seen) =
        job_file_after_start("brtc://emmc/job.gcode.3mf", vec![Step::unavailable()]).await;
    assert_eq!(file, None);
    assert_eq!(seen.len(), 1);
    assert_eq!(storage_of(&seen[0]), Some("emmc"));
}

/// A `FILE_UPLOAD` init reply asking for 1 KiB chunks from the start.
pub(crate) fn upload_init_reply() -> Step {
    Step::json(r#"{"cmdtype":5,"result":1,"sequence":@SEQ@,"reply":{"chunk_size":1,"offset":0}}"#)
}

/// The upload's one chunk, answered with the final reply.
pub(crate) fn upload_final_reply() -> Step {
    Step::json(r#"{"cmdtype":5,"result":0,"sequence":@SEQ@}"#)
}

/// A `REQUEST_MEDIA_ABILITY` reply listing `storages`, a JSON array.
fn media_ability(storages: &str) -> Step {
    Step::json(&format!(
        r#"{{"cmdtype":7,"result":0,"sequence":@SEQ@,"reply":{{"storage":{storages}}}}}"#
    ))
}

#[tokio::test]
async fn test_upload_storages_reads_internal_storage_from_the_storage_list() {
    let (factory, server) = serve(vec![
        media_ability(r#"["emmc","udisk"]"#),
        media_ability(r#"["udisk"]"#),
    ]);
    let mut printer = p2s!(factory);

    let storages = printer.upload_storages().await.expect("storage list");
    assert!(storages.internal);
    assert_eq!(storages.external, None, "no telemetry yet");
    assert!(storages.accepts(StorageKind::Internal));
    assert!(
        !storages.accepts(StorageKind::External),
        "unknown is not accepted"
    );

    // The session stays open: the second call reuses it.
    let storages = printer.upload_storages().await.expect("storage list");
    assert!(!storages.internal, "no emmc in the list");
    assert!(!storages.accepts(StorageKind::Internal));

    let seen = requests(server).await;
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|r| r["cmdtype"] == 7), "{seen:?}");
}

#[tokio::test]
async fn test_upload_storages_without_the_tunnel() {
    // A chamber-image printer: no internal storage reachable, and nothing dialed.
    let factory = MockDataStreamFactory::empty();
    let dialed = factory.dialed.clone();
    let mut p1s = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S))
        .with_file_tunnel(DummyTlsConnector, factory);
    let storages: UploadStorages = p1s.upload_storages().await.expect("no tunnel to ask");
    assert!(!storages.internal);
    assert!(dialed.lock().await.is_empty());

    // A printer that serves the tunnel, with it not configured: an error, not a guess.
    let mut unconfigured =
        PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S));
    let result = unconfigured.upload_storages().await;
    assert!(matches!(result, Err(Error::NotConfigured(_))), "{result:?}");

    // A failed connect is returned too.
    let mut printer = p2s!(MockDataStreamFactory::empty());
    let result = printer.upload_storages().await;
    assert!(matches!(result, Err(Error::Network(_))), "{result:?}");
}

#[tokio::test]
async fn test_upload_to_internal_storage_goes_over_the_tunnel_and_finds_the_file() {
    let (factory, server) = serve(vec![
        upload_init_reply(),
        upload_final_reply(),
        Step::listing(&format!(
            "[{},{}]",
            entry("old.3mf", "/userdata/model/history/old.3mf", 1, 3),
            entry(
                "job.3mf",
                "/userdata/model/history/job.3mf",
                1_700_000_100,
                3
            )
        )),
    ]);
    let mut printer = p2s!(factory);

    let file = printer
        .upload_file(
            StorageKind::Internal,
            "job.3mf",
            &b"abc"[..],
            ModelCheck::Skip,
        )
        .await
        .expect("internal upload");

    assert_eq!(file.name, "job.3mf");
    assert_eq!(file.path(), "/userdata/model/history/job.3mf");
    assert_eq!(file.storage, StorageKind::Internal);
    assert_eq!(file.modified, FileTime::Unix(1_700_000_100));
    assert_eq!(file.size, 3);
    let seen = requests(server).await;
    assert_eq!(seen[0]["cmdtype"], 5);
    assert_eq!(seen[0]["req"]["storage"], "emmc");
    assert_eq!(seen[0]["req"]["path"], "job.3mf");
    assert_eq!(seen[0]["req"]["total"], 3);
    assert_eq!(seen[1]["cmdtype"], 5, "the chunk");
    assert_eq!(seen[2]["cmdtype"], 1);
    assert_eq!(seen[2]["req"]["type"], "model");
    assert_eq!(storage_of(&seen[2]), Some("emmc"));
}

#[tokio::test]
async fn test_upload_to_internal_storage_without_a_unique_listing_is_addressed_by_name() {
    // The listing doesn't name the file: the H2C ring may already have evicted it, or the
    // listing failed. Either way the upload itself succeeded.
    let (factory, _server) = serve(vec![
        upload_init_reply(),
        upload_final_reply(),
        Step::listing("[]"),
    ]);
    let mut printer = p2s!(factory);

    let file = printer
        .upload_file(
            StorageKind::Internal,
            "job.3mf",
            &b"abc"[..],
            ModelCheck::Skip,
        )
        .await
        .expect("internal upload");

    assert_eq!(file.name, "job.3mf");
    assert_eq!(file.path(), "job.3mf", "no path: addressed by name");
    assert_eq!(file.storage, StorageKind::Internal);
    assert_eq!(file.modified, FileTime::Unknown);
    assert_eq!(file.size, 3, "the source's length");
}

#[tokio::test]
async fn test_upload_to_internal_storage_is_refused_without_dialing() {
    // A chamber-image printer's port 6000 is its camera server: no tunnel, no dial.
    let factory = MockDataStreamFactory::empty();
    let dialed = factory.dialed.clone();
    let mut p1s = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S))
        .with_file_tunnel(DummyTlsConnector, factory);
    let result = p1s
        .upload_file(
            StorageKind::Internal,
            "job.3mf",
            &b"abc"[..],
            ModelCheck::Skip,
        )
        .await;
    assert!(matches!(result, Err(Error::NotConfigured(_))), "{result:?}");
    assert!(dialed.lock().await.is_empty());

    // A printer that serves the tunnel, with it not configured.
    let mut unconfigured =
        PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S));
    let result = unconfigured
        .upload_file(
            StorageKind::Internal,
            "job.3mf",
            &b"abc"[..],
            ModelCheck::Skip,
        )
        .await;
    assert!(matches!(result, Err(Error::NotConfigured(_))), "{result:?}");
}

#[tokio::test]
async fn test_upload_to_internal_storage_returns_a_failed_connect_and_checks_the_model_first() {
    // No FTPS fallback: FTPS can't reach internal storage.
    let mut printer = p2s!(MockDataStreamFactory::empty());
    let result = printer
        .upload_file(
            StorageKind::Internal,
            "job.3mf",
            &b"abc"[..],
            ModelCheck::Skip,
        )
        .await;
    assert!(matches!(result, Err(Error::Network(_))), "{result:?}");

    // The model check runs before any route: bytes that aren't a `.3mf` are refused by it.
    let factory = MockDataStreamFactory::empty();
    let dialed = factory.dialed.clone();
    let mut printer = p2s!(factory);
    let result = printer
        .upload_file(
            StorageKind::Internal,
            "job.3mf",
            &b"abc"[..],
            ModelCheck::Enforce,
        )
        .await;
    assert!(
        result.is_err() && !matches!(result, Err(Error::Network(_) | Error::NotConfigured(_))),
        "{result:?}"
    );
    assert!(dialed.lock().await.is_empty());
}

#[tokio::test]
async fn test_tunnel_read_stopped_by_its_caller_cancels_and_keeps_the_session() {
    let file_bytes = plate_2_file();
    let slice_info = "<config>\n  <plate>\n    <metadata key=\"index\" value=\"2\"/>\n    \
        <metadata key=\"printer_model_id\" value=\"C12\"/>\n  </plate>\n</config>\n";
    listed_job!(
        printer,
        file,
        server,
        [
            Step::download(&file_bytes, 600),
            Step::silent(),
            Step::member(slice_info.as_bytes()),
        ]
    );

    let mut reports = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let result = printer
        .read_project_with_progress(
            &file,
            &bambino::ftps::project::ProjectReadOptions::default().gcode_plates(),
            &mut buf,
            |read| {
                reports.push(read);
                core::ops::ControlFlow::Break(())
            },
        )
        .await
        .map(|_| ());

    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    // One report, for the first fragment: the stop came before the G-code list was settled.
    assert_eq!(reports, [600]);
    assert!(
        printer.is_file_tunnel_connected(),
        "the cancel keeps the session"
    );
    // The next read on the same session works, past the cancelled download's late frames.
    let read = printer
        .read_project(
            &file,
            &bambino::ftps::project::ProjectReadOptions::default().slice_info(),
            &mut buf,
        )
        .await
        .expect("the next read");
    assert_eq!(read.slice_info_text(), Some(slice_info));
    let seen = requests(server).await;
    assert_eq!(seen[2]["cmdtype"], 4);
    assert_eq!(seen[3]["cmdtype"], TASK_CANCEL, "the rest is cancelled");
    assert_eq!(seen[4]["cmdtype"], 2);
}

#[tokio::test]
async fn test_tunnel_list_files_sends_the_label_for_its_storage() {
    let cases = [
        (FileKind::Model, StorageKind::External, None),
        (FileKind::Model, StorageKind::Internal, Some("emmc")),
        (FileKind::Timelapse, StorageKind::Internal, Some("internal")),
    ];
    let steps = cases
        .iter()
        .map(|_| {
            Step::listing(&format!(
                "[{}]",
                entry("a.3mf", "/x/a.3mf", 1_700_000_000, 10)
            ))
        })
        .collect();
    let (factory, server) = serve(steps);
    let mut printer = p2s!(factory);

    for (kind, storage, _) in cases {
        let files = printer
            .tunnel_list_files(kind, storage)
            .await
            .expect("tunnel listing");
        let [file] = files.as_slice() else {
            panic!("expected one file, got {files:?}");
        };
        assert_eq!(file.storage, storage);
        assert_eq!(file.path(), "/x/a.3mf");
        assert_eq!(file.modified, FileTime::Unix(1_700_000_000));
    }

    let seen = requests(server).await;
    assert_eq!(seen.len(), 3, "one LIST_INFO per call");
    for (request, (kind, _, label)) in seen.iter().zip(cases) {
        assert_eq!(request["cmdtype"], 1);
        let kind = match kind {
            FileKind::Model => "model",
            _ => "timelapse",
        };
        assert_eq!(request["req"]["type"], kind);
        assert_eq!(storage_of(request), label);
    }
}

#[tokio::test]
async fn test_tunnel_list_files_reports_17_as_an_error_and_keeps_the_session() {
    let (factory, server) = serve(vec![
        Step::unavailable(),
        Step::listing(&format!("[{}]", entry("b.3mf", "/userdata/b.3mf", 0, 1))),
    ]);
    let mut printer = p2s!(factory);

    let result = printer
        .tunnel_list_files(FileKind::Model, StorageKind::Internal)
        .await;
    assert!(
        matches!(
            result,
            Err(Error::TunnelReply {
                result: STORAGE_UNAVAILABLE,
                ..
            })
        ),
        "{result:?}"
    );
    assert!(printer.is_file_tunnel_connected(), "17 keeps the session");

    let files = printer
        .tunnel_list_files(FileKind::Model, StorageKind::Internal)
        .await
        .expect("the same session lists next");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].modified, FileTime::Unknown);
    assert_eq!(requests(server).await.len(), 2);
}

#[tokio::test]
async fn test_tunnel_list_files_refuses_without_dialing_or_ftps() {
    // A chamber-image printer's port 6000 is its camera server: no tunnel, no dial.
    let factory = MockDataStreamFactory::empty();
    let dialed = factory.dialed.clone();
    let mut p1s = PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P1S))
        .with_file_tunnel(DummyTlsConnector, factory);
    let result = p1s
        .tunnel_list_files(FileKind::Model, StorageKind::External)
        .await;
    assert!(matches!(result, Err(Error::ModelMismatch(_))), "{result:?}");
    assert!(dialed.lock().await.is_empty());
    assert!(!p1s.is_ftps_connected());

    // A printer that serves the tunnel, with it not configured.
    let mut unconfigured =
        PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S));
    let result = unconfigured
        .tunnel_list_files(FileKind::Model, StorageKind::Internal)
        .await;
    assert!(matches!(result, Err(Error::NotConfigured(_))), "{result:?}");
}

#[tokio::test]
async fn test_tunnel_list_files_each_matches_the_collecting_form() {
    let listed = format!(
        "[{},{}]",
        entry("a.3mf", "/media/usb0/a.3mf", 5, 1),
        entry("b.3mf", "/media/usb0/sub/b.3mf", 6, 2)
    );
    let (factory, server) = serve(vec![Step::listing(&listed), Step::listing(&listed)]);
    let mut printer = p2s!(factory);

    let collected = printer
        .tunnel_list_files(FileKind::Model, StorageKind::External)
        .await
        .expect("collecting form");
    let mut streamed = Vec::new();
    printer
        .tunnel_list_files_each(FileKind::Model, StorageKind::External, |file| {
            streamed.push(file);
        })
        .await
        .expect("each form");

    let paths = |files: &[bambino::client::PrinterFile]| {
        files
            .iter()
            .map(|f| f.path().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        paths(&collected),
        ["/media/usb0/a.3mf", "/media/usb0/sub/b.3mf"]
    );
    assert_eq!(paths(&collected), paths(&streamed));
    assert_eq!(requests(server).await.len(), 2);
}

// ---- `with_tunnel_reads_of_card_files` (#787) ----

/// The `result` a `SUB_FILE` reply carries for a missing file or member on an X2D, with `size` 0.
const MISSING_AS_14: &str = r#"{"cmdtype":2,"result":14,"sequence":@SEQ@,"reply":{"size":0}}"#;

/// The `LIST` line for an FTPS card file.
fn card_line(name: &str, size: usize) -> Vec<u8> {
    format!("-rw-r--r--    1 1000     1000    {size:>8} Jun 17  2025 {name}\r\n").into_bytes()
}

/// An FTPS factory whose one session runs `steps`, and the task that returns once they have run.
async fn ftps_session(steps: Vec<FtpStep>) -> (MockDataStreamFactory, JoinHandle<()>) {
    let factory = MockDataStreamFactory::empty();
    let container = factory.active_stream.clone();
    let (client_control, server_control) = tokio::io::duplex(8192);
    *container.lock().await = Some(bambino::io::TokioIo::new(client_control));
    let script = tokio::spawn(mock_ftps::run_script(server_control, container, steps));
    (factory, script)
}

/// A `model` client with the tunnel on `tunnel`, FTPS on `ftps`, and the card-file routing set to `on`.
macro_rules! routed_client {
    ($model:expr, $tunnel:expr, $ftps:expr, $on:expr) => {
        PrinterClient::new(DummyTls, DummyFactory, test_identity($model))
            .with_file_tunnel(DummyTlsConnector, $tunnel)
            .with_ftps(DummyTlsConnector, $ftps)
            .with_ftps_allow_unverified_tls_1_2(true)
            .with_tunnel_reads_of_card_files($on)
    };
}

/// The one file `$folder`'s FTPS listing shows, as a [`bambino::client::PrinterFile`].
///
/// The tunnel is opened first, so the listing's time overlay leaves it open for the read that
/// follows (it closes only a session it opened itself). A model the tunnel refuses stays closed.
macro_rules! listed_card_file {
    ($printer:expr, $folder:expr) => {
        match {
            let _ = $printer.connect_file_tunnel().await;
            &mut $printer
        }
        .list_folder($folder)
        .await
        .expect("FTPS listing")
        .entries
        .into_iter()
        .next()
        .expect("one entry")
        {
            bambino::client::FolderEntry::File(file) => file,
            other => panic!("expected a file, got {other:?}"),
        }
    };
}

/// A minimal `.3mf` in the slicers' order, holding `slice_info`.
fn card_three_mf(slice_info: &str) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        !data.iter().fold(!0u32, |mut crc, &b| {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
            crc
        })
    }
    fn entry(out: &mut Vec<u8>, name: &str, raw: &[u8]) {
        out.extend_from_slice(b"PK\x03\x04\x14\x00\x08\x08\x00\x00");
        out.extend_from_slice(&[0; 16]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(raw);
        out.extend_from_slice(b"PK\x07\x08");
        out.extend_from_slice(&crc32(raw).to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    }
    let mut out = Vec::new();
    entry(&mut out, "[Content_Types].xml", b"<Types/>");
    entry(&mut out, "Metadata/plate_1.gcode", b"G1 X0\n");
    entry(
        &mut out,
        "Metadata/slice_info.config",
        slice_info.as_bytes(),
    );
    entry(&mut out, "Metadata/model_settings.config", b"<config/>");
    out.extend_from_slice(b"PK\x01\x02");
    out.extend_from_slice(&[0; 42]);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 18]);
    out
}

const CARD_SLICE_INFO: &str = "<config>\n  <plate>\n    <metadata key=\"index\" value=\"1\"/>\n    \
    <metadata key=\"printer_model_id\" value=\"O1D\"/>\n  </plate>\n</config>\n";

#[tokio::test]
async fn test_card_file_read_over_the_tunnel_probes_the_built_path_and_skips_ftps_data() {
    let (ftps, ftps_script) = ftps_session(vec![FtpStep::List(
        "/cache".into(),
        card_line("x.3mf", 1000),
    )])
    .await;
    let (tunnel, server) = serve(vec![
        Step::unavailable(),
        Step::unavailable(),
        Step::member(b"<Types/>"),
        Step::member(CARD_SLICE_INFO.as_bytes()),
    ]);
    let mut printer = routed_client!(PrinterModel::H2D, tunnel, ftps, true);
    let file = listed_card_file!(printer, "/cache");
    assert_eq!(file.path(), "/cache/x.3mf");

    let mut buf = vec![0u8; 8192];
    let text = printer
        .read_slice_info(&file, &mut buf)
        .await
        .expect("tunnel read");

    assert_eq!(text, CARD_SLICE_INFO);
    // No RETR was scripted: an FTPS data transfer would have found the session over.
    ftps_script.await.expect("FTPS script");
    let seen = requests(server).await;
    // The listing's two time requests (#786) come first.
    assert!(seen[..2].iter().all(|r| r["cmdtype"] == 1));
    let paths: Vec<_> = seen
        .iter()
        .skip(2)
        .map(|r| {
            assert_eq!(r["cmdtype"], 2);
            r["req"]["paths"][0].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        paths,
        [
            "/media/usb0/cache/x.3mf#[Content_Types].xml",
            "/media/usb0/cache/x.3mf#Metadata/slice_info.config",
        ]
    );
}

#[tokio::test]
async fn test_card_file_read_falls_back_to_ftps_when_the_probe_answers_14() {
    let three_mf = card_three_mf(CARD_SLICE_INFO);
    let (ftps, ftps_script) = ftps_session(vec![
        FtpStep::List("/cache".into(), card_line("x.3mf", three_mf.len())),
        FtpStep::RetrStopped("/cache/x.3mf".into(), three_mf),
    ])
    .await;
    let (tunnel, server) = serve(vec![
        Step::unavailable(),
        Step::unavailable(),
        Step::json(MISSING_AS_14),
    ]);
    let mut printer = routed_client!(PrinterModel::H2D, tunnel, ftps, true);
    let file = listed_card_file!(printer, "/cache");

    let mut buf = vec![0u8; 8192];
    let text = printer
        .read_slice_info(&file, &mut buf)
        .await
        .expect("FTPS fallback");

    assert_eq!(text, CARD_SLICE_INFO);
    ftps_script.await.expect("FTPS script");
    let seen = requests(server).await;
    assert_eq!(seen.len(), 3, "two listing requests, then only the probe");
    assert_eq!(
        seen[2]["req"]["paths"][0],
        "/media/usb0/cache/x.3mf#[Content_Types].xml"
    );
    assert!(printer.is_file_tunnel_connected(), "14 leaves the session");
}

#[tokio::test]
async fn test_card_thumbnail_is_the_tunnel_member_of_the_built_path() {
    let (ftps, ftps_script) = ftps_session(vec![FtpStep::List(
        "/timelapse".into(),
        card_line("v.mp4", 1000),
    )])
    .await;
    let (tunnel, server) = serve(vec![
        Step::unavailable(),
        Step::unavailable(),
        Step::member(b"JPEG"),
    ]);
    let mut printer = routed_client!(PrinterModel::H2D, tunnel, ftps, true);
    let file = listed_card_file!(printer, "/timelapse");

    let mut got = Vec::new();
    let size = printer
        .read_thumbnail(&file, |chunk| {
            got.extend_from_slice(chunk);
            Ok(())
        })
        .await
        .expect("tunnel thumbnail");

    assert_eq!((size, got.as_slice()), (Some(4), &b"JPEG"[..]));
    ftps_script.await.expect("FTPS script");
    let seen = requests(server).await;
    assert_eq!(seen.len(), 3);
    assert_eq!(
        seen[2]["req"]["paths"][0],
        "/media/usb0/timelapse/v.mp4#thumbnail"
    );
}

#[tokio::test]
async fn test_card_thumbnail_falls_back_to_the_ftps_cover_on_14() {
    let (ftps, ftps_script) = ftps_session(vec![
        FtpStep::List("/timelapse".into(), card_line("v.mp4", 1000)),
        FtpStep::Retr("/timelapse/thumbnail/v.jpg".into(), b"FTPSJPEG".to_vec()),
        FtpStep::expect("SIZE /timelapse/thumbnail/v.jpg", "213 8"),
    ])
    .await;
    let (tunnel, server) = serve(vec![
        Step::unavailable(),
        Step::unavailable(),
        Step::json(MISSING_AS_14),
    ]);
    let mut printer = routed_client!(PrinterModel::H2D, tunnel, ftps, true);
    let file = listed_card_file!(printer, "/timelapse");

    let mut got = Vec::new();
    let size = printer
        .read_thumbnail(&file, |chunk| {
            got.extend_from_slice(chunk);
            Ok(())
        })
        .await
        .expect("FTPS cover");

    assert_eq!((size, got.as_slice()), (Some(8), &b"FTPSJPEG"[..]));
    ftps_script.await.expect("FTPS script");
    let seen = requests(server).await;
    assert_eq!(
        seen[2]["req"]["paths"][0],
        "/media/usb0/timelapse/v.mp4#thumbnail"
    );
}

/// Reads a cover over FTPS on `model` with the option `on`, and returns how many times the read (not the listing) dialed the tunnel.
async fn card_cover_dials(model: PrinterModel, on: bool) -> usize {
    let (ftps, ftps_script) = ftps_session(vec![
        FtpStep::List("/timelapse".into(), card_line("v.mp4", 1000)),
        FtpStep::Retr("/timelapse/thumbnail/v.jpg".into(), b"FTPSJPEG".to_vec()),
        FtpStep::expect("SIZE /timelapse/thumbnail/v.jpg", "213 8"),
    ])
    .await;
    let tunnel = MockDataStreamFactory::empty();
    let dialed = tunnel.dialed.clone();
    let mut printer = routed_client!(model, tunnel, ftps, on);
    let file = listed_card_file!(printer, "/timelapse");
    // A card-mount model's listing dials the tunnel for times (#786); count after it.
    let after_listing = dialed.lock().await.len();

    let mut got = Vec::new();
    printer
        .read_thumbnail(&file, |chunk| {
            got.extend_from_slice(chunk);
            Ok(())
        })
        .await
        .expect("FTPS cover");

    assert_eq!(got, b"FTPSJPEG");
    ftps_script.await.expect("FTPS script");
    dialed.lock().await.len() - after_listing
}

#[tokio::test]
async fn test_card_reads_stay_on_ftps_with_the_option_off() {
    assert_eq!(card_cover_dials(PrinterModel::H2D, false).await, 0);
}

#[tokio::test]
async fn test_card_reads_stay_on_ftps_on_a_model_without_a_card_mount() {
    assert_eq!(card_cover_dials(PrinterModel::P2S, true).await, 0);
}

// ---- `list_folder` times from the tunnel (#786) ----

/// A card folder of `LIST` lines: two files and a folder, all dated with an explicit year.
fn overlay_lines() -> Vec<u8> {
    let mut lines = card_line("a.3mf", 1000);
    lines.extend(card_line("b.3mf", 2000));
    lines.extend_from_slice(b"drwxr-xr-x    2 1000     1000         4096 Jun 17  2025 sub\r\n");
    lines
}

/// The `(name, modified)` of each entry of a folder listing.
fn times_of(entries: &[bambino::client::FolderEntry]) -> Vec<(String, FileTime)> {
    entries
        .iter()
        .map(|entry| match entry {
            bambino::client::FolderEntry::File(f) => (f.name.clone(), f.modified),
            bambino::client::FolderEntry::Folder(f) => (f.name.clone(), f.modified),
            other => panic!("unexpected entry {other:?}"),
        })
        .collect()
}

/// Lists `/cache` on an H2D whose tunnel runs `steps`, and returns the entries' times and the tunnel's requests.
async fn overlay_listing(steps: Vec<Step>) -> (Vec<(String, FileTime)>, Vec<Value>) {
    let (ftps, ftps_script) =
        ftps_session(vec![FtpStep::List("/cache".into(), overlay_lines())]).await;
    let (tunnel, server) = serve(steps);
    let mut printer = routed_client!(PrinterModel::H2D, tunnel, ftps, false);
    let listing = printer.list_folder("/cache").await.expect("listing");
    // The overlay opened the tunnel, so it closed it before the `LIST`: on an ESP32-C6 a third
    // TLS session beside FTPS's two doesn't fit.
    assert!(!printer.is_file_tunnel_connected());
    ftps_script.await.expect("FTPS script");
    (times_of(&listing.entries), requests(server).await)
}

fn is_ftps_calendar(time: FileTime) -> bool {
    matches!(
        time,
        FileTime::Calendar {
            year_inferred: false,
            ..
        }
    )
}

#[tokio::test]
async fn test_folder_listing_takes_the_tunnel_time_for_a_matched_file_only() {
    let model = format!(
        "[{}]",
        entry("a.3mf", "/media/usb0/cache/a.3mf", 1_750_000_000, 1000)
    );
    // A folder's own path in the tunnel list must not touch the folder entry.
    let timelapse = format!(
        "[{}]",
        entry("sub", "/media/usb0/cache/sub", 1_700_000_000, 0)
    );
    let (times, seen) =
        overlay_listing(vec![Step::listing(&model), Step::listing(&timelapse)]).await;

    assert_eq!(
        times[0],
        ("a.3mf".to_owned(), FileTime::Unix(1_750_000_000))
    );
    assert!(
        is_ftps_calendar(times[1].1),
        "unmatched keeps FTPS: {times:?}"
    );
    assert_eq!(times[2].0, "sub");
    assert!(is_ftps_calendar(times[2].1), "a folder is never overlaid");
    assert_eq!(seen.len(), 2);
    assert!(
        seen.iter()
            .all(|r| r["cmdtype"] == 1 && storage_of(r).is_none())
    );
}

#[tokio::test]
async fn test_folder_listing_ignores_a_tunnel_time_of_zero() {
    let model = format!("[{}]", entry("a.3mf", "/media/usb0/cache/a.3mf", 0, 1000));
    let (times, _) = overlay_listing(vec![Step::listing(&model), Step::listing("[]")]).await;

    assert!(is_ftps_calendar(times[0].1), "{times:?}");
}

#[tokio::test]
async fn test_folder_listing_keeps_ftps_times_when_the_tunnel_answers_17() {
    let (times, seen) = overlay_listing(vec![Step::unavailable(), Step::unavailable()]).await;

    assert_eq!(times.len(), 3);
    assert!(times.iter().all(|(_, t)| is_ftps_calendar(*t)), "{times:?}");
    assert_eq!(seen.len(), 2, "both kinds were asked");
}

#[tokio::test]
async fn test_folder_listing_keeps_ftps_times_when_the_tunnel_cannot_connect() {
    let (ftps, ftps_script) =
        ftps_session(vec![FtpStep::List("/cache".into(), overlay_lines())]).await;
    let tunnel = MockDataStreamFactory::empty();
    let dialed = tunnel.dialed.clone();
    let mut printer = routed_client!(PrinterModel::H2D, tunnel, ftps, false);

    let listing = printer.list_folder("/cache").await.expect("listing");

    let times = times_of(&listing.entries);
    assert!(times.iter().all(|(_, t)| is_ftps_calendar(*t)), "{times:?}");
    assert_eq!(dialed.lock().await.len(), 1);
    ftps_script.await.expect("FTPS script");
}

#[tokio::test]
async fn test_folder_listing_makes_no_tunnel_dial_without_a_card_mount() {
    let (ftps, ftps_script) =
        ftps_session(vec![FtpStep::List("/cache".into(), overlay_lines())]).await;
    let tunnel = MockDataStreamFactory::empty();
    let dialed = tunnel.dialed.clone();
    let mut printer = routed_client!(PrinterModel::P2S, tunnel, ftps, false);

    let listing = printer.list_folder("/cache").await.expect("listing");

    let times = times_of(&listing.entries);
    assert!(times.iter().all(|(_, t)| is_ftps_calendar(*t)), "{times:?}");
    assert!(dialed.lock().await.is_empty());
    ftps_script.await.expect("FTPS script");
}
