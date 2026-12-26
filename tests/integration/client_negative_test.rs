//! # Client Coordinator — Negative / Failure Path Tests
//!
//! Split from `client_test.rs` (see issue #35).

use bambino::ams::LoadExtruderRequirement;
use bambino::client::{
    AckExpectation, CalibrationOption, CommandOutcome, PrintSpeed, PrintStatus, SEQUENCE_ID_FLOOR,
    TelemetryEvent,
};
use bambino::diagnostics::{ExtrusionCaliGetResponse, KProfileEntry};
use bambino::error::Error;
use bambino::models::PrinterModel;
use bambino::mqtt::commands::{FilamentSpec, TrayFilamentDetails};
use bambino::mqtt::{BedType, CalibrationMode, MQTT_ZOMBIE_TIMEOUT_SECS, PrintJobConfig};
use bambino::quirks::Support;
use bambino::types::telemetry::AmsUnitModel;
use bambino::types::{DryBlockReason, DryingMaterial};

use bambino::io::TokioIo;
use tokio::io::DuplexStream;
use tokio::task::JoinHandle;

use crate::common::client::{
    SERIAL, TestClient, connect_idle_client, with_broker, with_broker_sized,
};
use crate::common::mock_mqtt::{
    ReportPublisher, handle_mqtt_handshake, read_gcode_param, read_packet, read_publish_payload,
};

// ============================================================================
// Negative / Failure Path Tests
// ============================================================================

#[tokio::test]
async fn test_set_nozzle_temperature_validates_nozzle_id() {
    // Single-nozzle model: nozzle_id 1 must be rejected.
    let (mut client_p1s, broker_task_p1s) = connect_idle_client(PrinterModel::P1S).await;
    assert!(matches!(
        client_p1s.set_nozzle_temperature(1, 220).await,
        Err(Error::ModelMismatch(_))
    ));
    broker_task_p1s.await.expect("P1S broker task panicked");

    // IDEX model: nozzle_id 1 (secondary carriage) must be accepted.
    let (mut client_h2d, broker_task_h2d) = with_broker(
        SERIAL,
        PrinterModel::H2D,
        |mut server_stream_h2d| async move {
            handle_mqtt_handshake(&mut server_stream_h2d).await;
            assert_eq!(
                read_gcode_param(&mut server_stream_h2d).await,
                "M104 T1 S220\n"
            );
        },
    )
    .await;
    client_h2d
        .set_nozzle_temperature(1, 220)
        .await
        .expect("IDEX secondary nozzle should be accepted");
    broker_task_h2d.await.expect("H2D broker task panicked");
}

/// Nozzle 0 goes out with no `T` word on a one-extruder model, which an H3C needs (#800).
#[tokio::test]
async fn test_set_nozzle_temperature_omits_t_on_one_extruder() {
    for (model, nozzle_id, expected) in [
        (PrinterModel::P1S, 0, "M104 S220\n"),
        (PrinterModel::H3C, 0, "M104 S220\n"),
        (PrinterModel::P3C, 0, "M104 S220\n"),
        (PrinterModel::H3C, 16, "M104 T16 S220\n"),
        (PrinterModel::H2D, 0, "M104 T0 S220\n"),
        (PrinterModel::H2C, 0, "M104 T0 S220\n"),
    ] {
        let (mut client, broker_task) =
            with_broker(SERIAL, model, move |mut server_stream| async move {
                handle_mqtt_handshake(&mut server_stream).await;
                assert_eq!(
                    read_gcode_param(&mut server_stream).await,
                    expected,
                    "{model:?} nozzle {nozzle_id}"
                );
            })
            .await;
        client
            .set_nozzle_temperature(nozzle_id, 220)
            .await
            .expect("set_nozzle_temperature failed");
        broker_task.await.expect("Broker task panicked");
    }
}

#[tokio::test]
async fn test_in_flight_saturation() {
    let (mut client, _broker_task) = with_broker_sized(
        1_048_576,
        SERIAL,
        PrinterModel::P1S,
        |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            // Read and discard all incoming PUBLISH packets without sending PUBACKs
            while read_packet(&mut server_stream).await.is_ok() {}
        },
    )
    .await;

    // Fill the in-flight queue to capacity (200 commands)
    for i in 0..200 {
        client
            .send_gcode("G28")
            .await
            .unwrap_or_else(|e| panic!("Command {} should succeed but got: {:?}", i, e));
    }

    // The 201st command must be rejected due to in-flight saturation
    let err = client.send_gcode("G28").await;
    assert!(
        matches!(err, Err(Error::Backpressure)),
        "Expected Backpressure on command 201 (MqttClient::publish_command's documented \
         in-flight-saturation response). It must not be a timeout: saturation doesn't clear on \
         its own, so a caller's retry-on-timeout policy would spin forever. Got {:?}",
        err
    );
}

#[tokio::test]
async fn test_connection_drop_during_operation() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            // Drop the server stream immediately after handshake
            drop(server_stream);
        })
        .await;

    broker_task.await.expect("Broker task panicked");

    // After the server stream is dropped, publish attempts should fail with a network error
    let result = client.send_gcode("G28").await;
    assert!(
        result.is_err(),
        "Expected network error after connection drop"
    );
    assert!(
        matches!(result, Err(Error::Network(_))),
        "Expected Error::Network, got {:?}",
        result
    );
}

// Print Job, Speed, Calibration, Error Clear & LED Tests

#[tokio::test]
async fn test_start_print_wire_payload() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            publish_ready_report(&mut server_stream, SERIAL).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "project_file");
            assert_eq!(json["print"]["file"], "job.3mf");
            assert_eq!(json["print"]["param"], "Metadata/plate_1.gcode");
            assert_eq!(json["print"]["subtask_name"], "Test Print");
            assert_eq!(json["print"]["bed_type"], "textured_plate");
            assert_eq!(json["print"]["url"], "ftp://job.3mf");
            assert_eq!(json["print"]["use_ams"], false);
            assert_eq!(json["print"]["ams_mapping"], "");
            assert_eq!(json["print"]["bed_leveling"], true);
            // Defaults to false on every model, matching BambuStudio (#375).
            assert_eq!(json["print"]["vibration_cali"], false);
            // Off unless the caller turns it on, on every model (#806).
            assert_eq!(json["print"]["timelapse"], false);
            assert_eq!(json["print"]["layer_inspect"], true);
            // P1S: single nozzle → nozzle_offset_cali forced to 0
            assert_eq!(json["print"]["nozzle_offset_cali"], 0);
            // PrintJobConfig::new() defaults run_flow_calibration to true (README-documented
            // default), which from_config() serializes as extrude_cali_flag: 1.
            assert_eq!(json["print"]["extrude_cali_flag"], 1);
            // flow_cali/profile_id/project_id/task_id, previously missing entirely.
            // subtask_id/project_id/task_id all share one value (see ProjectFilePayload's
            // project_id doc comment for why).
            assert_eq!(json["print"]["flow_cali"], true);
            assert_eq!(json["print"]["profile_id"], "0");
            let subtask_id = json["print"]["subtask_id"].clone();
            assert_eq!(json["print"]["project_id"], subtask_id);
            assert_eq!(json["print"]["task_id"], subtask_id);
            // No `subtask_id` was set, so the shared value is the request's sequence id (#725).
            assert_eq!(json["print"]["subtask_id"], json["print"]["sequence_id"]);
            // Unset PA profile switch: the key is left off, as before #620.
            assert!(json["print"].get("extrude_cali_manual_mode").is_none());
        })
        .await;
    client.poll_telemetry().await.expect("ready report");

    let config = PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode")
        .subtask_name("Test Print")
        .bed_type(BedType::TexturedPeiPlate)
        .external_spool()
        .model_unchecked();
    client
        .start_print(&config)
        .await
        .expect("start_print failed");

    broker_task.await.expect("Broker task panicked");
}

/// A P1S sends no `fun2`, so the per-job PA profile switch is refused before anything is sent.
#[tokio::test]
async fn test_start_print_refuses_pa_profile_sharing_without_support() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;
    let config = PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode").pa_profile_sharing(true);
    assert!(matches!(
        client.start_print(&config).await,
        Err(Error::ModelMismatch(_))
    ));
    // P1 has no flow dynamics calibration option, so Auto is refused too.
    let config = PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode")
        .flow_calibration(CalibrationMode::Auto);
    assert!(matches!(
        client.start_print(&config).await,
        Err(Error::ModelMismatch(_))
    ));
    assert_nothing_published(&mut broker_task.await.expect("P1S broker task panicked")).await;
}

fn model_job() -> PrintJobConfig {
    PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode").external_spool()
}

/// A `push_status` with what `start_print`'s routing check reads: unit 0 with trays 0 and 1, the single-nozzle external spool and the dual-nozzle ones.
pub(crate) const READY_REPORT: &[u8] = br#"{"print":{"command":"push_status","sequence_id":"1","ams":{"ams":[{"id":"0","tray":[{"id":"0"},{"id":"1"}]}]},"vt_tray":{"id":"254"},"vir_slot":[{"id":"254"},{"id":"255"}]}}"#;

/// Publishes [`READY_REPORT`] on `serial`'s report topic and reads the client's PUBACK.
pub(crate) async fn publish_ready_report(server: &mut DuplexStream, serial: &str) {
    ReportPublisher::new(serial)
        .publish(server, READY_REPORT)
        .await;
}

/// Asserts that nothing is waiting on the broker's end of the stream, i.e. the client published nothing.
pub(crate) async fn assert_nothing_published(server: &mut DuplexStream) {
    let read =
        tokio::time::timeout(std::time::Duration::from_millis(100), read_packet(server)).await;
    assert!(read.is_err(), "the client published something: {read:?}");
}

/// [`connect_idle_client`], after the broker published [`READY_REPORT`] and the client polled it.
async fn connect_ready_client(
    model: PrinterModel,
) -> (TestClient<TokioIo<DuplexStream>>, JoinHandle<DuplexStream>) {
    let (mut client, broker) = with_broker(SERIAL, model, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        publish_ready_report(&mut server, SERIAL).await;
        server
    })
    .await;
    client.poll_telemetry().await.expect("ready report");
    (client, broker)
}

/// A file with no recorded model, one sliced for another model, or a config that never says, is refused with nothing published (#657).
#[tokio::test]
async fn test_start_print_refuses_a_file_for_another_model_without_publishing() {
    let (mut client, broker_task) = connect_ready_client(PrinterModel::P1S).await;
    // An A1 file on a P1S, the incident.
    let a1_file = model_job().sliced_for(Some("N2S".to_string()));
    let refused = client.start_print(&a1_file).await;
    assert!(
        matches!(&refused, Err(Error::ModelMismatch(m)) if m.contains("N2S") && m.contains("P1S")),
        "{refused:?}"
    );
    // A sliced file known to carry no id.
    let no_id = model_job().sliced_for(None);
    assert!(matches!(
        client.start_print(&no_id).await,
        Err(Error::ModelMismatch(_))
    ));
    // A config that never said what the file was sliced for is looked up on the printer. This
    // client has no FTPS backend (and a P1S has no file tunnel), so that lookup fails and the
    // start is refused; the lookup succeeding is covered in `client_slice_info_test.rs`.
    let refused = client.start_print(&model_job()).await;
    assert!(
        matches!(&refused, Err(Error::ModelMismatch(m))
            if m.contains("through FTPS failed") && m.contains("with_ftps()")),
        "{refused:?}"
    );
    assert_nothing_published(&mut broker_task.await.expect("P1S broker task panicked")).await;
}

/// Compatible and overridden models publish the `project_file`.
///
/// A `NotSupplied` config whose printer-side lookup succeeds is in `client_slice_info_test.rs`
/// (`test_start_print_on_a_p1s_reads_the_card_file_and_accepts_its_own_model`).
#[tokio::test]
async fn test_start_print_sends_for_compatible_and_unchecked_models() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            publish_ready_report(&mut server_stream, SERIAL).await;
            for _ in 0..3 {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "project_file");
            }
        })
        .await;
    client.poll_telemetry().await.expect("ready report");
    for config in [
        // X1 Carbon file on a P1S: BambuStudio lists them as compatible.
        model_job().sliced_for(Some("BL-P001".to_string())),
        model_job().sliced_for(Some("C12".to_string())),
        // Explicit override, even for the incident's file.
        model_job()
            .sliced_for(Some("N2S".to_string()))
            .model_unchecked(),
    ] {
        client.start_print(&config).await.expect("start_print");
    }
    broker_task.await.expect("Broker task panicked");
}

/// The PA capability answers follow the printer's report, and a supported switch reaches the wire.
///
/// **Synthetic report:** no capture in this repo carries `support_flow_calibration` or a set
/// `fun2` bit 3. `fun2` `"8"` sets bit 3 only.
#[tokio::test]
async fn test_pa_capabilities_follow_report_and_gate_the_job_field() {
    let (mut client, broker_task) = with_broker(
        "094000000000000",
        PrinterModel::H2D,
        |mut server_stream| async move {
            let mut reports = ReportPublisher::new("094000000000000");
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"fun2":"8","cali_version":3,"support_flow_calibration":true,"ams":{"ams":[]},"vir_slot":[{"id":"254"},{"id":"255"}]}}"#,
                )
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "project_file");
            assert_eq!(json["print"]["extrude_cali_manual_mode"], 1);
            assert_eq!(json["print"]["extrude_cali_flag"], 2);
        },
    )
    .await;
    let caps = client.telemetry().capabilities();
    assert_eq!(caps.pa_mode_support(), Support::Assumed(false));
    assert_eq!(caps.pa_calibration_support(), Support::Assumed(false));
    assert_eq!(caps.k_profile_selection_support(), Support::Assumed(false));

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    let caps = client.telemetry().capabilities();
    assert_eq!(caps.pa_mode_support(), Support::Reported(true));
    assert_eq!(caps.pa_calibration_support(), Support::Reported(true));
    assert_eq!(caps.k_profile_selection_support(), Support::Reported(true));
    assert_eq!(caps.pa_calibration_auto_support(), Support::Inferred(true));

    let config = PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode")
        .external_spool()
        .flow_calibration(CalibrationMode::Auto)
        .pa_profile_sharing(false)
        .model_unchecked();
    client
        .start_print(&config)
        .await
        .expect("a printer reporting fun2 bit 3 must accept the PA profile switch");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_start_print_single_nozzle_overrides_nozzle_offset_off() {
    // Regression: the quirk was consulted only inside `unwrap_or_else`, so an explicit
    // `.nozzle_offset_calibration(true)` sailed past the single-nozzle hardware gate and
    // serialized `nozzle_offset_cali: 1` to a printer with no second carriage. The quirk is a
    // hard ceiling, not a default.

    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            publish_ready_report(&mut server_stream, SERIAL).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["nozzle_offset_cali"], 0);
        })
        .await;
    client.poll_telemetry().await.expect("ready report");

    let config = PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode")
        .external_spool()
        .nozzle_offset_calibration(true)
        .model_unchecked();
    client
        .start_print(&config)
        .await
        .expect("start_print failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_set_print_speed_all_levels() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            for (expected_param, label) in [
                ("1", "Silent"),
                ("2", "Standard"),
                ("3", "Sport"),
                ("4", "Ludicrous"),
            ] {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(
                    json["print"]["command"], "print_speed",
                    "Failed on {}",
                    label
                );
                assert_eq!(
                    json["print"]["param"], expected_param,
                    "Failed on {}",
                    label
                );
            }
        })
        .await;

    for level in [
        PrintSpeed::Silent,
        PrintSpeed::Standard,
        PrintSpeed::Sport,
        PrintSpeed::Ludicrous,
    ] {
        client
            .set_print_speed(level)
            .await
            .expect("set_print_speed failed");
    }

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_skip_objects_wire_payload() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "skip_objects");
            assert_eq!(json["print"]["obj_list"], serde_json::json!([0, 3, 7]));
        })
        .await;

    client
        .skip_objects(vec![0, 3, 7])
        .await
        .expect("skip_objects failed");

    broker_task.await.expect("Broker task panicked");
}

/// Issue #251: the firmware acks every option bit as `"success"` and silently queues nothing
/// for a routine it doesn't run, so `effective == 0` is the only thing stopping a calibration
/// request that runs nothing from being reported as success (closed #229). Nothing tested it.
#[tokio::test]
async fn test_start_calibration_rejects_a_fully_unsupported_request_without_publishing() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            // The rejected calibration must never reach the wire, so the *first* frame the broker
            // sees has to be the follow-up command issued below.
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(
                json["print"]["command"], "clean_print_error",
                "a fully-unsupported calibration request must publish nothing at all"
            );
        })
        .await;

    // The P1S mask is 0b0000_1110; neither NOZZLE_HEIGHT (16) nor HEATBED_THERMAL (32) is in it.
    let result = client
        .start_calibration(CalibrationOption::NOZZLE_HEIGHT | CalibrationOption::HEATBED_THERMAL)
        .await;
    assert!(
        matches!(result, Err(Error::ModelMismatch(_))),
        "expected ModelMismatch when no requested routine is supported, got {result:?}"
    );

    client
        .clear_print_error()
        .await
        .expect("clear_print_error failed");

    broker_task.await.expect("Broker task panicked");
}

/// Issue #251, the other branch: a partially-supported request is deliberately *not* an error —
/// it proceeds with the supported bits only, so a caller that ORs in every flag defensively
/// still gets the routines the model runs.
#[tokio::test]
async fn test_start_calibration_publishes_only_the_supported_bits() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "calibration");
            // BED_LEVELING (2) survives; NOZZLE_HEIGHT (16) is masked off for the P1S.
            assert_eq!(json["print"]["option"], 2);
        })
        .await;

    client
        .start_calibration(CalibrationOption::BED_LEVELING | CalibrationOption::NOZZLE_HEIGHT)
        .await
        .expect("a partially-supported calibration request must still run");

    broker_task.await.expect("Broker task panicked");
}

// AMS Control Tests

// Issue #253: `preheat_chamber` coordinates the airduct flap with the chamber heater and had
// no coverage of any of its four branches — including the reset-to-cooling case, whose absence
// would leave a PLA job inheriting the previous ABS job's heating flap.

#[tokio::test]
async fn test_preheat_chamber_sets_heating_flap_then_target_on_a_flap_and_heater_model() {
    let (mut client, broker_task) = with_broker(
        "09400000000000",
        PrinterModel::H2D,
        |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            // The flap must be sealed *before* the target is raised: its default cooling position
            // actively vents the chamber, so a heat request with the flap left cooling never
            // converges.
            let flap = read_publish_payload(&mut server_stream).await;
            assert_eq!(flap["print"]["command"], "set_airduct");
            assert_eq!(flap["print"]["modeId"], 1); // Heating

            assert_eq!(read_gcode_param(&mut server_stream).await, "M141 S50\n");
        },
    )
    .await;

    client
        .preheat_chamber(50)
        .await
        .expect("preheat_chamber failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_preheat_chamber_resets_the_flap_to_cooling_on_a_zero_target() {
    let (mut client, broker_task) = with_broker(
        "09400000000000",
        PrinterModel::H2D,
        |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let flap = read_publish_payload(&mut server_stream).await;
            assert_eq!(flap["print"]["command"], "set_airduct");
            assert_eq!(
                flap["print"]["modeId"], 0,
                "a zero target must reset the flap to cooling — the flap persists across jobs"
            );

            assert_eq!(read_gcode_param(&mut server_stream).await, "M141 S0\n");
        },
    )
    .await;

    client
        .preheat_chamber(0)
        .await
        .expect("preheat_chamber failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_preheat_chamber_on_a_flap_only_model_stops_after_the_flap() {
    let (mut client, broker_task) = with_broker(
        "N7000000000000",
        PrinterModel::P2S,
        |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            // A P2S has the flap but no active chamber heater, so "stop venting for cooling" is
            // actionable while `M141` is not — and must not be sent.
            let flap = read_publish_payload(&mut server_stream).await;
            assert_eq!(flap["print"]["command"], "set_airduct");
            assert_eq!(flap["print"]["modeId"], 0);

            let next = read_publish_payload(&mut server_stream).await;
            assert_eq!(
                next["print"]["command"], "clean_print_error",
                "no M141 may follow the flap command on a heaterless model"
            );
        },
    )
    .await;

    client
        .preheat_chamber(0)
        .await
        .expect("preheat_chamber failed");
    client
        .clear_print_error()
        .await
        .expect("clear_print_error failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_preheat_chamber_on_a_flap_only_model_rejects_heat_without_touching_the_flap() {
    let (mut client, broker_task) = with_broker(
        "N7000000000000",
        PrinterModel::P2S,
        |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            // The caller wanted heat this model cannot make; the flap is left alone, so the first
            // frame on the wire is the follow-up command.
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "clean_print_error");
        },
    )
    .await;

    let result = client.preheat_chamber(50).await;
    assert!(
        matches!(result, Err(Error::ModelMismatch(_))),
        "a heat request on a heaterless model must fail, got {result:?}"
    );

    client
        .clear_print_error()
        .await
        .expect("clear_print_error failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_change_filament_derives_target_for_nonzero_ams_unit() {
    // For any standard AMS unit other than 0, target is the flat global tray ID
    // (ams_id*4 + slot_id), not slot_id — ams_id 0 previously masked this since the two
    // values coincide there.

    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["ams_id"], 1);
            assert_eq!(json["print"]["slot_id"], 2);
            assert_eq!(json["print"]["target"], 6); // 1*4 + 2, not 2
        })
        .await;

    client
        .change_filament(1, 2, -1, -1, None)
        .await
        .expect("change_filament failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_change_filament_derives_target_for_external_spool() {
    // An external-spool load's target is the ams_id itself (255), not slot_id
    // (254) — the reference doc's worked examples for this case were previously wrong too.

    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["ams_id"], 255);
            assert_eq!(json["print"]["slot_id"], 254);
            assert_eq!(json["print"]["target"], 255);
        })
        .await;

    client
        .change_filament(255, 254, -1, -1, None)
        .await
        .expect("change_filament failed");

    broker_task.await.expect("Broker task panicked");
}

/// Issue #252: `slot_id == 254` is the external-spool load sentinel and is only meaningful
/// against an external-spool `ams_id`. The earlier `ams_id >= 16` form also admitted the AMS-HT
/// bus range 128..=135, where a pair like `(130, 254)` derived a correct `target` but shipped a
/// nonsensical slot to real hardware (closed #9). Every existing test used `(255, 254)`.
#[tokio::test]
async fn test_change_filament_rejects_external_spool_sentinel_on_an_ams_ht_bus_id() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    let result = client.change_filament(130, 254, -1, -1, None).await;
    assert!(
        matches!(result, Err(Error::InvalidArgument(_))),
        "slot_id 254 against an AMS-HT bus id must be rejected, got {result:?}"
    );

    broker_task.await.expect("Broker task panicked");
}

/// A report with `aux` bit 29 set (Filament Track Switch installed) and one AMS whose `info` is
/// the given hex string.
fn fila_switch_snapshot(unit_info: &str) -> Vec<u8> {
    format!(
        r#"{{"print":{{"aux":"20000000","ams":{{"ams":[{{"id":"0","info":"{unit_info}","tray":[]}}]}}}}}}"#
    )
    .into_bytes()
}

/// Issue #710: with a switch installed and every AMS on an inlet, a load without `extruder_id`
/// is refused before publishing (the firmware would discard it), a load naming the hotend goes
/// out, and an unload still needs none.
#[tokio::test]
async fn test_change_filament_requires_extruder_id_behind_a_filament_track_switch() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // Extruder 0xE, bind_switch_in 1 (In-A).
            reports
                .publish(&mut server_stream, &fila_switch_snapshot("1000E01"))
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["slot_id"], 1);
            assert_eq!(json["print"]["extruder_id"], 1);

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["slot_id"], 255);
            assert!(json["print"].get("extruder_id").is_none(), "{json}");
        })
        .await;

    assert_eq!(
        client.telemetry().load_extruder_requirement(),
        LoadExtruderRequirement::Unknown
    );
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert_eq!(client.telemetry().filament_switch_installed(), Some(true));
    assert_eq!(
        client.telemetry().load_extruder_requirement(),
        LoadExtruderRequirement::Required
    );

    let err = client
        .change_filament(0, 1, -1, -1, None)
        .await
        .expect_err("a load without extruder_id must be refused");
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");
    let err = client
        .change_filament(255, 254, -1, -1, None)
        .await
        .expect_err("an external-spool load without extruder_id must be refused too");
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");

    client
        .change_filament(0, 1, -1, -1, Some(1))
        .await
        .expect("a load naming its hotend must publish");
    client
        .change_filament(0, 255, -1, -1, None)
        .await
        .expect("an unload needs no extruder_id");

    broker_task.await.expect("Broker task panicked");
}

/// Issue #710: a switch installed with an AMS not bound to an inlet refuses every load, as
/// BambuStudio's `DevFilaSwitch::IsReady` does, even one naming its hotend.
#[tokio::test]
async fn test_change_filament_refuses_loads_while_the_filament_track_switch_is_not_set_up() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // Extruder 0xE, bind_switch_in 0xF: not bound.
            reports
                .publish(&mut server_stream, &fila_switch_snapshot("F000E01"))
                .await;
            server_stream
        })
        .await;

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert_eq!(
        client.telemetry().load_extruder_requirement(),
        LoadExtruderRequirement::SwitchNotSetUp
    );
    let err = client
        .change_filament(0, 1, -1, -1, Some(0))
        .await
        .expect_err("no load while the switch is not set up");
    assert!(matches!(err, Error::InvalidState(_)), "{err:?}");

    // Refused before any publish.
    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

#[tokio::test]
async fn test_drying_lifecycle_wire_payload() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json_start = read_publish_payload(&mut server_stream).await;
            assert_eq!(json_start["print"]["command"], "ams_filament_drying");
            assert_eq!(json_start["print"]["ams_id"], 128);
            assert_eq!(json_start["print"]["mode"], 1);
            assert_eq!(json_start["print"]["temp"], 55);
            assert_eq!(json_start["print"]["duration"], 8);
            assert_eq!(json_start["print"]["filament"], "PA-CF");
            assert_eq!(json_start["print"]["rotate_tray"], true);
            assert_eq!(json_start["print"]["cooling_temp"], 20);

            let json_stop = read_publish_payload(&mut server_stream).await;
            assert_eq!(json_stop["print"]["command"], "ams_filament_drying");
            assert_eq!(json_stop["print"]["mode"], 0);
        })
        .await;

    client
        .dry(128)
        .temp(55)
        .duration_hours(8)
        .humidity(0)
        .rotate_tray(true)
        .cooling_temp(20)
        .filament("PA-CF")
        .send()
        .await
        .expect("start_drying failed");
    client.stop_drying(128).await.expect("stop_drying failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_start_drying_rejects_temperature_outside_ams_unit_range() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::X1E).await;

    // No AMS snapshot has been polled, so the unit-model gate passes through and the range
    // falls back to the `ams_id`-derived one: 45-85 for an AMS-HT address, 45-65 otherwise.
    // Out-of-range is rejected at both ends rather than clamped — silently rewriting a
    // caller's 0°C into the 45°C floor would start a heating cycle nobody asked for.
    for (ams_id, temp) in [(128, 200), (128, 20), (0, 200), (0, 20), (0, 0)] {
        let err = client
            .dry(ams_id)
            .temp(temp)
            .duration_hours(8)
            .send()
            .await
            .expect_err("start_drying must reject an out-of-range temperature");
        assert!(
            matches!(err, Error::InvalidArgument(_)),
            "ams_id {ams_id} temp {temp} gave {err:?}"
        );
    }

    // 85°C is in range for an AMS-HT but out of range for a standard-AMS address.
    let err = client
        .dry(0)
        .temp(85)
        .duration_hours(8)
        .send()
        .await
        .expect_err("85°C must be rejected at a standard-AMS address");
    assert!(matches!(err, Error::InvalidArgument(_)));

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

/// Both duration limits are sent as given, on each kind of address (#899).
#[tokio::test]
async fn test_start_drying_sends_the_duration_limits() {
    let cycles = [(0, 1), (0, 72), (128, 1), (128, 72)];
    let (mut client, broker_task) = with_broker(
        SERIAL,
        PrinterModel::X1E,
        move |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            for (ams_id, hours) in cycles {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "ams_filament_drying");
                assert_eq!(json["print"]["ams_id"], ams_id);
                assert_eq!(json["print"]["duration"], hours);
            }
        },
    )
    .await;
    for (ams_id, hours) in cycles {
        client
            .dry(ams_id)
            .temp(55)
            .duration_hours(hours)
            .send()
            .await
            .unwrap_or_else(|e| panic!("ams_id {ams_id}, {hours} h: {e:?}"));
    }
    broker_task.await.expect("Broker task panicked");
}

/// A duration outside the range is refused, not clamped, and ahead of the unit's own reasons (#899).
#[tokio::test]
async fn test_start_drying_rejects_duration_outside_the_range() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    &dry_reasons_snapshot(&[(0, Some("[2]"))]),
                )
                .await;
            server_stream
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    // Unit 0 reports a reason; 128 is unobserved.
    for (ams_id, hours) in [(0, 0), (0, 73), (128, 0), (128, 73), (128, 200)] {
        let err = client
            .dry(ams_id)
            .temp(55)
            .duration_hours(hours)
            .send()
            .await
            .expect_err("an out-of-range duration must be refused");
        assert!(
            matches!(&err, Error::InvalidArgument(m) if m.contains("duration")),
            "ams_id {ams_id}, {hours} h gave {err:?}"
        );
    }
    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

/// Builds an AMS telemetry report with one unit at `id`, its type in `info` bits 0-3.
///
/// `fun2`, when given, rides along in the same frame.
fn ams_snapshot(id: &str, info: &str, fun2: Option<&str>) -> Vec<u8> {
    let fun2 = fun2.map_or(String::new(), |f| format!(r#""fun2":"{f}","#));
    format!(
        r#"{{"print":{{{fun2}"ams":{{"ams":[{{"id":"{id}","temp":"25","humidity":"4","info":"{info}"}}]}}}}}}"#
    )
    .into_bytes()
}

/// A synthetic AMS 3H report: unit `32`, type nibble `6`, zone 0 of two slots and zone 1 of seven.
///
/// The shape follows the H3C capture's `zone_info` (a two-slot zone and the rest); the values are
/// made up. `zones` false omits `zone_info` entirely.
fn ams_3h_snapshot(zones: bool) -> Vec<u8> {
    let zone_info = if zones {
        r#","zone_info":[{"zone_id":0,"zone_slots":[5,7]},{"zone_id":1,"zone_slots":[0,1,2,3,4,6,8]}]"#
    } else {
        ""
    };
    format!(
        r#"{{"print":{{"ams":{{"ams":[{{"id":"32","temp":"25","humidity":"4","info":"6"{zone_info}}}]}}}}}}"#
    )
    .into_bytes()
}

/// A start on an observed AMS 3H names its zone, and a zone with two slots is accepted.
#[tokio::test]
async fn test_start_drying_on_ams_3h_accepts_a_two_slot_zone() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, &ams_3h_snapshot(true))
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_filament_drying");
            assert_eq!(json["print"]["ams_id"], 32);
            assert_eq!(json["print"]["zone_id"], 0);
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    client
        .dry(32)
        .with_zone(0)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect("a two-slot zone of an observed AMS 3H must dry");

    broker_task.await.expect("Broker task panicked");
}

/// `.material()` on an AMS 3H reads that unit's own columns: PLA is 55 °C there, with a 65 °C
/// softening temperature as the wire `cooling_temp` (the AMS 2 Pro's are 45 and 50).
#[tokio::test]
async fn test_dry_builder_material_on_ams_3h() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, &ams_3h_snapshot(true))
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["temp"], 55);
            assert_eq!(json["print"]["duration"], 12);
            assert_eq!(json["print"]["cooling_temp"], 65);
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    client
        .dry(32)
        .material(DryingMaterial::Pla, AmsUnitModel::Ams3H)
        .send()
        .await
        .expect("material() must supply the AMS 3H's values");

    broker_task.await.expect("Broker task panicked");
}

/// A zone with seven slots cannot dry, and a zone id nothing reported is refused.
#[tokio::test]
async fn test_start_drying_on_ams_3h_refuses_non_drying_and_unknown_zones() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, &ams_3h_snapshot(true))
                .await;
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    let err = client
        .dry(32)
        .with_zone(1)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect_err("a seven-slot zone cannot dry");
    assert!(matches!(err, Error::ModelMismatch(_)), "{err:?}");

    let err = client
        .dry(32)
        .with_zone(7)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect_err("zone 7 was never reported");
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");

    // BambuStudio's `ams_limits` bounds an AMS 3H zone to 45-85°C.
    for temp in [44, 86] {
        let err = client
            .dry(32)
            .with_zone(0)
            .temp(temp)
            .duration_hours(8)
            .send()
            .await
            .expect_err("outside the AMS 3H's 45-85°C range");
        assert!(matches!(err, Error::InvalidArgument(_)), "{temp}: {err:?}");
    }

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

/// Without reported zones an AMS 3H start is refused rather than sent blind, observed or not.
#[tokio::test]
async fn test_start_drying_on_ams_3h_refuses_until_zones_are_reported() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, &ams_3h_snapshot(false))
                .await;
            server_stream
        })
        .await;
    // Nothing observed yet: unit 32 is still gated.
    let err = client
        .dry(32)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect_err("an unobserved AMS 3H has no zones to check");
    assert!(matches!(err, Error::ModelMismatch(_)), "{err:?}");

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    let err = client
        .dry(32)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect_err("an AMS 3H reporting no zones must be refused");
    assert!(matches!(err, Error::ModelMismatch(_)), "{err:?}");

    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

/// One AMS 2 Pro per `(id, dry_sf_reason)` pair; `None` omits the field.
fn dry_reasons_snapshot(units: &[(u8, Option<&str>)]) -> Vec<u8> {
    let units = units
        .iter()
        .map(|(id, reasons)| {
            let reasons = reasons.map_or(String::new(), |r| format!(r#","dry_sf_reason":{r}"#));
            format!(r#"{{"id":"{id}","info":"3"{reasons}}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(r#"{{"print":{{"ams":{{"ams":[{units}]}}}}}}"#).into_bytes()
}

/// A start is refused, and not published, while the unit reports a reason it won't dry (#898).
#[tokio::test]
async fn test_start_drying_refused_while_the_unit_reports_a_reason() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // The second report omits the field, which keeps the cached reasons.
            for reasons in [Some("[2,8]"), None] {
                reports
                    .publish(&mut server_stream, &dry_reasons_snapshot(&[(0, reasons)]))
                    .await;
            }
            server_stream
        })
        .await;
    for _ in 0..2 {
        client
            .poll_telemetry()
            .await
            .expect("poll_telemetry failed");
        let err = client
            .dry(0)
            .temp(55)
            .duration_hours(8)
            .send()
            .await
            .expect_err("a unit reporting reasons must be refused");
        // The one that needs the user, not the first.
        assert!(
            matches!(
                err,
                Error::DryingBlocked(DryBlockReason::ExternalPowerRequired)
            ),
            "{err:?}"
        );
    }
    // A refusal that can't clear is reported first.
    let err = client
        .dry(0)
        .temp(200)
        .duration_hours(8)
        .send()
        .await
        .expect_err("200°C is out of range");
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");

    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

/// No reason for the addressed unit, or `block_reasons_unchecked()`, and the start goes out.
#[tokio::test]
async fn test_start_drying_sent_without_a_reason_on_the_addressed_unit() {
    for (units, unchecked) in [
        (&[(0, Some("[]"))][..], false),
        (&[(0, None)][..], false),
        // Unit 0 unobserved, and another unit's reason.
        (&[(1, Some("[2]"))][..], false),
        (&[(0, Some("[2]"))][..], true),
    ] {
        let snapshot = dry_reasons_snapshot(units);
        let (mut client, broker_task) =
            with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
                let mut reports = ReportPublisher::new(SERIAL);
                handle_mqtt_handshake(&mut server_stream).await;
                reports.publish(&mut server_stream, &snapshot).await;
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "ams_filament_drying");
                assert_eq!(json["print"]["ams_id"], 0);
            })
            .await;
        client
            .poll_telemetry()
            .await
            .expect("poll_telemetry failed");
        let mut cycle = client.dry(0).temp(55).duration_hours(8);
        if unchecked {
            cycle = cycle.block_reasons_unchecked();
        }
        cycle
            .send()
            .await
            .unwrap_or_else(|e| panic!("{units:?}: {e:?}"));
        broker_task.await.expect("Broker task panicked");
    }
}

/// On an AMS 3H the started zone's reasons count as well as the unit's, and no other zone's.
#[tokio::test]
async fn test_start_drying_on_ams_3h_checks_the_zones_reasons() {
    for (unit, zones, refused) in [
        ("[]", ["[2]", "[]"], true),
        ("[2]", ["[]", "[]"], true),
        ("[]", ["[]", "[2]"], false),
    ] {
        let snapshot = format!(
            r#"{{"print":{{"ams":{{"ams":[{{"id":"32","info":"6","dry_sf_reason":{unit},"zone_info":[
                {{"zone_id":0,"zone_slots":[5,7],"dry_sf_reason":{}}},
                {{"zone_id":1,"zone_slots":[0,1],"dry_sf_reason":{}}}]}}]}}}}}}"#,
            zones[0], zones[1]
        );
        let (mut client, broker_task) =
            with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
                let mut reports = ReportPublisher::new(SERIAL);
                handle_mqtt_handshake(&mut server_stream).await;
                reports
                    .publish(&mut server_stream, snapshot.as_bytes())
                    .await;
                if !refused {
                    let json = read_publish_payload(&mut server_stream).await;
                    assert_eq!(json["print"]["zone_id"], 0);
                }
                server_stream
            })
            .await;
        client
            .poll_telemetry()
            .await
            .expect("poll_telemetry failed");
        let result = client
            .dry(32)
            .with_zone(0)
            .temp(55)
            .duration_hours(8)
            .send()
            .await;
        let mut server_stream = broker_task.await.expect("Broker task panicked");
        if refused {
            assert!(
                matches!(result, Err(Error::DryingBlocked(DryBlockReason::AmsBusy))),
                "unit {unit} zones {zones:?}: {result:?}"
            );
            assert_nothing_published(&mut server_stream).await;
        } else {
            result.expect("the other zone's reason doesn't count");
        }
    }
}

/// A synthetic AMS 3P report: unit `33`, type nibble `7`, one zone holding all seven slots, as in
/// the P3C capture. `zones` false omits the unit's `zone_info`.
fn ams_3p_snapshot(zones: bool) -> Vec<u8> {
    let zone_info = if zones {
        r#","zone_info":[{"zone_id":0,"zone_slots":[0,1,2,3,4,5,6]}]"#
    } else {
        ""
    };
    format!(
        r#"{{"print":{{"ams":{{"ams":[{{"id":"33","temp":"25","humidity":"4","info":"7"{zone_info}}}]}}}}}}"#
    )
    .into_bytes()
}

/// The AMS 3P cannot dry by itself: unit 33 is refused unobserved and observed, with and without
/// its seven-slot zone, instead of falling through to the AMS 2 Pro's 45-65°C range.
#[tokio::test]
async fn test_start_drying_on_ams_3p_is_refused() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, &ams_3p_snapshot(true))
                .await;
        })
        .await;
    // Nothing observed yet: unit 33 is still gated.
    let err = client
        .dry(33)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect_err("an unobserved AMS 3P must not dry");
    assert!(matches!(err, Error::ModelMismatch(_)), "{err:?}");

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    for zone in [0, 1] {
        let err = client
            .dry(33)
            .with_zone(zone)
            .temp(55)
            .duration_hours(8)
            .send()
            .await
            .expect_err("an observed AMS 3P has no two-slot zone");
        assert!(
            matches!(err, Error::ModelMismatch(_) | Error::InvalidArgument(_)),
            "zone {zone}: {err:?}"
        );
    }

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

/// The AMS 3H unload names the slot: `slot_id` is `255 - slot` and `target` stays `255`.
#[tokio::test]
async fn test_unload_rack_ams_slot_sends_complemented_slot_id() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_change_filament");
            assert_eq!(json["print"]["ams_id"], 32);
            assert_eq!(json["print"]["slot_id"], 252);
            assert_eq!(json["print"]["target"], 255);
        })
        .await;

    assert!(matches!(
        client.unload_rack_ams_slot(32, 9, -1, -1, None).await,
        Err(Error::InvalidArgument(_))
    ));
    client
        .unload_rack_ams_slot(32, 3, -1, -1, None)
        .await
        .expect("AMS 3H slot 3 must unload");

    broker_task.await.expect("Broker task panicked");
}

/// A synthetic AMS 3H report whose trays are the given `(slot, state)` pairs, in the given order.
fn ams_3h_trays_snapshot(trays: &[(u8, u32)]) -> Vec<u8> {
    let trays = trays
        .iter()
        .map(|(slot, state)| format!(r#"{{"id":"{slot}","state":{state}}}"#))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"print":{{"ams":{{"ams":[{{"id":"32","temp":"25","humidity":"4","info":"6","tray":[{trays}]}}]}}}}}}"#
    )
    .into_bytes()
}

/// With nothing in the hotend, an unobserved unit and a unit without in-hotend trays both refuse.
#[tokio::test]
async fn test_unload_all_rack_ams_slots_refuses_without_in_hotend_slots() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // State 26 is held at the inlet, 11 is a loaded spool: neither is in the hotend.
            reports
                .publish(
                    &mut server_stream,
                    &ams_3h_trays_snapshot(&[(0, 26), (1, 11)]),
                )
                .await;
            server_stream
        })
        .await;

    // No AMS snapshot yet.
    let err = client
        .unload_all_rack_ams_slots()
        .await
        .expect_err("no snapshot means no slot in the hotend");
    assert!(matches!(err, Error::InvalidState(_)), "{err:?}");

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    let err = client
        .unload_all_rack_ams_slots()
        .await
        .expect_err("no tray in state 27");
    assert!(matches!(err, Error::InvalidState(_)), "{err:?}");

    // Refused before any publish.
    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

/// One in-hotend slot is sent as a plain `ams_change_filament` with `slot_id` `255 - slot`.
#[tokio::test]
async fn test_unload_all_rack_ams_slots_with_one_slot_falls_back_to_change_filament() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    &ams_3h_trays_snapshot(&[(1, 26), (3, 27)]),
                )
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_change_filament");
            assert_eq!(json["print"]["ams_id"], 32);
            assert_eq!(json["print"]["slot_id"], 252);
            assert_eq!(json["print"]["target"], 255);
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    client
        .unload_all_rack_ams_slots()
        .await
        .expect("one slot in the hotend must unload");

    broker_task.await.expect("Broker task panicked");
}

/// Two or more are one `multi_slot_ams_change_filament`, ascending, masking the high state bits.
#[tokio::test]
async fn test_unload_all_rack_ams_slots_sends_one_multi_slot_command() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // Slot 5 (27) listed before slot 0 (283 = 0x100 | 27); slot 2 (26) is at the inlet.
            reports
                .publish(
                    &mut server_stream,
                    &ams_3h_trays_snapshot(&[(5, 27), (2, 26), (0, 283), (4, 11)]),
                )
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "multi_slot_ams_change_filament");
            assert_eq!(json["print"]["is_load"], false);
            assert!(json["print"].get("temper_check").is_none());
            assert_eq!(
                json["print"]["request_array"],
                serde_json::json!([
                    {"ams_id": 32, "slot_id": 255},
                    {"ams_id": 32, "slot_id": 250},
                ])
            );
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    let handle = client
        .unload_all_rack_ams_slots()
        .await
        .expect("two slots in the hotend must unload");
    // Not ack-correlated, so it settles on publish.
    assert_eq!(
        handle.ack(),
        bambino::client::AckExpectation::SettlesOnPublish
    );

    broker_task.await.expect("Broker task panicked");
}

/// The AMS 3P unload names the slot like the AMS 3H: `255 - slot`, `target` `255`. Only rack units
/// and their own slots are accepted, and a refusal publishes nothing.
#[tokio::test]
async fn test_unload_rack_ams_slot_on_ams_3p() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P3C, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_change_filament");
            assert_eq!(json["print"]["ams_id"], 33);
            assert_eq!(json["print"]["slot_id"], 249);
            assert_eq!(json["print"]["target"], 255);
        })
        .await;

    for (ams_id, slot_id) in [(33, 7), (0, 0)] {
        assert!(
            matches!(
                client
                    .unload_rack_ams_slot(ams_id, slot_id, -1, -1, None)
                    .await,
                Err(Error::InvalidArgument(_))
            ),
            "({ams_id}, {slot_id}) must be refused"
        );
    }
    client
        .unload_rack_ams_slot(33, 6, -1, -1, None)
        .await
        .expect("AMS 3P slot 6 must unload");

    broker_task.await.expect("Broker task panicked");
}

/// A synthetic P3C report: an AMS 3P whose seven trays all read `state` 27, plus, when
/// `nozzle_snows` is given, `device.nozzle.info` entries carrying those `snow` values.
fn ams_3p_loaded_snapshot(nozzle_snows: Option<&[u32]>) -> Vec<u8> {
    let trays = (0..7)
        .map(|slot| format!(r#"{{"id":"{slot}","state":27}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let device = nozzle_snows.map_or_else(String::new, |snows| {
        let info = snows
            .iter()
            .enumerate()
            .map(|(i, snow)| format!(r#"{{"id":{i},"addr_id":{i},"bind_ams":null,"snow":{snow}}}"#))
            .collect::<Vec<_>>()
            .join(",");
        format!(r#","device":{{"nozzle":{{"info":[{info}]}}}}"#)
    });
    format!(
        r#"{{"print":{{"ams":{{"ams":[{{"id":"33","temp":"25","humidity":"4","info":"7","tray":[{trays}]}}]}}{device}}}}}"#
    )
    .into_bytes()
}

/// AMS 3P slots are found from the nozzle `snow`, never the tray `state` (27 on every slot).
#[tokio::test]
async fn test_unload_all_rack_ams_slots_on_ams_3p_reads_nozzle_snow() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // Slot 4 listed before slot 1; 65535 names no slot.
            reports
                .publish(
                    &mut server_stream,
                    &ams_3p_loaded_snapshot(Some(&[(33 << 8) | 4, (33 << 8) | 1, 65535])),
                )
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "multi_slot_ams_change_filament");
            assert_eq!(json["print"]["is_load"], false);
            assert_eq!(
                json["print"]["request_array"],
                serde_json::json!([
                    {"ams_id": 33, "slot_id": 254},
                    {"ams_id": 33, "slot_id": 251},
                ])
            );
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    client
        .unload_all_rack_ams_slots()
        .await
        .expect("two AMS 3P slots in a hotend must unload");

    broker_task.await.expect("Broker task panicked");
}

/// Without `device.nozzle` the AMS 3P has no loaded signal, even though every tray reads 27.
#[tokio::test]
async fn test_unload_all_rack_ams_slots_on_ams_3p_without_nozzle_refuses() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P3C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, &ams_3p_loaded_snapshot(None))
                .await;
            server_stream
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    let err = client
        .unload_all_rack_ams_slots()
        .await
        .expect_err("trays at 27 are not a loaded signal on the AMS 3P");
    assert!(matches!(err, Error::InvalidState(_)), "{err:?}");

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

/// The H3C's per-dock external inputs are addressable; a model without them refuses the same id.
#[tokio::test]
async fn test_h3c_external_input_ids_are_per_model() {
    let (mut h3c, h3c_broker) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["ams_id"], 247);
            assert_eq!(json["print"]["slot_id"], 255);
        })
        .await;
    h3c.change_filament(247, 255, -1, -1, None)
        .await
        .expect("247 is an H3C external input");
    assert!(matches!(
        h3c.change_filament(246, 255, -1, -1, None).await,
        Err(Error::InvalidArgument(_))
    ));
    h3c_broker.await.expect("H3C broker task panicked");

    let (mut x1c, x1c_broker) = connect_idle_client(PrinterModel::X1C).await;
    assert!(matches!(
        x1c.change_filament(253, 255, -1, -1, None).await,
        Err(Error::InvalidArgument(_))
    ));
    x1c_broker.await.expect("X1C broker task panicked");
}

/// A reported `fun2` bit 5 outranks the model's own rule, end to end through the client.
///
/// **The payload here is synthetic and no P1S produces it.** The P1 family sends neither `fun`
/// nor `fun2` (#241, `reference/03_mqtt_telemetry.md`), so this does not document P1S behavior —
/// it exercises the precedence rule using the model whose rule is most strongly `false`, which
/// makes an override the clearest possible signal. Read it as "a reported bit wins", not as
/// "a P1S can report this".
#[tokio::test]
async fn test_reported_fun2_overrides_the_model_rule() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // fun2 "20" = bit 5 set, plus an AMS 2 Pro so the unit gate passes too.
            reports
                .publish(&mut server_stream, &ams_snapshot("0", "3", Some("20")))
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_filament_drying");
        })
        .await;
    // Before any telemetry, the P1S screen-only rule stands.
    assert!(!client.telemetry().supports_ams_remote_drying());

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    assert!(client.telemetry().supports_ams_remote_drying());
    client
        .dry(0)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect("a P1S reporting fun2 bit 5 must be allowed to dry");

    broker_task.await.expect("Broker task panicked");
}

/// The inverse: a printer reporting bit 5 *clear* is refused even where the quirk says `true`.
#[tokio::test]
async fn test_reported_fun2_can_refuse_where_the_quirk_allows() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // fun2 "00" = bit 5 clear. An X1E's quirk default is true.
            reports
                .publish(&mut server_stream, &ams_snapshot("0", "3", Some("00")))
                .await;
        })
        .await;
    assert!(client.telemetry().supports_ams_remote_drying());

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    // There is one answer to this question, not two that can disagree (#240): asking the quirk
    // directly with the client's own context gives the same result as the client shorthand.
    assert!(
        !client
            .quirks()
            .ams_remote_drying_support(&client.telemetry().quirk_context())
            .is_supported()
    );
    assert!(!client.telemetry().supports_ams_remote_drying());
    assert!(
        !client
            .telemetry()
            .capabilities()
            .supports_ams_remote_drying()
    );
    let err = client
        .dry(0)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect_err("a printer reporting fun2 bit 5 clear must be refused");
    assert!(matches!(err, Error::ModelMismatch(_)), "{err:?}");

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

/// The builder's unset defaults are what reaches the wire, so they are pinned here rather than
/// only described in doc comments. `cooling_temp` in particular defaults to BambuStudio's own
/// fallback of 50 (`AMSDryControl.cpp`), not to zero.
#[tokio::test]
async fn test_dry_builder_defaults_reach_the_wire() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_filament_drying");
            assert_eq!(json["print"]["temp"], 55);
            assert_eq!(json["print"]["duration"], 8);
            // Unset by the caller — these are the builder's defaults.
            assert_eq!(json["print"]["humidity"], 0);
            assert_eq!(json["print"]["rotate_tray"], false);
            assert_eq!(json["print"]["cooling_temp"], 50);
            assert_eq!(json["print"]["close_power_conflict"], false);
        })
        .await;

    client
        .dry(128)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect("dry() with only temp and duration set must publish");

    broker_task.await.expect("Broker task panicked");
}

/// `.material()` fills temperature, duration, cooling temperature and the filament name from one
/// choice — the reason the builder exists. PETG on an AMS 2 Pro is 65 °C for 12 h idle, with a
/// 60 °C softening temperature as the wire `cooling_temp`.
#[tokio::test]
async fn test_dry_builder_material_fills_four_fields() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["temp"], 65);
            assert_eq!(json["print"]["duration"], 12);
            assert_eq!(json["print"]["cooling_temp"], 60);
            assert_eq!(json["print"]["filament"], "PETG");
        })
        .await;

    client
        .dry(0)
        .material(DryingMaterial::Petg, AmsUnitModel::Ams2Pro)
        .send()
        .await
        .expect("material() must supply temp, duration, cooling_temp and filament");

    broker_task.await.expect("Broker task panicked");
}

/// `.printing()` re-reads the lower while-printing column: PETG drops 65 -> 55 °C.
#[tokio::test]
async fn test_dry_builder_printing_column() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["temp"], 55);
        })
        .await;

    client
        .dry(0)
        .printing()
        .material(DryingMaterial::Petg, AmsUnitModel::Ams2Pro)
        .send()
        .await
        .expect("printing() must select the while-printing column in either order");

    broker_task.await.expect("Broker task panicked");
}

/// An explicit value beats the material default whichever is called first (#398): `.temp(60)`
/// before `.material(..)` used to be overwritten by it.
#[tokio::test]
async fn test_dry_builder_explicit_values_beat_material_in_any_order() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["temp"], 60);
            assert_eq!(json["print"]["duration"], 12);
            assert_eq!(json["print"]["cooling_temp"], 40);
            assert_eq!(json["print"]["filament"], "PETG");
        })
        .await;

    client
        .dry(0)
        .temp(60)
        .cooling_temp(40)
        .material(DryingMaterial::Petg, AmsUnitModel::Ams2Pro)
        .send()
        .await
        .expect("explicit temp and cooling_temp must survive a later material()");

    broker_task.await.expect("Broker task panicked");
}

/// A `material()` unit that isn't the reported one is refused, explicit values or not; the matching
/// unit sends. The broker reads one publish, so a refused cycle must not have been sent.
#[tokio::test]
async fn test_dry_builder_refuses_a_material_unit_other_than_the_reported_one() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // `info` bits 0-3 = 4: an AMS-HT.
            reports
                .publish(&mut server_stream, &ams_snapshot("128", "4", None))
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["temp"], 45);
            assert_eq!(json["print"]["cooling_temp"], 50);
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    for unit in [AmsUnitModel::Ams2Pro, AmsUnitModel::Ams3H] {
        let err = client
            .dry(128)
            .material(DryingMaterial::Pla, unit)
            .temp(45)
            .duration_hours(8)
            .send()
            .await
            .expect_err("another unit's material values must be refused");
        assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");
    }
    client
        .dry(128)
        .material(DryingMaterial::Pla, AmsUnitModel::AmsHt)
        .send()
        .await
        .expect("the reported unit's own values must send");

    broker_task.await.expect("Broker task panicked");
}

/// With no reported unit, only a `material()` unit the address rules out is refused.
#[tokio::test]
async fn test_dry_builder_checks_an_unobserved_material_unit_against_the_address() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["ams_id"], 128);
        })
        .await;

    for (ams_id, unit) in [
        (0, AmsUnitModel::Ams3H),
        (0, AmsUnitModel::Ams3P),
        (0, AmsUnitModel::AmsHt),
        (128, AmsUnitModel::Ams2Pro),
    ] {
        let err = client
            .dry(ams_id)
            .material(DryingMaterial::Pla, unit)
            .send()
            .await
            .expect_err("a unit the address rules out must be refused");
        assert!(
            matches!(err, Error::InvalidArgument(_)),
            "{ams_id} {unit:?}: {err:?}"
        );
    }
    client
        .dry(128)
        .material(DryingMaterial::Pla, AmsUnitModel::AmsHt)
        .send()
        .await
        .expect("a unit the address allows must send");

    broker_task.await.expect("Broker task panicked");
}

/// An unset temperature or duration is refused rather than defaulted. Picking one silently would
/// start a real heating cycle nobody asked for, which is the same reasoning that made #234 reject
/// out-of-range temperatures instead of clamping them.
#[tokio::test]
async fn test_dry_builder_refuses_unset_temp_or_duration() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::X1E).await;

    let err = client
        .dry(128)
        .duration_hours(8)
        .send()
        .await
        .expect_err("an unset temperature must be refused");
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");

    let err = client
        .dry(128)
        .temp(55)
        .send()
        .await
        .expect_err("an unset duration must be refused");
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");

    // A material with no parameters for this unit leaves them unset rather than guessing, so
    // the same refusal applies — an AMS Lite has no drying chamber at all.
    let err = client
        .dry(0)
        .material(DryingMaterial::Petg, AmsUnitModel::AmsLite)
        .send()
        .await
        .expect_err("a material with no parameters for this unit must not publish a guess");
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

/// The core of #234: `ams_id` `0..=3` is shared by the original AMS, the AMS Lite and the
/// AMS 2 Pro, and only the last has a heater. Once telemetry identifies the attached unit, a
/// drying command to a heaterless one must be refused rather than acked into the void.
#[tokio::test]
async fn test_start_drying_refuses_heaterless_unit_once_observed() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // `info` bits 0-3 = 1 → the original 4-slot AMS. No drying chamber.
            reports
                .publish(&mut server_stream, &ams_snapshot("0", "1", None))
                .await;
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    // 55°C is inside the standard-AMS 45-65 range, so only the unit-model gate can reject this.
    let err = client
        .dry(0)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect_err("start_drying must refuse an original AMS — it has no heater");
    assert!(matches!(err, Error::ModelMismatch(_)), "{err:?}");

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

/// An AMS 2 Pro tops out at 65°C even though the same request would be legal at an AMS-HT
/// address — the observed unit, not the address, sets the ceiling.
#[tokio::test]
async fn test_start_drying_range_follows_observed_unit_not_address() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1E, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // An AMS-HT bus address carrying an AMS 2 Pro's unit type. Contrived, but it pins
            // which of the two sources the range comes from.
            reports
                .publish(&mut server_stream, &ams_snapshot("128", "3", None))
                .await;
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    // 80°C would pass the address-derived 45-85 fallback and fails the observed unit's 45-65.
    let err = client
        .dry(128)
        .temp(80)
        .duration_hours(8)
        .send()
        .await
        .expect_err("the observed AMS 2 Pro's 65°C ceiling must win over the AMS-HT address");
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_start_drying_rejects_external_spool() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::X1E).await;

    // 254/255 pass `is_valid_ams_id` (they are real addresses for change_filament), but an
    // external spool is a bracket with no heater, so drying can never act on one. Unlike the
    // 0..=3 case this needs no telemetry: the sentinels never appear in the `ams` array.
    for ams_id in [254, 255] {
        let err = client
            .dry(ams_id)
            .temp(55)
            .duration_hours(8)
            .send()
            .await
            .expect_err("start_drying must reject an external spool");
        assert!(matches!(err, Error::ModelMismatch(_)), "ams_id {ams_id}");
    }

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_start_drying_rejected_on_p1_screen_only_firmware() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    // P1S firmware acks ams_filament_drying with `result: success` and then silently
    // discards it — no heater/fan activation, dry_status stays 0 — confirmed against real
    // hardware. start_drying() must reject before dispatch rather than send a command the
    // printer will accept-then-drop.
    let err = client
        .dry(0)
        .temp(55)
        .duration_hours(8)
        .send()
        .await
        .expect_err("start_drying must reject on P1 (screen-only AMS drying)");
    assert!(matches!(err, Error::ModelMismatch(_)));

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

/// `printer_model_unchecked()` skips the printer rule, whether the model or `fun2` set it.
#[tokio::test]
async fn test_printer_model_unchecked_sends_the_cycle() {
    for fun2 in [None, Some(r#"{"print":{"fun2":"1000"}}"#)] {
        let (mut client, broker_task) =
            with_broker(SERIAL, PrinterModel::X1C, move |mut server| async move {
                handle_mqtt_handshake(&mut server).await;
                if let Some(report) = fun2 {
                    let mut reports = ReportPublisher::new(SERIAL);
                    reports.publish(&mut server, report.as_bytes()).await;
                }
                read_publish_payload(&mut server).await
            })
            .await;
        if fun2.is_some() {
            client.poll_telemetry().await.expect("fun2 report");
        }
        assert!(!client.telemetry().supports_ams_remote_drying());
        client
            .dry(0)
            .temp(45)
            .duration_hours(1)
            .printer_model_unchecked()
            .send()
            .await
            .expect("the override must publish");
        let json = broker_task.await.expect("Broker task panicked");
        assert_eq!(json["print"]["command"], "ams_filament_drying");
        assert_eq!(json["print"]["temp"], 45);
    }
}

/// It skips nothing else: on a refused printer with an original AMS at 0 and an AMS 2 Pro at 1.
#[tokio::test]
async fn test_printer_model_unchecked_keeps_every_other_check() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1C, |mut server| async move {
            handle_mqtt_handshake(&mut server).await;
            let report =
                br#"{"print":{"ams":{"ams":[{"id":"0","info":"1"},{"id":"1","info":"3"}]}}}"#;
            let mut reports = ReportPublisher::new(SERIAL);
            reports.publish(&mut server, report).await;
            server
        })
        .await;
    client.poll_telemetry().await.expect("AMS report");

    // No heater, external spool, zones not reported, AMS Lite on an A2L.
    for id in [0, 254, 32, 33, 16] {
        let cycle = client.dry(id).temp(45).duration_hours(1);
        let err = cycle.printer_model_unchecked().send().await.unwrap_err();
        assert!(matches!(err, Error::ModelMismatch(_)), "{id}: {err:?}");
    }
    // Below and above the unit's range, and no such address.
    for (id, temp) in [(1, 44), (1, 66), (128, 86), (200, 45)] {
        let cycle = client.dry(id).temp(temp).duration_hours(1);
        let err = cycle.printer_model_unchecked().send().await.unwrap_err();
        assert!(matches!(err, Error::InvalidArgument(_)), "{id}: {err:?}");
    }
    // Another unit's material, and no duration.
    let cycle = client
        .dry(1)
        .material(DryingMaterial::Pa, AmsUnitModel::AmsHt);
    let err = cycle.printer_model_unchecked().send().await.unwrap_err();
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");
    let cycle = client.dry(1).temp(45).printer_model_unchecked();
    let err = cycle.send().await.unwrap_err();
    assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");

    let mut server = broker_task.await.expect("Broker task panicked");
    assert_nothing_published(&mut server).await;
}

#[tokio::test]
async fn test_start_drying_rejects_invalid_ams_id() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::X1E).await;

    let result = client.dry(200).temp(55).duration_hours(8).send().await;
    assert!(matches!(result, Err(Error::InvalidArgument(_))));

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_stop_drying_rejects_invalid_ams_id() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::X1E).await;

    // 16 is an A2L-attached AMS Lite's physical id and valid; 17 addresses nothing.
    let result = client.stop_drying(17).await;
    assert!(matches!(result, Err(Error::InvalidArgument(_))));

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_scan_rfid_wire_payload() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_get_rfid");
            assert_eq!(json["print"]["ams_id"], 0);
            assert_eq!(json["print"]["slot_id"], 2);
        })
        .await;

    client.scan_rfid(0, 2).await.expect("scan_rfid failed");

    broker_task.await.expect("Broker task panicked");
}

const TEST_FILAMENT: FilamentSpec<'static> = FilamentSpec {
    preset: "GFA00",
    material: "PLA",
    nozzle_temp_min: 190,
    nozzle_temp_max: 230,
};

/// `set_tray_filament` sends the derived `tray_id`: the slot for a unit, `254` for an external spool.
#[tokio::test]
async fn test_set_tray_filament_wire_payload() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_filament_setting");
            assert_eq!(json["print"]["ams_id"], 1);
            assert_eq!(json["print"]["slot_id"], 2);
            assert_eq!(json["print"]["tray_id"], 2);
            assert_eq!(json["print"]["tray_info_idx"], "GFA00");
            assert_eq!(json["print"]["tray_type"], "PLA");
            assert_eq!(json["print"]["tray_color"], "09FF00FF");
            assert_eq!(json["print"]["tray_sub_brands"], "Custom");
            assert_eq!(json["print"]["setting_id"], "GFSA00");
            assert_eq!(json["print"]["nozzle_temp_min"], 190);
            assert_eq!(json["print"]["nozzle_temp_max"], 230);

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["ams_id"], 128);
            assert_eq!(json["print"]["slot_id"], 0);
            assert_eq!(json["print"]["tray_id"], 0);
            assert!(json["print"].get("setting_id").is_none());

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["ams_id"], 255);
            assert_eq!(json["print"]["slot_id"], 0);
            assert_eq!(json["print"]["tray_id"], 254);
        })
        .await;

    let details = TrayFilamentDetails {
        color: Some("#09ff00"),
        sub_brands: Some("Custom"),
        setting_id: Some("GFSA00"),
    };
    client
        .set_tray_filament(1, 2, TEST_FILAMENT, details)
        .await
        .expect("normal slot");
    client
        .set_tray_filament(128, 0, TEST_FILAMENT, TrayFilamentDetails::default())
        .await
        .expect("AMS-HT slot 0");
    client
        .set_tray_filament(255, 0, TEST_FILAMENT, TrayFilamentDetails::default())
        .await
        .expect("external spool");

    broker_task.await.expect("Broker task panicked");
}

/// `cols`/`ctype` accompany the colour only once the printer reports `fun2` bit 23 (#802).
#[tokio::test]
async fn test_set_tray_filament_color_list_follows_fun2_bit_23() {
    for (fun2, expect_list) in [
        (None, false),
        (Some("400000"), false),
        (Some("800000"), true),
    ] {
        let (mut client, broker_task) = with_broker(
            SERIAL,
            PrinterModel::H3C,
            move |mut server_stream| async move {
                handle_mqtt_handshake(&mut server_stream).await;
                if let Some(fun2) = fun2 {
                    let status =
                        format!(r#"{{"print":{{"command":"push_status","fun2":"{fun2}"}}}}"#);
                    ReportPublisher::new(SERIAL)
                        .publish(&mut server_stream, status.as_bytes())
                        .await;
                }

                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["tray_color"], "09FF00FF", "{fun2:?}");
                if expect_list {
                    assert_eq!(json["print"]["cols"], serde_json::json!(["09FF00FF"]));
                    assert_eq!(json["print"]["ctype"], 2);
                } else {
                    assert!(json["print"].get("cols").is_none(), "{fun2:?}");
                    assert!(json["print"].get("ctype").is_none(), "{fun2:?}");
                }

                // No colour given, so no list either.
                let json = read_publish_payload(&mut server_stream).await;
                assert!(json["print"].get("cols").is_none(), "{fun2:?}");
                assert!(json["print"].get("ctype").is_none(), "{fun2:?}");
            },
        )
        .await;

        if fun2.is_some() {
            client.poll_telemetry().await.expect("fun2 report");
        }
        let details = TrayFilamentDetails {
            color: Some("#09ff00"),
            ..TrayFilamentDetails::default()
        };
        client
            .set_tray_filament(0, 1, TEST_FILAMENT, details)
            .await
            .expect("with a colour");
        client
            .set_tray_filament(0, 1, TEST_FILAMENT, TrayFilamentDetails::default())
            .await
            .expect("without a colour");
        broker_task.await.expect("Broker task panicked");
    }
}

/// Reads an `ams_filament_setting` and answers it, with `verdict` appended to the echo's fields.
async fn answer_filament_setting(
    server: &mut DuplexStream,
    reports: &mut ReportPublisher,
    verdict: &str,
) -> serde_json::Value {
    let json = read_publish_payload(server).await;
    assert_eq!(json["print"]["command"], "ams_filament_setting");
    let seq = json["print"]["sequence_id"].as_str().expect("sequence_id");
    let echo = format!(
        r#"{{"print":{{"command":"ams_filament_setting","sequence_id":"{seq}"{verdict}}}}}"#
    );
    reports.publish(server, echo.as_bytes()).await;
    json
}

const ACCEPTED: &str = r#","result":"success""#;

/// The K-profile selection follows an accepted setting: the default K, or the given profile (#811).
#[tokio::test]
async fn test_set_tray_filament_with_k_profile_selects_after_accept() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let mut reports = ReportPublisher::new(SERIAL);

            answer_filament_setting(&mut server_stream, &mut reports, ACCEPTED).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "extrusion_cali_sel");
            assert_eq!(json["print"]["ams_id"], 1);
            assert_eq!(json["print"]["tray_id"], 6);
            assert_eq!(json["print"]["slot_id"], 2);
            assert_eq!(json["print"]["cali_idx"], -1);
            assert_eq!(json["print"]["filament_id"], "GFA00");
            assert_eq!(json["print"]["nozzle_diameter"], "0.4");
            assert!(json["print"].get("nozzle_pos").is_none());

            answer_filament_setting(&mut server_stream, &mut reports, ACCEPTED).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "extrusion_cali_sel");
            assert_eq!(json["print"]["cali_idx"], 7);
            assert_eq!(json["print"]["filament_id"], "GFA01");
            assert_eq!(json["print"]["nozzle_pos"], 16);
            assert_eq!(json["print"]["nozzle_sn"], "NOZZLE-A");
        })
        .await;

    let profile = KProfileEntry {
        cali_idx: 7,
        filament_id: "GFA01".into(),
        nozzle_pos: Some(16),
        nozzle_sn: Some("NOZZLE-A".into()),
        ..KProfileEntry::default()
    };
    for profile in [None, Some(&profile)] {
        let done = client
            .set_tray_filament_with_k_profile(
                1,
                2,
                TEST_FILAMENT,
                TrayFilamentDetails::default(),
                "0.4",
                profile,
            )
            .await
            .expect("set_tray_filament_with_k_profile");
        assert_eq!(done.setting, CommandOutcome::Accepted);
        assert_eq!(
            done.selection.expect("selection sent").command(),
            "extrusion_cali_sel"
        );
    }
    broker_task.await.expect("Broker task panicked");
}

/// A single-nozzle external spool is selected as `255`/`255`, as BambuStudio sends it (#840).
#[tokio::test]
async fn test_select_k_profile_single_nozzle_external_spool_address() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            // `254` is still accepted and sent as given.
            for id in [255, 254] {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "extrusion_cali_sel");
                assert_eq!(json["print"]["ams_id"], id);
                assert_eq!(json["print"]["tray_id"], id);
                assert_eq!(json["print"]["slot_id"], 0);
            }
        })
        .await;
    for id in [255, 254] {
        client
            .select_k_profile(id, 0, -1, "GFA01", "0.4", None)
            .await
            .expect("external spool");
    }
    broker_task.await.expect("Broker task panicked");
}

/// One external-spool address reaches each command in that command's own form.
#[tokio::test]
async fn test_set_tray_filament_with_k_profile_external_spool_addresses() {
    for (model, ams_id, sel_id) in [
        (PrinterModel::P1S, 255, 255),
        (PrinterModel::H2D, 255, 255),
        (PrinterModel::H2D, 254, 254),
    ] {
        let (mut client, broker_task) =
            with_broker(SERIAL, model, move |mut server_stream| async move {
                handle_mqtt_handshake(&mut server_stream).await;
                let mut reports = ReportPublisher::new(SERIAL);
                let json =
                    answer_filament_setting(&mut server_stream, &mut reports, ACCEPTED).await;
                assert_eq!(json["print"]["ams_id"], ams_id);
                assert_eq!(json["print"]["tray_id"], 254);
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "extrusion_cali_sel");
                assert_eq!(json["print"]["ams_id"], sel_id);
                assert_eq!(json["print"]["tray_id"], sel_id);
                assert_eq!(json["print"]["slot_id"], 0);
            })
            .await;
        client
            .set_tray_filament_with_k_profile(
                ams_id,
                0,
                TEST_FILAMENT,
                TrayFilamentDetails::default(),
                "0.4",
                None,
            )
            .await
            .expect("external spool");
        broker_task.await.expect("Broker task panicked");
    }
}

/// A refused setting, or one answered with no verdict, is not followed by a selection.
#[tokio::test]
async fn test_set_tray_filament_with_k_profile_stops_without_accept() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let mut reports = ReportPublisher::new(SERIAL);
            for verdict in [r#","result":"fail""#, ""] {
                answer_filament_setting(&mut server_stream, &mut reports, verdict).await;
            }
            // A leaked selection would be read here instead.
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_get_rfid");
        })
        .await;

    // A bad address publishes nothing at all.
    let result = client
        .set_tray_filament_with_k_profile(
            0,
            4,
            TEST_FILAMENT,
            TrayFilamentDetails::default(),
            "0.4",
            None,
        )
        .await;
    assert!(matches!(result, Err(Error::InvalidArgument(_))));

    for refused in [true, false] {
        let done = client
            .set_tray_filament_with_k_profile(
                0,
                1,
                TEST_FILAMENT,
                TrayFilamentDetails::default(),
                "0.4",
                None,
            )
            .await
            .expect("an unaccepted setting is an outcome, not an error");
        assert_eq!(matches!(done.setting, CommandOutcome::Refused(_)), refused);
        assert_eq!(done.setting == CommandOutcome::NoVerdict, !refused);
        assert_eq!(done.selection, None);
    }
    client.scan_rfid(0, 1).await.expect("scan_rfid failed");
    broker_task.await.expect("Broker task panicked");
}

/// Ext-L (`254`) is accepted only on a model with two nozzles.
#[tokio::test]
async fn test_set_tray_filament_deputy_spool_needs_two_nozzles() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;
    let result = client
        .set_tray_filament(254, 0, TEST_FILAMENT, TrayFilamentDetails::default())
        .await;
    assert!(matches!(result, Err(Error::InvalidArgument(_))));
    broker_task.await.expect("Broker task panicked");

    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_filament_setting");
            assert_eq!(json["print"]["ams_id"], 254);
            assert_eq!(json["print"]["slot_id"], 0);
            assert_eq!(json["print"]["tray_id"], 254);
        })
        .await;
    client
        .set_tray_filament(254, 0, TEST_FILAMENT, TrayFilamentDetails::default())
        .await
        .expect("Ext-L on a dual-nozzle model");
    broker_task.await.expect("Broker task panicked");
}

/// An address no unit answers to, and an invalid colour, are refused with nothing published.
#[tokio::test]
async fn test_set_tray_filament_refuses_bad_address_and_colour() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;
    for (ams_id, slot_id) in [(0, 4), (4, 0), (128, 1), (255, 1)] {
        let result = client
            .set_tray_filament(
                ams_id,
                slot_id,
                TEST_FILAMENT,
                TrayFilamentDetails::default(),
            )
            .await;
        assert!(
            matches!(result, Err(Error::InvalidArgument(_))),
            "({ams_id}, {slot_id}): {result:?}"
        );
    }
    let details = TrayFilamentDetails {
        color: Some("not-hex"),
        ..TrayFilamentDetails::default()
    };
    let result = client.set_tray_filament(0, 0, TEST_FILAMENT, details).await;
    assert!(matches!(result, Err(Error::InvalidArgument(_))));
    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

/// The A2L-attached AMS Lite's normalized id and its physical id.
const AMS_LITE_ON_A2L_IDS: [u8; 2] = [6, 16];

/// Issue #271: every `ams_id`-taking command accepts the A2L-attached AMS Lite under both its
/// normalized id 6 and physical id 16, and sends the physical 16 with a local slot.
#[tokio::test]
async fn test_ams_commands_address_ams_lite_on_a2l() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::A2L, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    // `cfg`/`fun`/`aux`/`stat` keep `scan_rfid` on `ams_get_rfid` (np format).
                    br#"{"print":{"command":"push_status","cfg":"0","fun":"0","aux":"0","stat":"0","support_filament_remain_edit":true,"ams":{"ams":[{"id":"16","info":"2"}]}}}"#,
                )
                .await;

            // Each spelling below must reach the wire as the physical 16.
            for _ in AMS_LITE_ON_A2L_IDS {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "ams_change_filament");
                assert_eq!(json["print"]["ams_id"], 16);
                assert_eq!(json["print"]["slot_id"], 1);
                assert_eq!(json["print"]["target"], 16);

                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "ams_get_rfid");
                assert_eq!(json["print"]["ams_id"], 16);
                assert_eq!(json["print"]["slot_id"], 2);

                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "ams_filament_drying");
                assert_eq!(json["print"]["ams_id"], 16);

                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "extrusion_cali_sel");
                assert_eq!(json["print"]["ams_id"], 16);
                assert_eq!(json["print"]["tray_id"], 25);

                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "ams_filament_setting");
                assert_eq!(json["print"]["ams_id"], 16);
                assert_eq!(json["print"]["slot_id"], 1);
                assert_eq!(json["print"]["tray_id"], 1);

                let json =
                    answer_filament_setting(&mut server_stream, &mut reports, ACCEPTED).await;
                assert_eq!(json["print"]["ams_id"], 16);
                assert_eq!(json["print"]["tray_id"], 1);
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "extrusion_cali_sel");
                assert_eq!(json["print"]["ams_id"], 16);
                assert_eq!(json["print"]["tray_id"], 25);

                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "set_filament_weight");
                assert_eq!(json["print"]["ams_id"], 16);
                assert_eq!(json["print"]["slot_id"], 1);
            }
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    for id in AMS_LITE_ON_A2L_IDS {
        // The report's unit (physical `16`, `info` type nibble 2) is stored as 6; a lookup by
        // either spelling must find it.
        assert_eq!(
            client.telemetry().ams_unit_model(id),
            Some(AmsUnitModel::AmsLite),
            "ams_unit_model({id})"
        );
        client
            .change_filament(id, 1, -1, -1, None)
            .await
            .unwrap_or_else(|e| panic!("change_filament({id}) failed: {e:?}"));
        client
            .scan_rfid(id, 2)
            .await
            .unwrap_or_else(|e| panic!("scan_rfid({id}) failed: {e:?}"));
        client
            .stop_drying(id)
            .await
            .unwrap_or_else(|e| panic!("stop_drying({id}) failed: {e:?}"));
        client
            .select_k_profile(id, 1, 4, "GFA01", "0.4", None)
            .await
            .unwrap_or_else(|e| panic!("select_k_profile({id}) failed: {e:?}"));
        client
            .set_tray_filament(id, 1, TEST_FILAMENT, TrayFilamentDetails::default())
            .await
            .unwrap_or_else(|e| panic!("set_tray_filament({id}) failed: {e:?}"));
        client
            .set_tray_filament_with_k_profile(
                id,
                1,
                TEST_FILAMENT,
                TrayFilamentDetails::default(),
                "0.4",
                None,
            )
            .await
            .unwrap_or_else(|e| panic!("set_tray_filament_with_k_profile({id}) failed: {e:?}"));
        client
            .set_filament_weight(id, 1, 1000, 500)
            .await
            .unwrap_or_else(|e| panic!("set_filament_weight({id}) failed: {e:?}"));
        // Issue #355: no AMS telemetry has arrived, but the address alone says AMS Lite — no
        // heater.
        let err = client.dry(id).temp(50).duration_hours(4).send().await;
        assert!(
            matches!(err, Err(Error::ModelMismatch(_))),
            "dry({id}) should be rejected, got {err:?}"
        );
    }

    broker_task.await.expect("Broker task panicked");
}

/// Issue #269: a printer whose `push_status` frames lack BambuStudio's "np" probe gets
/// `M620 R<global tray>`; one that shows the probe gets `ams_get_rfid`.
#[tokio::test]
async fn test_scan_rfid_selects_command_by_np_format() {
    for (frame, np_format) in [
        (
            br#"{"print":{"command":"push_status","gcode_state":"IDLE"}}"#.as_slice(),
            false,
        ),
        (
            br#"{"print":{"command":"push_status","cfg":"0","fun":"0","aux":"0","stat":"0"}}"#
                .as_slice(),
            true,
        ),
        (
            br#"{"print":{"command":"push_status","flag3":512}}"#.as_slice(),
            true,
        ),
    ] {
        let frame = frame.to_vec();

        let (mut client, broker_task) =
            with_broker(SERIAL, PrinterModel::X1C, |mut server_stream| async move {
                let mut reports = ReportPublisher::new(SERIAL);
                handle_mqtt_handshake(&mut server_stream).await;
                reports.publish(&mut server_stream, &frame).await;

                let json = read_publish_payload(&mut server_stream).await;
                if np_format {
                    assert_eq!(json["print"]["command"], "ams_get_rfid");
                    assert_eq!(json["print"]["ams_id"], 1);
                    assert_eq!(json["print"]["slot_id"], 2);
                } else {
                    assert_eq!(json["print"]["command"], "gcode_line");
                    assert_eq!(json["print"]["param"], "M620 R6\n");
                }
            })
            .await;
        client
            .poll_telemetry()
            .await
            .expect("poll_telemetry failed");
        client.scan_rfid(1, 2).await.expect("scan_rfid failed");

        broker_task.await.expect("Broker task panicked");
    }
}

/// Issue #269: the scan feeds filament to the reader, so it is refused while `tray_now` shows
/// filament loaded to the toolhead.
#[tokio::test]
async fn test_scan_rfid_refuses_with_filament_loaded() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","ams":{"tray_now":"3","ams":[]}}}"#,
                )
                .await;
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    let result = client.scan_rfid(0, 2).await;
    assert!(matches!(result, Err(Error::InvalidState(_))));

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_scan_rfid_rejects_invalid_ams_id() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    let result = client.scan_rfid(255, 2).await;
    assert!(matches!(result, Err(Error::InvalidArgument(_))));

    broker_task.await.expect("Broker task panicked");
}

/// The filament-load prompt answers and the abort each send their own `ams_control` `param`.
#[tokio::test]
async fn test_filament_load_prompt_and_abort_wire_params() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            for param in ["done", "resume", "abort"] {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "ams_control");
                assert_eq!(json["print"]["param"], param);
            }
        })
        .await;

    client
        .confirm_filament_loaded()
        .await
        .expect("confirm_filament_loaded");
    client
        .retry_filament_load()
        .await
        .expect("retry_filament_load");
    client
        .abort_filament_change()
        .await
        .expect("abort_filament_change");

    broker_task.await.expect("Broker task panicked");
}

/// `set_filament_weight` sends BambuStudio's payload, with the pair as given.
#[tokio::test]
async fn test_set_filament_weight_wire_payload() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","support_filament_remain_edit":true}}"#,
                )
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            let print = &json["print"];
            assert_eq!(print["command"], "set_filament_weight");
            assert_eq!(print["ams_id"], 2);
            assert_eq!(print["slot_id"], 3);
            assert_eq!(print["total"], 1000);
            assert_eq!(print["remain"], 750);
            assert_eq!(print["src_id"], 1);

            // An external spool: slot 0 on the main holder.
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["ams_id"], 255);
            assert_eq!(json["print"]["slot_id"], 0);
            assert_eq!(json["print"]["total"], 10000);
            assert_eq!(json["print"]["remain"], 1);
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    client
        .set_filament_weight(2, 3, 1000, 750)
        .await
        .expect("set_filament_weight failed");
    client
        .set_filament_weight(255, 0, 10_000, 1)
        .await
        .expect("external spool set_filament_weight failed");

    broker_task.await.expect("Broker task panicked");
}

/// A `push_status` frame with the two `set_filament_weight` flags (each optional) and a unit 0
/// whose slot 0 holds a Bambu RFID spool and slot 1 an untagged one.
fn weight_gate_frame(plain: Option<bool>, rfid: Option<bool>) -> String {
    let flag = |key: &str, value: Option<bool>| {
        value.map_or(String::new(), |v| format!(r#""{key}":{v},"#))
    };
    format!(
        r#"{{"print":{{{}{}"command":"push_status","ams":{{"ams":[{{"id":"0","tray":[{{"id":"0","tag_uid":"A1B2C3D400000000"}},{{"id":"1","tag_uid":"0000000000000000"}}]}}]}}}}}}"#,
        flag("support_filament_remain_edit", plain),
        flag("support_filament_remain_edit_rfid", rfid),
    )
}

/// Connects a client that has polled one `weight_gate_frame`, then expects `published` commands.
async fn weight_gate_client(
    model: PrinterModel,
    plain: Option<bool>,
    rfid: Option<bool>,
    published: usize,
) -> (TestClient<TokioIo<DuplexStream>>, JoinHandle<DuplexStream>) {
    let frame = weight_gate_frame(plain, rfid);
    let (mut client, broker_task) =
        with_broker(SERIAL, model, move |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports.publish(&mut server_stream, frame.as_bytes()).await;
            for _ in 0..published {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "set_filament_weight");
            }
            server_stream
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    (client, broker_task)
}

/// Each branch of BambuStudio's `can_edit_filament_weight`: the plain flag is always needed, and
/// a Bambu RFID spool (non-zero `tag_uid`) needs the `_rfid` flag as well. A flag the printer
/// has not reported takes the model's value, true on the H3C and P3C only; a reported one wins.
#[tokio::test]
async fn test_set_filament_weight_is_gated_on_the_model_and_the_reported_flags() {
    use PrinterModel::{H3C, P1S, P3C};
    // (model, plain, rfid, slot 0 = RFID spool allowed, slot 1 = untagged spool allowed)
    let cases = [
        (P1S, None, None, false, false),
        (P1S, None, Some(true), false, false),
        (P1S, Some(false), Some(true), false, false),
        (P1S, Some(true), None, false, true),
        (P1S, Some(true), Some(false), false, true),
        (P1S, Some(true), Some(true), true, true),
        (H3C, None, None, true, true),
        (P3C, None, None, true, true),
        (H3C, Some(false), None, false, false),
        (H3C, None, Some(false), false, true),
    ];
    for (model, plain, rfid, rfid_spool_ok, plain_spool_ok) in cases {
        let published = usize::from(rfid_spool_ok) + usize::from(plain_spool_ok);
        let (mut client, broker_task) = weight_gate_client(model, plain, rfid, published).await;
        for (slot, ok) in [(0, rfid_spool_ok), (1, plain_spool_ok)] {
            let result = client.set_filament_weight(0, slot, 1000, 500).await;
            if ok {
                result
                    .unwrap_or_else(|e| panic!("{model:?} {plain:?}/{rfid:?} slot {slot}: {e:?}"));
            } else {
                assert!(
                    matches!(result, Err(Error::ModelMismatch(_))),
                    "{model:?} {plain:?}/{rfid:?} slot {slot} must be refused: {result:?}"
                );
            }
        }
        assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
    }
}

/// The H3C and P3C need no telemetry for `set_filament_weight`: the support is a model fact.
#[tokio::test]
async fn test_set_filament_weight_needs_no_report_on_a_supporting_model() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H3C, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "set_filament_weight");
        })
        .await;
    for rfid_spool in [false, true] {
        assert_eq!(
            client.telemetry().filament_weight_edit_support(rfid_spool),
            Support::Inferred(true)
        );
    }
    client
        .set_filament_weight(0, 0, 1000, 500)
        .await
        .expect("set_filament_weight");
    broker_task.await.expect("Broker task panicked");
}

/// The refusal says whether the printer or the model denied it, and an invalid weight pair
/// is refused as `InvalidArgument` before the gate is asked.
#[tokio::test]
async fn test_set_filament_weight_gate_message_and_order() {
    let (mut client, broker_task) = weight_gate_client(PrinterModel::P1S, None, None, 0).await;
    let Err(Error::ModelMismatch(message)) = client.set_filament_weight(0, 1, 1000, 500).await
    else {
        panic!("an unreported flag must be refused");
    };
    assert!(message.contains("hasn't reported"), "{message}");
    let result = client.set_filament_weight(0, 1, 1000, 2000).await;
    assert!(matches!(result, Err(Error::InvalidArgument(_))));
    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;

    let (mut client, broker_task) =
        weight_gate_client(PrinterModel::P1S, Some(false), None, 0).await;
    let Err(Error::ModelMismatch(message)) = client.set_filament_weight(0, 1, 1000, 500).await
    else {
        panic!("a false flag must be refused");
    };
    assert!(message.contains("reports no support"), "{message}");
    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

/// A weight pair that breaks `DevFilamentWeight::Validate`, or an address no tray answers to, is
/// refused before anything is published.
#[tokio::test]
async fn test_set_filament_weight_refuses_invalid_input() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    for (total, remain) in [(1000, 1001), (1000, 0), (1000, -1), (10_001, 500), (0, 0)] {
        let result = client.set_filament_weight(0, 0, total, remain).await;
        assert!(
            matches!(result, Err(Error::InvalidArgument(_))),
            "total {total}, remain {remain} must be refused: {result:?}"
        );
    }
    // Slot 4 of a 4-slot unit, slot 1 of an AMS-HT, an external spool's slot 1, and unit 4.
    // 254 is the second external holder, which a single-nozzle P1S doesn't have.
    for (ams_id, slot_id) in [(0, 4), (128, 1), (255, 1), (4, 0), (254, 0)] {
        let result = client.set_filament_weight(ams_id, slot_id, 1000, 500).await;
        assert!(
            matches!(result, Err(Error::InvalidArgument(_))),
            "({ams_id}, {slot_id}) must be refused: {result:?}"
        );
    }

    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

/// `read_ams_rfid_tags` sends `ams_get_slots_rfid` with `mode: 1` to the AMS 3P.
#[tokio::test]
async fn test_read_ams_rfid_tags_wire_payload() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_get_slots_rfid");
            assert_eq!(json["print"]["ams_id"], 33);
            assert_eq!(json["print"]["mode"], 1);
            assert!(json["print"].get("try").is_none());
        })
        .await;

    client
        .read_ams_rfid_tags(33)
        .await
        .expect("read_ams_rfid_tags failed");

    broker_task.await.expect("Broker task panicked");
}

/// Every unit but the AMS 3P is refused, the A2L-attached AMS Lite's both spellings included.
#[tokio::test]
async fn test_read_ams_rfid_tags_refuses_other_units() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    for ams_id in [0, 3, 6, 16, 32, 128, 255] {
        let result = client.read_ams_rfid_tags(ams_id).await;
        assert!(
            matches!(result, Err(Error::InvalidArgument(_))),
            "ams_id {ams_id} must be refused"
        );
    }

    broker_task.await.expect("Broker task panicked");
}

/// With `cfg` seen, the other two options are read from its bits and sent back unchanged.
#[tokio::test]
async fn test_set_ams_user_option_keeps_other_options_from_cfg() {
    // cfg 0x20002: bit 1 (startup) and bit 17 (remaining capacity) set, bit 0 (insert) clear.
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","cfg":"20002"}}"#,
                )
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_user_setting");
            assert_eq!(json["print"]["ams_id"], -1);
            assert_eq!(json["print"]["startup_read_option"], true);
            assert_eq!(json["print"]["tray_read_option"], true);
            assert_eq!(json["print"]["calibrate_remain_flag"], true);
            assert!(json["print"].get("filament_tab_auto_read_rfid").is_none());
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    client
        .set_ams_user_option(bambino::mqtt::commands::AmsUserOption::ReadOnInsert, true)
        .await
        .expect("set_ams_user_option failed");

    broker_task.await.expect("Broker task panicked");
}

/// Without `cfg`, the `ams` object's flags stand in for the options that are not changed.
#[tokio::test]
async fn test_set_ams_user_option_keeps_other_options_from_ams_flags() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","ams":{"insert_flag":true,"power_on_flag":false,"calibrate_remain_flag":true,"ams":[]}}}"#,
                )
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_user_setting");
            assert_eq!(json["print"]["startup_read_option"], false);
            assert_eq!(json["print"]["tray_read_option"], true);
            assert_eq!(json["print"]["calibrate_remain_flag"], false);
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    client
        .set_ams_user_option(
            bambino::mqtt::commands::AmsUserOption::UpdateRemaining,
            false,
        )
        .await
        .expect("set_ams_user_option failed");

    broker_task.await.expect("Broker task panicked");
}

/// An option the printer has not reported is not defaulted: nothing is sent.
#[tokio::test]
async fn test_set_ams_user_option_refuses_when_other_options_unreported() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    let result = client
        .set_ams_user_option(bambino::mqtt::commands::AmsUserOption::ReadOnStartup, true)
        .await;
    assert!(matches!(result, Err(Error::InvalidState(_))));

    assert_nothing_published(&mut broker_task.await.expect("Broker task panicked")).await;
}

/// `set_filament_tab_auto_read_rfid` needs AMS telemetry, then a unit with `info` bit 32.
#[tokio::test]
async fn test_set_filament_tab_auto_read_rfid_gates() {
    // No AMS seen.
    let (mut client, broker_task) = connect_idle_client(PrinterModel::X1C).await;
    let result = client.set_filament_tab_auto_read_rfid(true).await;
    assert!(matches!(result, Err(Error::InvalidState(_))));
    broker_task.await.expect("Broker task panicked");

    // A unit without bit 32 (a plain AMS, `info` 1).
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","cfg":"2","ams":{"ams":[{"id":"0","info":"1"}]}}}"#,
                )
                .await;
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert_eq!(
        client
            .telemetry()
            .ams_supports_filament_tab_auto_read_rfid(),
        Some(false)
    );
    let result = client.set_filament_tab_auto_read_rfid(true).await;
    assert!(matches!(result, Err(Error::ModelMismatch(_))));
    broker_task.await.expect("Broker task panicked");
}

/// With a supporting unit the command carries all four options, the other three as reported.
#[tokio::test]
async fn test_set_filament_tab_auto_read_rfid_wire_payload() {
    // cfg: bit 54 (the option, on) and bit 1 (startup); insert and remaining capacity clear.
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","cfg":"40000000000002","ams":{"ams":[{"id":"33","info":"140001007"}]}}}"#,
                )
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "ams_user_setting");
            assert_eq!(json["print"]["ams_id"], -1);
            assert_eq!(json["print"]["startup_read_option"], true);
            assert_eq!(json["print"]["tray_read_option"], false);
            assert_eq!(json["print"]["calibrate_remain_flag"], false);
            assert_eq!(json["print"]["filament_tab_auto_read_rfid"], false);
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert_eq!(client.telemetry().filament_tab_auto_read_rfid(), Some(true));
    assert_eq!(
        client
            .telemetry()
            .ams_supports_filament_tab_auto_read_rfid(),
        Some(true)
    );
    client
        .set_filament_tab_auto_read_rfid(false)
        .await
        .expect("set_filament_tab_auto_read_rfid failed");

    broker_task.await.expect("Broker task panicked");
}

/// The global `tray_id` is derived from the unit and its local slot (#397): `(2, 1)` used to
/// bind unit 0's tray 1 while claiming unit 2, and `(0, 15)` unit 3's last tray.
#[tokio::test]
async fn test_select_k_profile_derives_tray_from_unit_and_slot() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            // Only the valid calls dispatch — a leaked publish from a rejected one would be read
            // here first and fail the asserts.
            for (ams_id, tray_id, slot_id) in [(2, 9, 1), (3, 15, 3), (128, 128, 0)] {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], "extrusion_cali_sel");
                assert_eq!(json["print"]["ams_id"], ams_id);
                assert_eq!(json["print"]["tray_id"], tray_id);
                assert_eq!(json["print"]["slot_id"], slot_id);
                // The profile's nozzle reaches the wire through the client (#803).
                assert_eq!(json["print"]["nozzle_pos"], 16);
                assert_eq!(json["print"]["nozzle_sn"], "NOZZLE-A");
            }
        })
        .await;

    for (ams_id, slot_id) in [(0, 4), (0, 15), (128, 1)] {
        let result = client
            .select_k_profile(ams_id, slot_id, 4, "GFA01", "0.4", None)
            .await;
        assert!(
            matches!(result, Err(Error::InvalidArgument(_))),
            "({ams_id}, {slot_id}) must be rejected"
        );
    }
    let rack_nozzle = Some(bambino::diagnostics::RackNozzle {
        position: 16,
        serial: Some("NOZZLE-A"),
    });
    for (ams_id, slot_id) in [(2, 1), (3, 3), (128, 0)] {
        client
            .select_k_profile(ams_id, slot_id, 4, "GFA01", "0.4", rack_nozzle)
            .await
            .expect("valid unit/slot pair must dispatch");
    }

    broker_task.await.expect("Broker task panicked");
}

/// The `extrusion_cali_get` response to the session's `nth` command (1-based).
///
/// A fresh client mints its first `sequence_id` at `SEQUENCE_ID_FLOOR + 1`. Auto-priming spends
/// the first on the prime, so the first real query is the 2nd and a second call on a primed
/// client is the 3rd; with priming skipped, the real query is the 1st.
fn k_profile_response(nth: u64) -> String {
    let seq = SEQUENCE_ID_FLOOR + nth;
    format!(
        r#"{{"print":{{"command":"extrusion_cali_get","sequence_id":"{seq}","nozzle_diameter":"0.4","filaments":[{{"cali_idx":4,"filament_id":"GFA01","nozzle_diameter":"0.4","nozzle_id":"HS00-0.4","extruder_id":0,"name":"Test PLA","k_value":"0.022000","setting_id":"GFSA00"}}]}}}}"#
    )
}

// Correct command but a sequence ID that belongs to nobody — simulates a stray
// response from another MQTT client (Orca/Studio/a second instance of us) querying
// the same printer concurrently. `poll_until` must not consume it. Filament content
// deliberately differs from the real response so a test that wrongly accepts this
// decoy fails on content, not just on a missed assertion.
const K_PROFILE_RESPONSE_DECOY_SEQ: &str = r#"{"print":{"command":"extrusion_cali_get","sequence_id":"99999","nozzle_diameter":"0.4","filaments":[{"cali_idx":9,"filament_id":"DECOY01","nozzle_diameter":"0.4","nozzle_id":"HS00-0.4","extruder_id":0,"name":"Decoy PLA","k_value":"0.099000","setting_id":"PF99999999999999999"}]}}"#;

/// Issue #264: `filament_id` must reach the wire on *both* the prime and the real query.
/// It used to be hardcoded `None`, so a filament-scoped query was only reachable by bypassing
/// this wrapper and hand-managing the priming quirk.
#[tokio::test]
async fn test_get_k_profiles_threads_filament_id_onto_the_wire() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;

            let json_prime = read_publish_payload(&mut server_stream).await;
            assert_eq!(json_prime["print"]["command"], "extrusion_cali_get");
            assert_eq!(json_prime["print"]["filament_id"], "GFA01");
            assert_eq!(json_prime["print"]["nozzle_diameter"], "0.4");

            let json_real = read_publish_payload(&mut server_stream).await;
            assert_eq!(json_real["print"]["filament_id"], "GFA01");
            assert_eq!(json_real["print"]["nozzle_diameter"], "0.4");

            reports
                .publish(&mut server_stream, k_profile_response(2).as_bytes())
                .await;
        })
        .await;
    let resp = client
        .get_k_profiles(Some("GFA01"), Some("0.4"))
        .await
        .expect("filament-scoped get_k_profiles failed");
    assert_eq!(resp.print.filaments.len(), 1);

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_get_k_profiles_manual_prime_skip() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;

            // With manual priming, only one command should be sent
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "extrusion_cali_get");

            // Send response and wait for client's PUBACK
            reports
                .publish(&mut server_stream, k_profile_response(1).as_bytes())
                .await;
        })
        .await;
    client.set_k_profile_primed(true);

    let resp = client
        .get_k_profiles(None, None)
        .await
        .expect("get_k_profiles failed");
    assert_eq!(resp.print.command, "extrusion_cali_get");

    broker_task.await.expect("Broker task panicked");
}

/// `request_k_profiles()` primes once per connection, publishing the prime with no handle, and
/// delivers its reply as a `Command` event.
#[tokio::test]
async fn test_request_k_profiles_primes_once_and_replies_as_a_command_event() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;

            let prime = read_publish_payload(&mut server_stream).await;
            assert_eq!(prime["print"]["command"], "extrusion_cali_get");
            assert_eq!(
                prime["print"]["sequence_id"],
                (SEQUENCE_ID_FLOOR + 1).to_string()
            );
            let real = read_publish_payload(&mut server_stream).await;
            assert_eq!(
                real["print"]["sequence_id"],
                (SEQUENCE_ID_FLOOR + 2).to_string()
            );
            reports
                .publish(&mut server_stream, k_profile_response(2).as_bytes())
                .await;

            // Already primed: the next request is the very next sequence id, with no prime.
            let second = read_publish_payload(&mut server_stream).await;
            assert_eq!(
                second["print"]["sequence_id"],
                (SEQUENCE_ID_FLOOR + 3).to_string()
            );
        })
        .await;

    let handle = client
        .request_k_profiles(None, None)
        .await
        .expect("request_k_profiles");
    assert_eq!(handle.ack(), AckExpectation::Echoes);
    match client.poll_telemetry().await.expect("poll_telemetry") {
        TelemetryEvent::Command(resolution, Some(msg)) => {
            assert_eq!(resolution.handle, handle);
            let resp = ExtrusionCaliGetResponse::from_reply(&msg.payload)
                .expect("an extrusion_cali_get reply")
                .expect("parses");
            assert_eq!(resp.print.filaments[0].filament_id, "GFA01");
        }
        other => panic!("expected a Command event with its message, got {other:?}"),
    }

    client
        .request_k_profiles(None, None)
        .await
        .expect("second request");
    broker_task.await.expect("Broker task panicked");
}

/// #718: the prime is never answered, so it must not arm write-zombie correlation on its own
/// key; the real request's reply clears the timer.
#[tokio::test]
async fn test_unanswered_k_profile_prime_does_not_leave_a_write_zombie() {
    for inline in [true, false] {
        let (mut client, broker_task) =
            with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
                let mut reports = ReportPublisher::new(SERIAL);
                handle_mqtt_handshake(&mut server_stream).await;
                let _prime = read_publish_payload(&mut server_stream).await;
                let _real = read_publish_payload(&mut server_stream).await;
                // Only the real request is answered.
                reports
                    .publish(&mut server_stream, k_profile_response(2).as_bytes())
                    .await;
            })
            .await;

        if inline {
            client
                .get_k_profiles(None, None)
                .await
                .expect("get_k_profiles");
        } else {
            client
                .request_k_profiles(None, None)
                .await
                .expect("request_k_profiles");
            assert!(matches!(
                client.poll_telemetry().await.expect("poll_telemetry"),
                TelemetryEvent::Command(..)
            ));
        }
        let liveness = client
            .mqtt()
            .await
            .expect("mqtt")
            .tick_zombie_check(MQTT_ZOMBIE_TIMEOUT_SECS + 1);
        assert!(liveness.is_ok(), "inline={inline}: {liveness:?}");
        broker_task.await.expect("Broker task panicked");
    }
}

#[test]
fn test_extrusion_cali_get_from_reply_parses_fills_diameters_and_flags_malformed() {
    assert!(
        ExtrusionCaliGetResponse::from_reply(br#"{"print":{"command":"push_status"}}"#).is_none()
    );
    assert!(ExtrusionCaliGetResponse::from_reply(b"not json").is_none());
    assert!(matches!(
        ExtrusionCaliGetResponse::from_reply(
            br#"{"print":{"command":"extrusion_cali_get","sequence_id":"1","filaments":"x"}}"#
        ),
        Some(Err(Error::Serialization(_)))
    ));
    // An entry without its own `nozzle_diameter` takes the envelope's.
    let reply = br#"{"print":{"command":"extrusion_cali_get","sequence_id":"1","nozzle_diameter":"0.4","filaments":[{"cali_idx":4,"filament_id":"GFA01","nozzle_id":"HS00-0.4","extruder_id":0,"name":"Test PLA","k_value":"0.022000","setting_id":"GFSA00"}]}}"#;
    let resp = ExtrusionCaliGetResponse::from_reply(reply)
        .expect("a reply")
        .expect("parses");
    assert_eq!(
        resp.print.filaments[0].nozzle_diameter.as_deref(),
        Some("0.4")
    );
}

// Sequence ID correlation hygiene

#[tokio::test]
async fn test_get_k_profiles_ignores_mismatched_sequence_id() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;

            // Manual priming, only one command should be sent
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "extrusion_cali_get");

            // A decoy response with the right command but a sequence ID that doesn't
            // belong to us (e.g. a second MQTT client querying the same printer).
            reports
                .publish(&mut server_stream, K_PROFILE_RESPONSE_DECOY_SEQ.as_bytes())
                .await;

            // Then the real response, correctly sequenced.
            reports
                .publish(&mut server_stream, k_profile_response(1).as_bytes())
                .await;
        })
        .await;
    client.set_k_profile_primed(true);

    let resp = client
        .get_k_profiles(None, None)
        .await
        .expect("get_k_profiles should skip the decoy and find the real response");

    // Must be the real response's filament, not the decoy's.
    assert_eq!(resp.print.filaments[0].filament_id, "GFA01");
    assert_ne!(resp.print.filaments[0].filament_id, "DECOY01");

    broker_task.await.expect("Broker task panicked");
}

// ============================================================================
// Print-state gates (issue #231)
// ============================================================================

/// `skip_objects` must refuse once telemetry confirms no job is loaded — its object IDs are
/// `identify_id` values from the loaded 3MF, so they reference nothing when idle.
#[tokio::test]
async fn test_skip_objects_refuses_when_idle() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, br#"{"print":{"gcode_state":"IDLE"}}"#)
                .await;
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert_eq!(client.telemetry().print_status(), Some(PrintStatus::Idle));

    assert!(matches!(
        client.skip_objects(vec![1, 2]).await,
        Err(Error::InvalidState(_))
    ));

    broker_task.await.expect("Broker task panicked");
}

/// `PAUSE` is a legitimate skip window (inspect a failed part, skip it, resume), so the gate
/// must let it through and actually publish.
#[tokio::test]
async fn test_skip_objects_allowed_when_paused() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, br#"{"print":{"gcode_state":"PAUSE"}}"#)
                .await;

            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["print"]["command"], "skip_objects");
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    assert_eq!(client.telemetry().print_status(), Some(PrintStatus::Paused));

    client
        .skip_objects(vec![3])
        .await
        .expect("skip_objects should be allowed while paused");

    broker_task.await.expect("Broker task panicked");
}

/// An empty `obj_list` cannot skip anything, so it is rejected as a bad argument before the
/// state gate is even consulted.
#[tokio::test]
async fn test_skip_objects_rejects_empty_object_ids() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;
    assert!(matches!(
        client.skip_objects(vec![]).await,
        Err(Error::InvalidArgument(_))
    ));

    broker_task.await.expect("Broker task panicked");
}

/// `pause`/`resume`/`stop` are deliberately **not** gated on `gcode_state`, and this guards that
/// against a well-meaning future "fix" that generalizes `skip_objects`' gate across the lifecycle
/// calls. (`resume` has a separate `job_attr` gate, tested below.)
///
/// Three independent reasons, all load-bearing: no upstream gates these on `gcode_state`; the
/// gate would read a *cached* value, so a stale `IDLE` would refuse a real abort; and the CLI's
/// `probe` sends pause/resume while idle on purpose to document firmware behavior, which a
/// client-side refusal would silently defeat.
#[tokio::test]
async fn test_lifecycle_commands_are_not_state_gated() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, br#"{"print":{"gcode_state":"IDLE"}}"#)
                .await;

            for expected in ["pause", "resume", "stop"] {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], expected);
            }
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");
    // Cache now definitively reads Idle — the state a gate would refuse on.
    assert_eq!(client.telemetry().print_status(), Some(PrintStatus::Idle));

    client
        .pause_print()
        .await
        .expect("pause_print must remain ungated");
    client
        .resume_print()
        .await
        .expect("resume_print must remain ungated");
    client
        .stop_print()
        .await
        .expect("stop_print must remain ungated");

    broker_task.await.expect("Broker task panicked");
}

/// A `job_attr` job state (bits 4-7) above 1, as for a laser job, refuses every command that
/// resumes, on the client and on the MQTT view, and keeps doing so across a frame without
/// `job_attr`. Pausing, stopping and the non-resuming answers are still sent: the broker's first
/// packets are those, so no refused command was published.
///
/// **Synthetic report:** no capture shows a laser job.
#[tokio::test]
async fn test_resume_is_refused_for_a_job_only_resumable_at_the_printer() {
    const CODE: u32 = 0x0500_C010;
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            for report in [
                br#"{"print":{"gcode_state":"PAUSE","job_attr":33}}"#.as_slice(),
                br#"{"print":{"mc_percent":5}}"#.as_slice(),
            ] {
                reports.publish(&mut server_stream, report).await;
            }
            for expected in ["pause", "stop", "stop", "ams_control", "ams_control"] {
                let json = read_publish_payload(&mut server_stream).await;
                assert_eq!(json["print"]["command"], expected);
                assert_ne!(json["print"]["param"], "resume");
            }
        })
        .await;
    for _ in 0..2 {
        client
            .poll_telemetry()
            .await
            .expect("poll_telemetry failed");
    }

    let mut refused = vec![
        ("resume_print", client.resume_print().await),
        (
            "resume_print_after_error",
            client.resume_print_after_error(CODE).await,
        ),
        (
            "ignore_error_and_resume",
            client.ignore_error_and_resume(CODE).await,
        ),
        (
            "dismiss_error",
            client
                .dismiss_error(CODE, bambino::client::IdleIgnoreScope::Once)
                .await,
        ),
        ("retry_filament_load", client.retry_filament_load().await),
    ];
    {
        let mut channels = client.channels();
        refused.push(("resume_print", channels.mqtt.resume_print().await));
        refused.push((
            "resume_print_after_error",
            channels.mqtt.resume_print_after_error(CODE).await,
        ));
        refused.push((
            "ignore_error_and_resume",
            channels.mqtt.ignore_error_and_resume(CODE).await,
        ));
    }
    for (method, result) in refused {
        let Err(Error::InvalidState(message)) = result else {
            panic!("{method} must be refused: {result:?}");
        };
        assert!(message.contains(method), "{message}");
    }

    client.pause_print().await.expect("pause_print");
    client.stop_print().await.expect("stop_print");
    client
        .stop_print_after_error(CODE)
        .await
        .expect("stop_print_after_error");
    client
        .confirm_filament_loaded()
        .await
        .expect("confirm_filament_loaded");
    client
        .abort_filament_change()
        .await
        .expect("abort_filament_change");

    broker_task.await.expect("Broker task panicked");
}

/// The `job_attr` values real printers report (job state 0 or 1) allow the resume, and a new
/// value replaces a refusing one.
#[tokio::test]
async fn test_resume_is_allowed_for_ordinary_job_attr_values() {
    const VALUES: [u32; 5] = [0, 3, 33, 17, 18];
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            for value in VALUES {
                let report = format!(r#"{{"print":{{"job_attr":{value}}}}}"#);
                reports.publish(&mut server_stream, report.as_bytes()).await;
                if value != 33 {
                    let json = read_publish_payload(&mut server_stream).await;
                    assert_eq!(json["print"]["command"], "resume");
                }
            }
        })
        .await;
    for value in VALUES {
        client
            .poll_telemetry()
            .await
            .expect("poll_telemetry failed");
        assert_eq!(
            client.resume_print().await.is_ok(),
            value != 33,
            "job_attr {value}"
        );
    }
    broker_task.await.expect("Broker task panicked");
}

/// A `print` object past the full-report key threshold, listing the given light nodes.
fn full_report_with_lights(nodes: &[&str]) -> Vec<u8> {
    let lights: Vec<String> = nodes
        .iter()
        .map(|node| format!(r#"{{"node":"{node}","mode":"on"}}"#))
        .collect();
    let filler: Vec<String> = (0..40).map(|i| format!(r#""filler_{i}":{i}"#)).collect();
    format!(
        r#"{{"print":{{{},"lights_report":[{}]}}}}"#,
        filler.join(","),
        lights.join(",")
    )
    .into_bytes()
}

#[tokio::test]
async fn test_set_led_refuses_a_node_missing_from_a_full_lights_report() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    &full_report_with_lights(&["chamber_light", "work_light"]),
                )
                .await;
            // Only the allowed node's command may be published; the refused one sent nothing.
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["system"]["led_node"], "work_light");
        })
        .await;

    // Before any report: allowed in principle.
    assert!(
        client
            .telemetry()
            .capabilities()
            .light_support(bambino::client::LedNode::Chamber2)
            .is_supported()
    );
    client.poll_telemetry().await.expect("full report");

    let refused = client
        .set_led(bambino::client::LedNode::Chamber2, true)
        .await;
    assert!(matches!(
        refused,
        Err(bambino::error::Error::ModelMismatch(_))
    ));
    client
        .set_led(bambino::client::LedNode::Work, true)
        .await
        .expect("a listed node is allowed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_set_led_allowed_before_any_report_and_after_an_incremental_one() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::X1C, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["system"]["led_node"], "chamber_light2");
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"lights_report":[{"node":"chamber_light","mode":"on"}]}}"#,
                )
                .await;
            let json = read_publish_payload(&mut server_stream).await;
            assert_eq!(json["system"]["led_node"], "chamber_light2");
        })
        .await;

    client
        .set_led(bambino::client::LedNode::Chamber2, true)
        .await
        .expect("allowed before any report");
    client.poll_telemetry().await.expect("incremental report");
    client
        .set_led(bambino::client::LedNode::Chamber2, true)
        .await
        .expect("an incremental frame never settles absence");

    broker_task.await.expect("Broker task panicked");
}
// ============================================================================
// start_print's AMS routing refusals (#726)
// ============================================================================

/// Unit 0 with trays 0 and 1, an A2L-attached AMS Lite (wire id 16, normalized to 6) with tray 0, and the single-nozzle external spool.
const ROUTING_REPORT: &[u8] = br#"{"print":{"command":"push_status","sequence_id":"1","ams":{"ams":[{"id":"0","tray":[{"id":"0"},{"id":"1"}]},{"id":"16","tray":[{"id":"0"}]}]},"vt_tray":{"id":"254"}}}"#;
/// As [`ROUTING_REPORT`], but the printer reports no external spool.
const NO_SPOOL_REPORT: &[u8] = br#"{"print":{"command":"push_status","sequence_id":"1","ams":{"ams":[{"id":"0","tray":[{"id":"0"}]}]}}}"#;
/// A report with no `ams` key at all.
const NO_AMS_REPORT: &[u8] = br#"{"print":{"command":"push_status","sequence_id":"1"}}"#;
/// A dual-nozzle printer's report: unit 0 and the deputy external spool only.
const DUAL_REPORT: &[u8] = br#"{"print":{"command":"push_status","sequence_id":"1","ams":{"ams":[{"id":"0","tray":[{"id":"0"}]}]},"vir_slot":[{"id":"254"}]}}"#;

/// Runs `start_print(config)` after polling `report` on a `model` client.
///
/// Returns its outcome with the `project_file` the broker saw (`None` when the client
/// published nothing).
async fn start_after_report(
    model: PrinterModel,
    report: &'static [u8],
    config: &PrintJobConfig,
) -> (Result<(), Error>, Option<serde_json::Value>) {
    let (mut client, broker) = with_broker(SERIAL, model, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        ReportPublisher::new(SERIAL)
            .publish(&mut server, report)
            .await;
        tokio::time::timeout(
            std::time::Duration::from_millis(200),
            read_publish_payload(&mut server),
        )
        .await
        .ok()
    })
    .await;
    client.poll_telemetry().await.expect("report");
    let result = client.start_print(config).await.map(|_| ());
    (result, broker.await.expect("broker"))
}

fn routing_job() -> PrintJobConfig {
    PrintJobConfig::new("job.3mf", "Metadata/plate_1.gcode").model_unchecked()
}

fn entry(ams_id: u8, slot_id: u8) -> bambino::ams::AmsMapping2Entry {
    bambino::ams::AmsMapping2Entry { ams_id, slot_id }
}

/// A plate that uses filament 1 (PLA, white).
fn one_filament_plate() -> bambino::ftps::project::PlateFilaments {
    bambino::ftps::project::parse_slice_info(
        r##"<config><plate><metadata key="index" value="1"/>
        <filament id="1" tray_info_idx="GFA00" type="PLA" color="#FFFFFF"/></plate></config>"##,
        1,
    )
    .expect("plate 1")
}

fn loaded_ams() -> bambino::types::telemetry::AmsStatusReport {
    serde_json::from_str(
        r#"{"ams":[{"id":"0","tray":[
            {"id":"1","tray_type":"PLA","tray_color":"FFFFFFFF","tray_info_idx":"GFA00"}]}]}"#,
    )
    .expect("ams report")
}

fn derived(
    ams: Option<&bambino::types::telemetry::AmsStatusReport>,
) -> bambino::ams::AmsMappingResult {
    bambino::ams::derive_ams_mapping(
        &one_filament_plate(),
        ams,
        &[],
        bambino::ams::MappingNozzles::Single,
    )
}

#[tokio::test]
async fn test_start_print_refuses_no_mapping_unless_the_external_spool_is_chosen() {
    // Refused before telemetry is looked at, so no report is needed.
    let (mut client, broker) = connect_idle_client(PrinterModel::P1S).await;
    let result = client.start_print(&routing_job()).await;
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m))
            if m.contains("with_ams_mapping_result") && m.contains("with_ams_mapping2") && m.contains("external_spool()")),
        "{result:?}"
    );
    assert_nothing_published(&mut broker.await.expect("broker")).await;

    let (result, sent) = start_after_report(
        PrinterModel::P1S,
        ROUTING_REPORT,
        &routing_job().external_spool(),
    )
    .await;
    result.expect("the external spool was chosen");
    let json = sent.expect("published");
    assert_eq!(json["print"]["use_ams"], false);
    assert_eq!(json["print"]["ams_mapping"], "");
}

/// A channel assigned to `config.ams` directly that goes out as `-1` maps nothing (#820).
#[tokio::test]
async fn test_start_print_refuses_a_flat_mapping_sent_as_unmapped() {
    let mut config = routing_job();
    // 247 is a rack printer's external input, which a P1S doesn't have.
    config.ams = Some(bambino::mqtt::AmsSource::Flat(vec![100, 247, -1]));
    let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("maps no filament")),
        "{result:?}"
    );
    assert!(sent.is_none(), "nothing is published: {sent:?}");
}

#[tokio::test]
async fn test_start_print_refuses_a_result_with_an_unmatched_filament() {
    let unmatched = derived(None);
    assert_eq!(unmatched.unmatched().count(), 1);
    let config = routing_job().with_ams_mapping_result(unmatched.clone());
    let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("[1]")),
        "{result:?}"
    );
    assert!(sent.is_none(), "nothing is published: {sent:?}");

    // The user's own choice goes through the hand-picked path.
    let config = routing_job().with_ams_mapping2(vec![entry(0, 1)]);
    let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
    result.expect("a hand-picked mapping");
    assert!(sent.is_some());

    // A complete result sends what with_ams_mapping2 sends for the same entries.
    let complete = derived(Some(&loaded_ams()));
    assert!(complete.is_complete());
    assert_eq!(complete.mapping2(), [entry(0, 1)]);
    let config = routing_job().with_ams_mapping_result(complete);
    let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
    result.expect("a complete result");
    let json = sent.expect("published");
    assert_eq!(json["print"]["use_ams"], true);
    assert_eq!(json["print"]["ams_mapping"], serde_json::json!([1]));
    assert_eq!(
        json["print"]["ams_mapping2"],
        serde_json::json!([{"ams_id": 0, "slot_id": 1}])
    );
}

#[tokio::test]
async fn test_start_print_unmatched_applies_only_while_ams_is_the_derived_mapping() {
    // `ams` is a public field: assigning the caller's own mapping after the derived result
    // leaves the unmatched list behind, which no longer describes the mapping.
    let mut config = routing_job().with_ams_mapping_result(derived(None));
    config.ams = Some(bambino::mqtt::AmsSource::Structured(vec![entry(0, 1)]));
    let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
    result.expect("the caller's own mapping replaced the derived one");
    assert!(sent.is_some());

    // Still the derived mapping: refused.
    let config = routing_job().with_ams_mapping_result(derived(None));
    let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("[1]")),
        "{result:?}"
    );
    assert!(sent.is_none());

    // A hand-picked mapping with an entry left unmapped is sent: it can't be told from an
    // index the plate doesn't use.
    let config = routing_job()
        .with_ams_mapping2(vec![entry(0, 1), bambino::ams::AmsMapping2Entry::UNMAPPED]);
    let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
    result.expect("a partly unmapped hand-picked mapping");
    assert!(sent.is_some());
}

#[tokio::test]
async fn test_start_print_refuses_a_mapping_that_maps_nothing() {
    for config in [
        routing_job().with_ams_mapping2(vec![bambino::ams::AmsMapping2Entry::UNMAPPED; 2]),
        routing_job().with_ams_mapping2(Vec::new()),
        routing_job().with_ams(vec![-1, -1]),
    ] {
        let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
        assert!(
            matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("external_spool()")),
            "{config:?}: {result:?}"
        );
        assert!(sent.is_none(), "nothing is published: {sent:?}");
    }
}

/// More than 32 entries hang an H3C or H2D at the start of the print (#893).
#[tokio::test]
async fn test_start_print_cuts_an_unmapped_tail_and_refuses_a_mapped_one() {
    let unmapped = bambino::ams::AmsMapping2Entry::UNMAPPED;
    let mut entries = vec![unmapped; 35];
    entries[0] = entry(0, 1);
    let mut channels = vec![-1; 35];
    channels[0] = 1;

    for config in [
        routing_job().with_ams_mapping2(entries.clone()),
        routing_job().with_ams(channels.clone()),
    ] {
        let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
        result.expect("only unmapped entries are past the limit");
        let json = sent.expect("published");
        assert_eq!(json["print"]["ams_mapping"].as_array().unwrap().len(), 32);
        if let Some(mapping2) = json["print"]["ams_mapping2"].as_array() {
            assert_eq!(mapping2.len(), 32);
        }
    }

    entries[33] = entry(0, 0);
    channels[33] = 0;
    for config in [
        routing_job().with_ams_mapping2(entries),
        routing_job().with_ams(channels),
    ] {
        let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
        assert!(
            matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("filament 34")),
            "{result:?}"
        );
        assert!(sent.is_none(), "nothing is published: {sent:?}");
    }
}

#[tokio::test]
async fn test_start_print_refuses_without_telemetry() {
    for config in [
        routing_job().with_ams_mapping2(vec![entry(0, 0)]),
        routing_job().with_ams(vec![0]),
        routing_job().external_spool(),
    ] {
        let (result, sent) = start_after_report(PrinterModel::P1S, NO_AMS_REPORT, &config).await;
        assert!(
            matches!(&result, Err(Error::InvalidState(m)) if m.contains("poll telemetry")),
            "{result:?}"
        );
        assert!(sent.is_none(), "nothing is published: {sent:?}");
    }
}

#[tokio::test]
async fn test_start_print_checks_the_mapped_slot_against_the_report() {
    // Unit 0 has trays 0 and 1; the A2L's AMS Lite is reported as id 16 and kept as 6.
    for (ams_id, slot_id) in [(0, 2), (1, 0), (5, 0), (0, 4)] {
        let config = routing_job().with_ams_mapping2(vec![entry(ams_id, slot_id)]);
        let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
        assert!(
            matches!(&result, Err(Error::InvalidState(m))
                if m.contains(&format!("ams_id {ams_id} slot {slot_id}"))),
            "({ams_id}, {slot_id}): {result:?}"
        );
        assert!(sent.is_none(), "nothing is published: {sent:?}");
    }
    // A partly unmapped mapping is checked only where it maps something.
    for mapping2 in [
        vec![entry(0, 1)],
        vec![entry(0, 0), bambino::ams::AmsMapping2Entry::UNMAPPED],
        vec![entry(16, 0)],
        vec![entry(6, 0)],
    ] {
        let config = routing_job().with_ams_mapping2(mapping2.clone());
        let (result, sent) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
        result.unwrap_or_else(|e| panic!("{mapping2:?}: {e:?}"));
        assert!(sent.is_some(), "{mapping2:?}");
    }
}

#[tokio::test]
async fn test_start_print_checks_the_external_spool_against_the_report() {
    // A single-nozzle printer needs `vt_tray`.
    let config = routing_job().with_ams_mapping2(vec![entry(255, 0)]);
    let (result, _) = start_after_report(PrinterModel::P1S, ROUTING_REPORT, &config).await;
    result.expect("vt_tray reported");
    let (result, sent) = start_after_report(PrinterModel::P1S, NO_SPOOL_REPORT, &config).await;
    assert!(matches!(&result, Err(Error::InvalidState(_))), "{result:?}");
    assert!(sent.is_none());
    let (result, sent) = start_after_report(
        PrinterModel::P1S,
        NO_SPOOL_REPORT,
        &routing_job().external_spool(),
    )
    .await;
    assert!(
        matches!(&result, Err(Error::InvalidState(m)) if m.contains("external spool")),
        "{result:?}"
    );
    assert!(sent.is_none());

    // A dual-nozzle printer needs the `vir_slot` entry with that id.
    let deputy = routing_job().with_ams_mapping2(vec![entry(254, 0)]);
    let (result, _) = start_after_report(PrinterModel::H2D, DUAL_REPORT, &deputy).await;
    result.expect("vir_slot 254 reported");
    let main = routing_job().with_ams_mapping2(vec![entry(255, 0)]);
    let (result, sent) = start_after_report(PrinterModel::H2D, DUAL_REPORT, &main).await;
    assert!(matches!(&result, Err(Error::InvalidState(_))), "{result:?}");
    assert!(sent.is_none());
}

// ============================================================================
// start_print's opt-in material check (#772)
// ============================================================================

/// Unit 0 with a PLA tray 0 and an empty tray 1, and a single-nozzle external spool set to PLA.
const MATERIAL_REPORT: &[u8] = br#"{"print":{"command":"push_status","sequence_id":"1","ams":{"ams":[{"id":"0","tray":[{"id":"0","tray_type":"PLA","tray_info_idx":"GFA00"},{"id":"1","tray_type":""}]}]},"vt_tray":{"id":"254","tray_type":"PLA","tray_info_idx":"GFA00"}}}"#;

/// A plate `plate` that uses filament 1, of material `material`.
fn material_plate(material: &str, plate: u32) -> bambino::ftps::project::PlateFilaments {
    bambino::ftps::project::parse_slice_info(
        &format!(
            r##"<config><plate><metadata key="index" value="{plate}"/>
            <filament id="1" tray_info_idx="GFG00" type="{material}" color="#FFFFFF"/></plate></config>"##
        ),
        plate,
    )
    .expect("plate")
}

/// As [`start_after_report`], keeping what `start_print` returns.
async fn started_after_report(
    model: PrinterModel,
    report: &'static [u8],
    config: &PrintJobConfig,
) -> (
    Result<bambino::client::PrintStarted, Error>,
    Option<serde_json::Value>,
) {
    let (mut client, broker) = with_broker(SERIAL, model, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        ReportPublisher::new(SERIAL)
            .publish(&mut server, report)
            .await;
        tokio::time::timeout(
            std::time::Duration::from_millis(200),
            read_publish_payload(&mut server),
        )
        .await
        .ok()
    })
    .await;
    client.poll_telemetry().await.expect("report");
    let result = client.start_print(config).await;
    (result, broker.await.expect("broker"))
}

#[tokio::test]
async fn test_require_matching_materials_refuses_a_blocking_finding_and_publishes_nothing() {
    use bambino::ams::MappingIssue;
    let plate = material_plate("PETG", 1);
    // PETG on a PLA tray and on an empty tray. (A tray the report lacks is refused earlier, by
    // the telemetry check, as `InvalidState`.)
    for (mapping, expect_differs) in [(entry(0, 0), true), (entry(0, 1), false)] {
        let config = routing_job()
            .with_ams_mapping2(vec![mapping.clone()])
            .require_matching_materials(plate.clone());
        let (result, sent) =
            started_after_report(PrinterModel::P1S, MATERIAL_REPORT, &config).await;
        let Err(Error::MappingMismatch(findings)) = result else {
            panic!("{mapping:?}: {result:?}");
        };
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].filament_id, 1);
        assert_eq!(
            matches!(findings[0].issue, MappingIssue::MaterialDiffers { .. }),
            expect_differs,
            "{findings:?}"
        );
        assert!(sent.is_none(), "nothing is published: {sent:?}");
    }

    // Without the opt-in, the same mismatch is published.
    let config = routing_job().with_ams_mapping2(vec![entry(0, 0)]);
    let (result, sent) = started_after_report(PrinterModel::P1S, MATERIAL_REPORT, &config).await;
    assert!(result.expect("sent as before").findings.is_empty());
    assert!(sent.is_some());

    // A matching material goes through.
    let config = routing_job()
        .with_ams_mapping2(vec![entry(0, 0)])
        .require_matching_materials(material_plate("PLA", 1));
    let (result, sent) = started_after_report(PrinterModel::P1S, MATERIAL_REPORT, &config).await;
    assert!(result.expect("matching").findings.is_empty());
    assert!(sent.is_some());
}

#[tokio::test]
async fn test_require_matching_materials_returns_warnings_from_a_started_job() {
    use bambino::ams::MappingIssue;
    // The external spool is set to PLA; the file wants PETG: a warning, not a refusal.
    let config = routing_job()
        .with_ams_mapping2(vec![entry(255, 0)])
        .require_matching_materials(material_plate("PETG", 1));
    let (result, sent) = started_after_report(PrinterModel::P1S, MATERIAL_REPORT, &config).await;
    let started = result.expect("a warning doesn't refuse");
    assert!(sent.is_some());
    assert_eq!(started.findings.len(), 1);
    assert_eq!(started.findings[0].filament_id, 1);
    assert!(matches!(
        started.findings[0].issue,
        MappingIssue::ExternalSpoolMaterialDiffers { .. }
    ));

    // The same through the chosen external spool.
    let config = routing_job()
        .external_spool()
        .require_matching_materials(material_plate("PETG", 1));
    let (result, _) = started_after_report(PrinterModel::P1S, MATERIAL_REPORT, &config).await;
    assert_eq!(result.expect("external spool").findings.len(), 1);
}

#[tokio::test]
async fn test_require_matching_materials_refuses_another_plates_filaments() {
    let config = routing_job()
        .with_ams_mapping2(vec![entry(0, 0)])
        .require_matching_materials(material_plate("PLA", 2));
    let (result, sent) = started_after_report(PrinterModel::P1S, MATERIAL_REPORT, &config).await;
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("plate 2")),
        "{result:?}"
    );
    assert!(sent.is_none());
}

#[tokio::test]
async fn test_check_ams_mapping_reports_without_sending() {
    let (mut client, broker) = with_broker(SERIAL, PrinterModel::P1S, |mut server| async move {
        handle_mqtt_handshake(&mut server).await;
        ReportPublisher::new(SERIAL)
            .publish(&mut server, MATERIAL_REPORT)
            .await;
    })
    .await;
    let config = routing_job().with_ams_mapping2(vec![entry(0, 0)]);
    let plate = material_plate("PETG", 1);
    // No report yet.
    assert!(matches!(
        client.check_ams_mapping(&plate, &config),
        Err(Error::InvalidState(_))
    ));
    client.poll_telemetry().await.expect("report");
    let findings = client.check_ams_mapping(&plate, &config).expect("checked");
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].to_string(),
        "filament 1: PETG mapped to AMS 0 slot 0, which holds PLA"
    );
    broker.await.expect("broker");
}
