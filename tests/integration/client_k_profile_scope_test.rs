//! # `k_profile_scope` against cached telemetry
//!
//! The report shapes are built from BambuStudio's parsers (`ParseAmsInfo`, `DevNozzleSystemParser`)
//! and the field layouts in `reference/`, not from a Filament Track Switch capture, which no
//! hardware here could produce.

use bambino::error::Error;
use bambino::models::PrinterModel;
use bambino::types::telemetry::NozzleFlow;

use crate::common::client::{SERIAL, with_broker};
use crate::common::mock_mqtt::{ReportPublisher, handle_mqtt_handshake};

const TRAY: &str = r#"{"id":"1","tray_info_idx":"GFA01","tray_type":"PLA","state":11}"#;
const EMPTY_TRAY: &str = r#"{"id":"2","tray_info_idx":"","tray_type":"","state":9}"#;

macro_rules! scoped_client {
    ($model:expr, $frame:expr) => {{
        let frame: String = $frame;
        let (mut client, broker_task) =
            with_broker(SERIAL, $model, |mut server_stream| async move {
                let mut reports = ReportPublisher::new(SERIAL);
                handle_mqtt_handshake(&mut server_stream).await;
                reports.publish(&mut server_stream, frame.as_bytes()).await;
                server_stream
            })
            .await;
        client.poll_telemetry().await.expect("poll_telemetry");
        (client, broker_task)
    }};
}

fn frame(print_extra: &str, device: &str) -> String {
    format!(r#"{{"print":{{"command":"push_status"{print_extra}}}{device}}}"#)
}

#[tokio::test]
async fn test_no_report_yet_says_to_poll() {
    let (client, _broker) = scoped_client!(PrinterModel::P1S, frame("", ""));
    let err = client.k_profile_scope(0, 1).unwrap_err();
    assert!(
        matches!(&err, Error::InvalidState(m) if m.contains("poll")),
        "{err:?}"
    );
}

#[tokio::test]
async fn test_single_nozzle_legacy_field_matches_legacy_nozzle() {
    let ams = format!(
        r#","nozzle_diameter":"0.4","ams":{{"ams":[{{"id":"0","tray":[{TRAY},{EMPTY_TRAY}]}}]}}"#
    );
    let (client, _broker) = scoped_client!(PrinterModel::P1S, frame(&ams, ""));
    let scope = client.k_profile_scope(0, 1).expect("scope");
    assert_eq!(scope.filament_id, "GFA01");
    assert_eq!(
        Some(scope.nozzle_diameter.as_str()),
        client.telemetry().legacy_nozzle().0
    );
    assert_eq!(scope.extruder_id, None);

    let err = client.k_profile_scope(0, 2).unwrap_err();
    assert!(matches!(err, Error::InvalidState(_)), "{err:?}");
    let err = client.k_profile_scope(9, 0).unwrap_err();
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");
}

#[tokio::test]
async fn test_single_nozzle_with_per_nozzle_entries_only() {
    let ams = format!(r#","ams":{{"ams":[{{"id":"0","tray":[{TRAY}]}}]}}"#);
    let device = r#","device":{"nozzle":{"info":[{"id":0,"diameter":0.6,"type":"HS00"}]}}"#;
    let (client, _broker) = scoped_client!(PrinterModel::P1S, frame(&ams, device));
    assert_eq!(client.telemetry().legacy_nozzle().0, None);
    let scope = client.k_profile_scope(0, 1).expect("scope");
    assert_eq!(scope.nozzle_diameter, "0.6");
}

const H2D_DEVICE: &str = r#","device":{
    "extruder":{"state":530,"info":[{"id":0,"hnow":0},{"id":1,"hnow":1}]},
    "nozzle":{"exist":3,"info":[
        {"id":0,"diameter":0.4,"type":"HS00"},
        {"id":1,"diameter":0.6,"type":"HH01"}]}}"#;

#[tokio::test]
async fn test_dual_nozzle_slots_resolve_per_extruder_and_external_spools() {
    // Unit 0 on the right extruder (info extruder nibble 0), unit 1 on the left.
    let ams = format!(
        r#","aux":"0","fun":"0","ams":{{"ams":[
            {{"id":"0","info":"001","tray":[{TRAY}]}},
            {{"id":"1","info":"101","tray":[{TRAY}]}}]}},
        "vir_slot":[
            {{"id":"254","tray_info_idx":"GFB00","tray_type":"PETG"}},
            {{"id":"255","tray_info_idx":"GFB01","tray_type":"PLA"}}]"#
    );
    let (client, _broker) = scoped_client!(PrinterModel::H2D, frame(&ams, H2D_DEVICE));

    let right = client.k_profile_scope(0, 1).expect("right");
    assert_eq!(
        (right.nozzle_diameter.as_str(), right.extruder_id),
        ("0.4", Some(0))
    );
    assert_eq!(right.nozzle_flow, Some(NozzleFlow::Standard));
    let left = client.k_profile_scope(1, 1).expect("left");
    assert_eq!(
        (left.nozzle_diameter.as_str(), left.extruder_id),
        ("0.6", Some(1))
    );
    assert_eq!(left.nozzle_flow, Some(NozzleFlow::HighFlow));

    let ext_left = client.k_profile_scope(254, 0).expect("ext left");
    assert_eq!(ext_left.filament_id, "GFB00");
    assert_eq!(ext_left.nozzle_diameter, "0.6");
    let ext_right = client.k_profile_scope(255, 0).expect("ext right");
    assert_eq!(ext_right.filament_id, "GFB01");
    assert_eq!(ext_right.nozzle_diameter, "0.4");
}

#[tokio::test]
async fn test_unit_behind_a_filament_track_switch_cannot_be_scoped() {
    // aux bit 29: switch installed. Extruder 0xE, bind_switch_in 1.
    let ams = format!(
        r#","aux":"20000000","fun":"0","ams":{{"ams":[{{"id":"0","info":"1000E01","tray":[{TRAY}]}}]}}"#
    );
    let (client, _broker) = scoped_client!(PrinterModel::H2D, frame(&ams, H2D_DEVICE));
    let err = client.k_profile_scope(0, 1).unwrap_err();
    assert!(
        matches!(&err, Error::InvalidState(m) if m.contains("Filament Track Switch")),
        "{err:?}"
    );
}

#[tokio::test]
async fn test_ams_lite_on_a2l_accepts_both_spellings() {
    let ams =
        format!(r#","nozzle_diameter":"0.4","ams":{{"ams":[{{"id":"16","tray":[{TRAY}]}}]}}"#);
    let (client, _broker) = scoped_client!(PrinterModel::A2L, frame(&ams, ""));
    for id in [6, 16] {
        let scope = client
            .k_profile_scope(id, 1)
            .unwrap_or_else(|e| panic!("k_profile_scope({id}): {e:?}"));
        assert_eq!(scope.nozzle_diameter, "0.4", "{id}");
    }
}
