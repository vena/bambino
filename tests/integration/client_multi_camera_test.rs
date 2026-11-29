//! # Multi-camera commands (#705)
//!
//! Wire payloads and client-side refusals of `set_liveview_camera` and `set_camera_recording`.

use bambino::error::Error;
use bambino::models::PrinterModel;

use crate::common::client::{SERIAL, connect_idle_client, with_broker};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake, read_publish_payload};

/// `print.ipcam` as in ha-bambulab's H3C capture, with a second live-view camera added.
const IPCAM_REPORT: &[u8] = br#"{"print":{"ipcam":{
    "cam_present":[1,4],
    "current_liveview":4,
    "enable_record_cams":[4],
    "support_liveview_cams":[4,5],
    "support_record_cams":[4]
}}}"#;

#[tokio::test]
async fn test_multi_camera_commands_refused_before_the_lists_are_reported() {
    let (mut client, broker) = connect_idle_client(PrinterModel::H3C).await;
    assert!(matches!(
        client.set_liveview_camera(4).await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.set_camera_recording(4, true).await,
        Err(Error::InvalidState(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_multi_camera_commands_refuse_unreported_ids() {
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::H3C, |mut s| async move {
        let mut reports = ReportPublisher::new(SERIAL);
        handle_mqtt_handshake(&mut s).await;
        reports.publish(&mut s, IPCAM_REPORT).await;
    })
    .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert!(matches!(
        client.set_liveview_camera(9).await,
        Err(Error::InvalidArgument(_))
    ));
    // Camera 5 can be shown but cannot record.
    assert!(matches!(
        client.set_camera_recording(5, true).await,
        Err(Error::InvalidArgument(_))
    ));
    drop(client);
    broker.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_multi_camera_command_payloads() {
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::H3C, |mut s| async move {
        let mut reports = ReportPublisher::new(SERIAL);
        handle_mqtt_handshake(&mut s).await;
        reports.publish(&mut s, IPCAM_REPORT).await;
        let json = read_publish_payload(&mut s).await;
        assert!(json.get("print").is_none());
        assert_eq!(json["camera"]["command"], "change_liveview_cam_idx");
        assert_eq!(json["camera"]["camera_id"], 5);
        assert_eq!(json["camera"]["peer_name"], "studio");
        assert_eq!(json["camera"]["version"], 1);
        let json = read_publish_payload(&mut s).await;
        assert_eq!(json["camera"]["command"], "ipcam_record_set");
        assert_eq!(json["camera"]["camera_id"], 4);
        assert_eq!(json["camera"]["control"], "disable");
        let json = read_publish_payload(&mut s).await;
        assert_eq!(json["camera"]["command"], "ipcam_record_set");
        assert!(json["camera"].get("camera_id").is_none());
        assert_eq!(json["camera"]["control"], "enable");
    })
    .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    client
        .set_liveview_camera(5)
        .await
        .expect("a reported camera is accepted");
    client
        .set_camera_recording(4, false)
        .await
        .expect("a recording-capable camera is accepted");
    client
        .set_camera_recording_all(true)
        .await
        .expect("the whole-printer form has no guard");
    broker.await.expect("broker task panicked");
}
