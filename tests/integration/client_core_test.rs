//! # Client Coordinator — Core Behavioral Verification
//!
//! Split from `client_test.rs` (see issue #35); safety boundaries, temperature
//! clamps, fan step calculations, and G-code wrapping heuristics.

use bambino::client::{BuzzerMode, FanTarget};
use bambino::error::Error;
use bambino::models::PrinterModel;

use crate::client_negative_test::assert_nothing_published;
use crate::common::client::{SERIAL, X1_SERIAL, connect_idle_client, with_broker};
use crate::common::mock_mqtt::{
    ReportPublisher, handle_mqtt_handshake, read_gcode_param, read_publish_payload,
};

// ============================================================================
// Core behavioral verification cases
// ============================================================================

#[tokio::test]
async fn test_homing_safety_interlocks() {
    // CoreXY Bed-on-Z initialization
    let (mut client_x1c, broker_task) = with_broker(
        X1_SERIAL,
        PrinterModel::X1C,
        |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            // Verify Bed-on-Z Safe Homing Command (Bare G28)
            assert_eq!(read_gcode_param(&mut server_stream).await, "G28\n");
        },
    )
    .await;

    // Assert public serial and model getters expose the correct fields
    assert_eq!(client_x1c.serial(), X1_SERIAL);
    assert_eq!(client_x1c.model(), PrinterModel::X1C);

    // Bed-on-Z Safety Guard Verification: home_z_only_danger must return ModelMismatch
    let err_res = client_x1c.home_z_only().await;
    assert!(matches!(err_res, Err(Error::ModelMismatch(_))));

    // Standard homing should succeed with bare G28
    client_x1c.home_all().await.expect("G28 homing failed");

    // Bed-Slinger initialization

    let (mut client_a1, broker_task_a1) = with_broker(
        "039000000000000",
        PrinterModel::A1,
        |mut server_stream_a1| async move {
            handle_mqtt_handshake(&mut server_stream_a1).await;
            // Verify Bed-Slinger homing parameters write G28 Z to the stream
            assert_eq!(read_gcode_param(&mut server_stream_a1).await, "G28 Z\n");
        },
    )
    .await;

    // Bed-Slingers do not share upward bed collision hazards; G28 Z homing is permitted
    client_a1
        .home_z_only()
        .await
        .expect("A1 Z-only homing failed");

    broker_task.await.expect("X1C broker task panicked");
    broker_task_a1.await.expect("A1 broker task panicked");
}

#[tokio::test]
async fn test_kinematic_and_extrusion_moves() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            // Read Z move packet: BambuStudio's M211 save/enable/restore and reference coordinate wraps
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M211 S\nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91\nG0 Z10.00 F900\nG90\nM1002 pop_ref_mode\nM211 R\n"
            );

            // Read X move packet: plain relative move G91 -> G0 -> G90
            assert_eq!(read_gcode_param(&mut server_stream).await, "G91\nG0 X-15.50 F6000\nG90\n");

            // Read relative manual extrusion packet
            assert_eq!(read_gcode_param(&mut server_stream).await, "M83\nG0 E10.00 F900\n");
            })
        .await;

    client
        .move_relative(bambino::client::Axis::Z, 10.0, Some(900))
        .await
        .expect("Z move failed");
    client
        .move_relative(bambino::client::Axis::X, -15.5, Some(6000))
        .await
        .expect("X move failed");
    client
        .extrude(Some(10.0), Some(900))
        .await
        .expect("Extrusion failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_move_relative_zero_distance_is_noop() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            // Only the non-zero X move below should reach the wire — the zero-distance Z and X
            // calls must short-circuit before publishing anything. If either zero-distance call
            // incorrectly published, this would be the first packet read instead, and the
            // assertion below would fail on mismatched params.
            let json_x = read_publish_payload(&mut server_stream).await;
            assert_eq!(json_x["print"]["param"], "G91\nG0 X5.00 F1000\nG90\n");
            json_x
        })
        .await;

    // Zero-distance Z move: must be a no-op (Ok(None), no travel-limit error, no wire traffic) —
    // not the misleading "exceeds model travel limits" error `relative_z_move_gcode` would
    // otherwise collapse it into (it returns the same empty string for zero and out-of-range).
    let z_result = client
        .move_relative(bambino::client::Axis::Z, 0.0, Some(900))
        .await
        .expect("zero-distance Z move should succeed as a no-op");
    assert_eq!(
        z_result, None,
        "a no-op move publishes nothing, so has no handle"
    );

    // Zero-distance X move: same no-op contract, off the Z-only travel-limit code path.
    let x_zero_result = client
        .move_relative(bambino::client::Axis::X, 0.0, Some(1000))
        .await
        .expect("zero-distance X move should succeed as a no-op");
    assert_eq!(
        x_zero_result, None,
        "a no-op move publishes nothing, so has no handle"
    );

    // Non-zero move on the same client still publishes normally, and its handle names exactly
    // what reached the wire (issue #283).
    let handle = client
        .move_relative(bambino::client::Axis::X, 5.0, Some(1000))
        .await
        .expect("non-zero X move failed")
        .expect("a published move must return a handle");

    let json_x = broker_task.await.expect("Broker task panicked");
    assert_eq!(handle.command(), "gcode_line");
    assert_eq!(
        json_x["print"]["sequence_id"],
        handle.sequence_id().to_string(),
        "the handle must carry the sequence_id the printer will echo, not the MQTT packet id"
    );
    assert_eq!(handle.ack(), bambino::client::AckExpectation::Echoes);
}

#[tokio::test]
async fn test_move_relative_z_still_rejects_out_of_range_distance() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    // P1S z_max is 256.0mm — a non-zero distance exceeding that must still surface the
    // travel-limit error, confirming the zero-distance short-circuit didn't swallow this case.
    let result = client
        .move_relative(bambino::client::Axis::Z, 300.0, Some(900))
        .await;
    assert!(matches!(result, Err(Error::ModelMismatch(_))));

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_move_relative_x_rejects_out_of_range_distance() {
    // X/Y moves previously had no distance cap at all, unlike Z. P1S x_max is
    // 256.0mm — a distance exceeding that must be rejected the same way Z's out-of-range
    // case already is.

    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    let result = client
        .move_relative(bambino::client::Axis::X, 300.0, Some(3000))
        .await;
    assert!(matches!(result, Err(Error::ModelMismatch(_))));

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_move_relative_none_feedrate_sends_jog_speed() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "G91\nG0 X10.00 F3000\nG90\n"
            );
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M211 S\nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91\nG0 Z1.00 F900\nG90\nM1002 pop_ref_mode\nM211 R\n"
            );
        })
        .await;

    client
        .move_relative(bambino::client::Axis::X, 10.0, None)
        .await
        .expect("X jog failed");
    client
        .move_relative(bambino::client::Axis::Z, 1.0, None)
        .await
        .expect("Z jog failed");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_move_relative_refuses_feedrate_above_model_max() {
    // P1S: X/Y max 30000 mm/min, Z max 1200 mm/min. The refused calls must send nothing, so the
    // first (and only) publish the broker sees is the at-maximum Z move below.
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M211 S\nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91\nG0 Z1.00 F1200\nG90\nM1002 pop_ref_mode\nM211 R\n"
            );
        })
        .await;

    for (axis, feedrate) in [
        (bambino::client::Axis::X, 30_001),
        (bambino::client::Axis::Y, 30_001),
        (bambino::client::Axis::Z, 1_201),
    ] {
        let result = client.move_relative(axis, 1.0, Some(feedrate)).await;
        assert!(matches!(result, Err(Error::ModelMismatch(_))), "{axis}");
    }
    // The bound itself is accepted.
    client
        .move_relative(bambino::client::Axis::Z, 1.0, Some(1_200))
        .await
        .expect("feedrate at the model maximum must be accepted");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_move_relative_refuses_zero_feedrate() {
    let (mut client, broker_task) = connect_idle_client(PrinterModel::P1S).await;

    let result = client
        .move_relative(bambino::client::Axis::X, 1.0, Some(0))
        .await;
    assert!(matches!(result, Err(Error::InvalidArgument(_))));

    drop(client);
    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_thermal_guards_and_temperatures() {
    let (mut client_x1e, broker_task) = with_broker(
        X1_SERIAL,
        PrinterModel::X1E,
        |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            assert_eq!(read_gcode_param(&mut server_stream).await, "M140 S60\n");

            assert_eq!(read_gcode_param(&mut server_stream).await, "M104 S220\n");

            // Active chamber temperature verification (X1E has active PTC heater)
            assert_eq!(read_gcode_param(&mut server_stream).await, "M141 S45\n");
        },
    )
    .await;

    client_x1e
        .set_bed_temperature(60)
        .await
        .expect("Bed temp set failed");
    client_x1e
        .set_nozzle_temperature(0, 220)
        .await
        .expect("Nozzle temp set failed");

    // Chamber temperature should succeed on models with active PTC heaters
    client_x1e
        .set_chamber_temperature(45)
        .await
        .expect("Chamber temp set failed");

    // X1C has a chamber sensor but no active heater — M141 must be rejected

    let (mut client_x1c, broker_task_x1c) = with_broker(
        X1_SERIAL,
        PrinterModel::X1C,
        |mut server_stream_x1c| async move {
            handle_mqtt_handshake(&mut server_stream_x1c).await;
        },
    )
    .await;

    let err_res = client_x1c.set_chamber_temperature(40).await;
    assert!(matches!(err_res, Err(Error::ModelMismatch(_))));

    // Open-frame model check (A1 — no sensor, no heater)

    let (mut client_a1, broker_task_a1) = with_broker(
        "039000000000000",
        PrinterModel::A1,
        |mut server_stream_a1| async move {
            handle_mqtt_handshake(&mut server_stream_a1).await;
        },
    )
    .await;

    let err_res = client_a1.set_chamber_temperature(40).await;
    assert!(matches!(err_res, Err(Error::ModelMismatch(_))));

    broker_task.await.expect("X1E broker task panicked");
    broker_task_x1c.await.expect("X1C broker task panicked");
    broker_task_a1.await.expect("A1 broker task panicked");
}

// X1C's bed_temp_max ceiling is voltage-dependent (110°C @220V, 120°C @110V, per
// src/quirks/models/x1.rs's X1C_BED_TEMP_MAX), derived from cached home_flag telemetry — but
// every existing bed-clamping test above only exercises X1E, whose ceiling ignores the
// parameter entirely. A regression that swapped the two constants or flipped the None-case
// fallback direction would pass every existing test untouched.
#[tokio::test]
async fn test_x1c_bed_temp_ceiling_voltage_dependent() {
    let (mut client, broker_task) = with_broker(
        X1_SERIAL,
        PrinterModel::X1C,
        |mut server_stream| async move {
            let mut reports = ReportPublisher::new(X1_SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;

            // No home_flag observed yet — must clamp to the conservative 220V-region default.
            assert_eq!(read_gcode_param(&mut server_stream).await, "M140 S110\n");

            // home_flag bit 3 set -> confirmed 220V region.
            reports
                .publish(&mut server_stream, br#"{"print":{"home_flag":8}}"#)
                .await;

            assert_eq!(read_gcode_param(&mut server_stream).await, "M140 S110\n");

            // home_flag bit 3 clear -> confirmed 110V region, higher ceiling.
            reports
                .publish(&mut server_stream, br#"{"print":{"home_flag":0}}"#)
                .await;

            assert_eq!(read_gcode_param(&mut server_stream).await, "M140 S120\n");
        },
    )
    .await;

    assert_eq!(client.telemetry().is_220v_power(), None);
    client
        .set_bed_temperature(999)
        .await
        .expect("bed temp set should succeed pre-telemetry");

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry should parse home_flag=8");
    assert_eq!(client.telemetry().is_220v_power(), Some(true));
    client
        .set_bed_temperature(999)
        .await
        .expect("bed temp set should succeed at confirmed 220V");

    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry should parse home_flag=0");
    assert_eq!(client.telemetry().is_220v_power(), Some(false));
    client
        .set_bed_temperature(999)
        .await
        .expect("bed temp set should succeed at confirmed 110V");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_cooling_fans_and_peripheral_switches() {
    let (mut client_p1s, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            assert_eq!(read_gcode_param(&mut server_stream).await, "M106 P1 S127\n"); // 50% PWM

            assert_eq!(read_gcode_param(&mut server_stream).await, "M106 P2 S255\n"); // 100% PWM
        })
        .await;

    client_p1s
        .set_fan_speed(FanTarget::PartCooling, 50)
        .await
        .expect("Part cooling fan set failed");
    client_p1s
        .set_fan_speed(FanTarget::Auxiliary, 100)
        .await
        .expect("Auxiliary fan set failed");

    // Verify the second auxiliary fan (port 10) is restricted on non-X2D models
    let err_res = client_p1s.set_fan_speed(FanTarget::Auxiliary2, 80).await;
    assert!(matches!(err_res, Err(Error::ModelMismatch(_))));

    // Verify the second auxiliary fan is supported on X2D (port 10)

    let (mut client_x2, broker_task_x2) = with_broker(
        "20P000000000000",
        PrinterModel::X2D,
        |mut server_stream_x2| async move {
            handle_mqtt_handshake(&mut server_stream_x2).await;
            assert_eq!(
                read_gcode_param(&mut server_stream_x2).await,
                "M106 P10 S204\n"
            ); // 80% PWM
        },
    )
    .await;

    client_x2
        .set_fan_speed(FanTarget::Auxiliary2, 80)
        .await
        .expect("X2D second auxiliary fan set failed");

    broker_task.await.expect("P1S broker task panicked");
    broker_task_x2.await.expect("X2D broker task panicked");
}

#[tokio::test]
async fn test_set_fan_speed_clamps_above_100_percent() {
    // set_fan_speed's speed_percent > 100 clamp path was never exercised — every
    // existing call in this file used values <= 100. 150% must clamp to the same 255 PWM
    // value 100% produces, not overflow or wrap.

    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            assert_eq!(read_gcode_param(&mut server_stream).await, "M106 P1 S255\n"); // clamped to 100% PWM
        })
        .await;

    client
        .set_fan_speed(FanTarget::PartCooling, 150)
        .await
        .expect("Part cooling fan set failed");

    broker_task.await.expect("broker task panicked");
}

#[tokio::test]
async fn test_chamber_exhaust_fan_success_and_model_mismatch() {
    // FanTarget::ChamberExhaust was never exercised through set_fan_speed, unlike its
    // 3 sibling fan targets above (PartCooling, Auxiliary, Auxiliary2). Mirrors the
    // Auxiliary2 success (X2D)/mismatch (P1S) pair in
    // test_cooling_fans_and_peripheral_switches, using H2D for the success case since chamber
    // exhaust is an H2-series/X2D feature.

    let (mut client_h2d, broker_task) = with_broker(
        "09P000000000000",
        PrinterModel::H2D,
        |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            assert_eq!(read_gcode_param(&mut server_stream).await, "M106 P3 S204\n"); // 80% PWM
        },
    )
    .await;

    client_h2d
        .set_fan_speed(FanTarget::ChamberExhaust, 80)
        .await
        .expect("H2D chamber exhaust fan set failed");

    broker_task.await.expect("H2D broker task panicked");

    // Verify chamber exhaust fan is restricted on a model without one (P1S).
    let (mut client_p1s, broker_task_p1s) = connect_idle_client(PrinterModel::P1S).await;

    let err_res = client_p1s
        .set_fan_speed(FanTarget::ChamberExhaust, 80)
        .await;
    assert!(matches!(err_res, Err(Error::ModelMismatch(_))));

    broker_task_p1s.await.expect("P1S broker task panicked");
}

#[tokio::test]
async fn test_peripheral_signals_and_climate_controls() {
    // H2D supports airduct + buzzer

    let (mut client_h2d, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;

            let json_airduct = read_publish_payload(&mut server_stream).await;
            assert_eq!(json_airduct["print"]["command"], "set_airduct");
            assert_eq!(json_airduct["print"]["modeId"], 0);

            let json_buzzer = read_publish_payload(&mut server_stream).await;
            assert_eq!(json_buzzer["print"]["command"], "buzzer_ctrl");
            assert_eq!(json_buzzer["print"]["mode"], 2);
        })
        .await;

    client_h2d
        .set_airduct_mode(bambino::mqtt::commands::AirductMode::Cooling)
        .await
        .expect("Airduct mode set failed");
    client_h2d
        .set_buzzer_mode(BuzzerMode::Chirp)
        .await
        .expect("Buzzer mode set failed");

    broker_task.await.expect("H2D broker task panicked");

    // A1 supports prompt sound

    let (mut client_a1, broker_task_a1) = with_broker(
        "039000000000000",
        PrinterModel::A1,
        |mut server_stream_a1| async move {
            handle_mqtt_handshake(&mut server_stream_a1).await;

            let json_sound = read_publish_payload(&mut server_stream_a1).await;
            assert_eq!(json_sound["print"]["command"], "print_option");
            assert_eq!(json_sound["print"]["sound_enable"], true);
        },
    )
    .await;

    client_a1
        .set_prompt_sound(true)
        .await
        .expect("Prompt sound set failed");

    broker_task_a1.await.expect("A1 broker task panicked");

    // P1S supports none of these

    let (mut client_p1s, broker_task_p1s) = connect_idle_client(PrinterModel::P1S).await;

    assert!(matches!(
        client_p1s
            .set_airduct_mode(bambino::mqtt::commands::AirductMode::Cooling)
            .await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client_p1s.set_prompt_sound(true).await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client_p1s.set_buzzer_mode(BuzzerMode::Alarm).await,
        Err(Error::ModelMismatch(_))
    ));

    broker_task_p1s.await.expect("P1S broker task panicked");
}

/// The error-dialog commands echo the job's `job_id`, cached from telemetry (sent as a number by
/// the firmware, as BambuStudio's `get_longlong_val` reads it), and encode `err` in decimal —
/// except `uiop`, which is 8-digit hex.
#[tokio::test]
async fn test_error_dialog_commands_reach_the_wire() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            ReportPublisher::new(SERIAL)
                .publish(
                    &mut server_stream,
                    br#"{"print":{"job_id":4242,"print_error":83935248}}"#,
                )
                .await;

            let ignore = read_publish_payload(&mut server_stream).await;
            assert_eq!(ignore["print"]["command"], "ignore");
            assert_eq!(ignore["print"]["err"], "83935248");
            assert_eq!(ignore["print"]["param"], "reserve");
            assert_eq!(ignore["print"]["job_id"], "4242");

            let dismiss = read_publish_payload(&mut server_stream).await;
            assert_eq!(dismiss["print"]["command"], "idle_ignore");
            assert_eq!(dismiss["print"]["type"], 1);

            let close = read_publish_payload(&mut server_stream).await;
            assert_eq!(close["system"]["command"], "uiop");
            assert_eq!(close["system"]["err"], "0500C010");

            let refresh = read_publish_payload(&mut server_stream).await;
            assert_eq!(refresh["print"]["command"], "refresh_nozzle");
        })
        .await;
    client
        .poll_telemetry()
        .await
        .expect("poll_telemetry failed");

    client
        .ignore_error_and_resume(0x0500_C010_u32)
        .await
        .expect("ignore");
    client
        .dismiss_error(0x0500_C010_u32, bambino::client::IdleIgnoreScope::Permanent)
        .await
        .expect("idle_ignore");
    client
        .close_error_dialog(0x0500_C010_u32)
        .await
        .expect("uiop");
    client.refresh_nozzle().await.expect("refresh_nozzle");

    broker_task.await.expect("Broker task panicked");
}

// ============================================================================
// extrude: defaults, argument checks, per-model feedrate cap, cold-nozzle gate
// ============================================================================

#[tokio::test]
async fn test_extrude_defaults_and_retract() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            // No temperature has been seen, so the cold-nozzle gate must not refuse.
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E10.00 F900\n"
            );
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E-10.00 F900\n"
            );
            // `retract(None, None)` is Studio's "up" button: the same frame as a -10 extrude.
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E-10.00 F900\n"
            );
            // The sign of a retract length is ignored: +2.5 and -2.5 both retract.
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E-2.50 F600\n"
            );
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E-2.50 F600\n"
            );
        })
        .await;

    client.extrude(None, None).await.expect("default extrude");
    client
        .extrude(Some(-10.0), None)
        .await
        .expect("negative length retracts");
    client.retract(None, None).await.expect("default retract");
    client
        .retract(Some(2.5), Some(600))
        .await
        .expect("positive retract");
    client
        .retract(Some(-2.5), Some(600))
        .await
        .expect("negative retract");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_extrude_rejects_bad_arguments_without_publishing() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            // The first packet is the valid call at the end: nothing before it was published.
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E1.00 F900\n"
            );
        })
        .await;

    for length in [0.0, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            matches!(
                client.extrude(Some(length), None).await,
                Err(Error::InvalidArgument(_))
            ),
            "length {length}"
        );
    }
    assert!(matches!(
        client.extrude(Some(5.0), Some(0)).await,
        Err(Error::InvalidArgument(_))
    ));
    for length in [0.0, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            matches!(
                client.retract(Some(length), None).await,
                Err(Error::InvalidArgument(_))
            ),
            "retract length {length}"
        );
    }
    assert!(matches!(
        client.retract(None, Some(0)).await,
        Err(Error::InvalidArgument(_))
    ));
    client
        .extrude(Some(1.0), None)
        .await
        .expect("valid extrude");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_extrude_feedrate_cap_follows_model() {
    // P1S: machine_max_speed_e 30 mm/s = 1800 mm/min.
    let (mut p1s, p1s_broker) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E5.00 F1800\n"
            );
        })
        .await;
    assert!(matches!(
        p1s.extrude(Some(5.0), Some(1801)).await,
        Err(Error::ModelMismatch(_))
    ));
    p1s.extrude(Some(5.0), Some(1800))
        .await
        .expect("at the cap");
    p1s_broker.await.expect("P1S broker task panicked");

    // H2D: 50 mm/s = 3000 mm/min, so the value the P1S refused passes.
    let (mut h2d, h2d_broker) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            handle_mqtt_handshake(&mut server_stream).await;
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E5.00 F3000\n"
            );
        })
        .await;
    assert!(matches!(
        h2d.extrude(Some(5.0), Some(3001)).await,
        Err(Error::ModelMismatch(_))
    ));
    h2d.extrude(Some(5.0), Some(3000))
        .await
        .expect("at the cap");
    h2d_broker.await.expect("H2D broker task panicked");
}

#[tokio::test]
async fn test_extrude_refuses_cold_nozzle() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(&mut server_stream, br#"{"print":{"nozzle_temper":169.0}}"#)
                .await;
            reports
                .publish(&mut server_stream, br#"{"print":{"nozzle_temper":170.0}}"#)
                .await;
            // The cold call before the second report published nothing.
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E2.00 F900\n"
            );
        })
        .await;

    client.poll_telemetry().await.expect("cold report");
    assert!(matches!(
        client.extrude(Some(2.0), None).await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client.extrude(Some(-2.0), None).await,
        Err(Error::ModelMismatch(_))
    ));
    assert!(matches!(
        client.retract(None, None).await,
        Err(Error::ModelMismatch(_))
    ));

    client.poll_telemetry().await.expect("hot report");
    client
        .extrude(Some(2.0), None)
        .await
        .expect("170 degrees is allowed");

    broker_task.await.expect("Broker task panicked");
}

/// A wrong-typed `temp` keeps that extruder's cached reading (#829), rather than leaving the
/// other extruder's to judge the 170 °C minimum on.
#[tokio::test]
async fn test_extrude_keeps_a_cold_reading_through_an_unreadable_temp() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // `state` 2: two extruders, extruder 0 active.
            for report in [
                br#"{"device":{"extruder":{"state":2,"info":[{"id":0,"temp":25},{"id":1,"temp":220}]}}}"#.as_slice(),
                br#"{"device":{"extruder":{"info":[{"id":0,"temp":-1},{"id":1,"temp":220}]}}}"#,
                br#"{"device":{"extruder":{"info":[{"id":0,"temp":"x"},{"id":1,"temp":220}]}}}"#,
                br#"{"device":{"extruder":{"info":[{"id":0,"temp":220},{"id":1,"temp":220}]}}}"#,
            ] {
                reports.publish(&mut server_stream, report).await;
            }
            // The first publish is the hot call: the refused ones sent nothing.
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E2.00 F900\n"
            );
        })
        .await;

    for push in ["cold", "temp -1", "temp x"] {
        client.poll_telemetry().await.expect(push);
        let result = client.extrude(Some(2.0), None).await;
        assert!(
            matches!(result, Err(Error::ModelMismatch(_))),
            "{push}: {result:?}"
        );
    }
    client.poll_telemetry().await.expect("hot report");
    client.extrude(Some(2.0), None).await.expect("hot nozzle");

    broker_task.await.expect("Broker task panicked");
}

/// With nothing cached to carry forward, an unreadable active temperature or active-extruder
/// word refuses (#829).
#[tokio::test]
async fn test_extrude_refuses_an_unknown_active_nozzle_temperature() {
    for first in [
        br#"{"print":{"nozzle_temper":220,"device":{"extruder":{"state":2,"info":[{"id":0,"temp":"x"},{"id":1,"temp":220}]}}}}"#.as_slice(),
        br#"{"device":{"extruder":{"state":"x","info":[{"id":0,"temp":220},{"id":1,"temp":25}]}}}"#,
    ] {
        let (mut client, broker_task) =
            with_broker(SERIAL, PrinterModel::H2D, move |mut server_stream| async move {
                let mut reports = ReportPublisher::new(SERIAL);
                handle_mqtt_handshake(&mut server_stream).await;
                reports.publish(&mut server_stream, first).await;
                reports
                    .publish(
                        &mut server_stream,
                        br#"{"device":{"extruder":{"state":2,"info":[{"id":0,"temp":220},{"id":1,"temp":25}]}}}"#,
                    )
                    .await;
                assert_eq!(
                    read_gcode_param(&mut server_stream).await,
                    "M83\nG0 E2.00 F900\n"
                );
            })
            .await;

        client.poll_telemetry().await.expect("unreadable report");
        let result = client.extrude(Some(2.0), None).await;
        assert!(matches!(result, Err(Error::InvalidState(_))), "{result:?}");
        client.poll_telemetry().await.expect("readable report");
        client.extrude(Some(2.0), None).await.expect("hot nozzle");

        broker_task.await.expect("Broker task panicked");
    }
}

/// One extruder's flat `nozzle_temper` is its own reading, so it stands in for a missing `temp`.
#[tokio::test]
async fn test_extrude_uses_the_flat_temperature_on_a_single_extruder() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"nozzle_temper":220,"device":{"extruder":{"state":1,"info":[{"id":0}]}}}}"#,
                )
                .await;
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E2.00 F900\n"
            );
        })
        .await;

    client.poll_telemetry().await.expect("report");
    client.extrude(Some(2.0), None).await.expect("hot nozzle");

    broker_task.await.expect("Broker task panicked");
}

/// A `nozzle_temper` that was sent but can't be read refuses, unlike one not seen yet (#888).
#[tokio::test]
async fn test_extrude_refuses_an_unreadable_flat_temperature() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            for (report, sends) in [
                (br#"{"print":{"nozzle_temper":"x"}}"#.as_slice(), false),
                (br#"{"print":{"nozzle_temper":220}}"#.as_slice(), true),
                (br#"{"print":{"nozzle_temper":"x"}}"#.as_slice(), false),
                (br#"{"print":{"nozzle_temper":220}}"#.as_slice(), true),
            ] {
                reports.publish(&mut server_stream, report).await;
                // Reading here, in step: a refused call that published would be read as the next
                // report's PUBACK.
                if sends {
                    assert_eq!(
                        read_gcode_param(&mut server_stream).await,
                        "M83\nG0 E2.00 F900\n"
                    );
                }
            }
        })
        .await;

    for _ in 0..2 {
        client.poll_telemetry().await.expect("unreadable report");
        let result = client.extrude(Some(2.0), None).await;
        assert!(matches!(result, Err(Error::InvalidState(_))), "{result:?}");
        client.poll_telemetry().await.expect("hot report");
        client.extrude(Some(2.0), None).await.expect("hot nozzle");
    }

    broker_task.await.expect("Broker task panicked");
}

/// With one extruder, a `nozzle_temper` newer than the entry's carried-forward `temp` is judged
/// instead of it (#888).
#[tokio::test]
async fn test_extrude_prefers_a_newer_flat_temperature_on_a_single_extruder() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            for (report, sends) in [
                (br#"{"print":{"nozzle_temper":220,"device":{"extruder":{"state":1,"info":[{"id":0,"temp":220}]}}}}"#.as_slice(), true),
                (br#"{"print":{"nozzle_temper":25,"device":{"extruder":{"state":1,"info":[{"id":0}]}}}}"#.as_slice(), false),
                (br#"{"print":{"nozzle_temper":220}}"#.as_slice(), true),
                (br#"{"print":{"nozzle_temper":25}}"#.as_slice(), false),
                (br#"{"print":{"nozzle_temper":"x"}}"#.as_slice(), false),
                // A `temp` is newer than the flat field again, with no `print` beside it too.
                (br#"{"device":{"extruder":{"info":[{"id":0,"temp":220}]}}}"#.as_slice(), true),
            ] {
                reports.publish(&mut server_stream, report).await;
                // Reading here, in step: a refused call that published would be read as the next
                // report's PUBACK.
                if sends {
                    assert_eq!(
                        read_gcode_param(&mut server_stream).await,
                        "M83\nG0 E2.00 F900\n"
                    );
                }
            }
        })
        .await;

    // The reading each report leaves, or `None` when it can't be read.
    for (step, expected) in [Some(220), Some(25), Some(220), Some(25), None, Some(220)]
        .into_iter()
        .enumerate()
    {
        client.poll_telemetry().await.expect("report");
        assert_eq!(
            client.telemetry().extruding_nozzle_temperature(),
            expected,
            "report {step}"
        );
        if let Some(expected) = expected {
            let temps = client.telemetry().nozzle_temperatures();
            assert_eq!(temps[0].actual, expected, "report {step}");
        }
        let result = client.extrude(Some(2.0), None).await;
        match expected {
            Some(220) => assert!(result.is_ok(), "report {step}: {result:?}"),
            Some(_) => assert!(
                matches!(result, Err(Error::ModelMismatch(_))),
                "report {step}: {result:?}"
            ),
            None => assert!(
                matches!(result, Err(Error::InvalidState(_))),
                "report {step}: {result:?}"
            ),
        }
    }

    broker_task.await.expect("Broker task panicked");
}

/// With two extruders the flat field isn't tied to the active one, so it never replaces an
/// entry's `temp`.
#[tokio::test]
async fn test_extrude_ignores_a_newer_flat_temperature_on_a_dual_extruder() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            for report in [
                br#"{"device":{"extruder":{"state":2,"info":[{"id":0,"temp":220},{"id":1,"temp":25}]}}}"#.as_slice(),
                br#"{"print":{"nozzle_temper":25}}"#,
            ] {
                reports.publish(&mut server_stream, report).await;
            }
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E2.00 F900\n"
            );
        })
        .await;

    client.poll_telemetry().await.expect("entries");
    client.poll_telemetry().await.expect("flat");
    client.extrude(Some(2.0), None).await.expect("hot nozzle");

    broker_task.await.expect("Broker task panicked");
}

/// On a rack printer the flat `nozzle_temper` can be the parked hotend's, so it never replaces
/// the mounted entry's `temp` (#888).
#[tokio::test]
async fn test_extrude_ignores_a_newer_flat_temperature_on_a_rack_printer() {
    for model in [PrinterModel::P3C, PrinterModel::H3C] {
        // (mounted entry, later flat-only reading)
        for (mounted, flat) in [(25, 198), (220, 150)] {
            let (mut client, broker_task) =
                with_broker(SERIAL, model, move |mut server_stream| async move {
                    let mut reports = ReportPublisher::new(SERIAL);
                    handle_mqtt_handshake(&mut server_stream).await;
                    for report in [
                        format!(
                            r#"{{"device":{{"extruder":{{"state":1,"info":[{{"id":0,"temp":{mounted}}}]}}}}}}"#
                        ),
                        format!(r#"{{"print":{{"nozzle_temper":{flat}}}}}"#),
                    ] {
                        reports
                            .publish(&mut server_stream, report.as_bytes())
                            .await;
                    }
                    if mounted >= 170 {
                        assert_eq!(
                            read_gcode_param(&mut server_stream).await,
                            "M83\nG0 E2.00 F900\n"
                        );
                    }
                    server_stream
                })
                .await;

            client.poll_telemetry().await.expect("entry");
            client.poll_telemetry().await.expect("flat");
            let result = client.extrude(Some(2.0), None).await;
            if mounted < 170 {
                assert!(
                    matches!(result, Err(Error::ModelMismatch(_))),
                    "{model:?}: {result:?}"
                );
            } else {
                result.expect("hot nozzle");
            }
            assert_eq!(
                client.telemetry().extruding_nozzle_temperature(),
                Some(mounted),
                "{model:?}"
            );
            assert_eq!(
                client.telemetry().nozzle_temperatures()[0].actual,
                mounted,
                "{model:?}"
            );
            let mut server_stream = broker_task.await.expect("Broker task panicked");
            if mounted < 170 {
                assert_nothing_published(&mut server_stream).await;
            }
        }
    }
}

/// What [`check_extrude_after_each`] expects of `extrude` after a report.
enum Extrude {
    Sends,
    /// Refuses with a `ModelMismatch` whose message contains this.
    Refuses(&'static str),
}

/// Polls each report in turn and checks what `extrude` then does.
async fn check_extrude_after_each(model: PrinterModel, steps: Vec<(String, Extrude)>) {
    let served: Vec<(String, bool)> = steps
        .iter()
        .map(|(report, expected)| (report.clone(), matches!(expected, Extrude::Sends)))
        .collect();
    let (mut client, broker_task) = with_broker(SERIAL, model, |mut server_stream| async move {
        let mut reports = ReportPublisher::new(SERIAL);
        handle_mqtt_handshake(&mut server_stream).await;
        for (report, sends) in served {
            reports.publish(&mut server_stream, report.as_bytes()).await;
            // Reading here, in step: a refused call that published would be read as the next
            // report's PUBACK.
            if sends {
                assert_eq!(
                    read_gcode_param(&mut server_stream).await,
                    "M83\nG0 E2.00 F900\n"
                );
            }
        }
        server_stream
    })
    .await;

    for (report, expected) in steps {
        client.poll_telemetry().await.expect("report");
        let result = client.extrude(Some(2.0), None).await;
        match expected {
            Extrude::Sends => assert!(result.is_ok(), "{model:?} {report}: {result:?}"),
            Extrude::Refuses(reason) => assert!(
                matches!(&result, Err(Error::ModelMismatch(m)) if m.contains(reason)),
                "{model:?} {report}: {result:?}"
            ),
        }
    }
    let mut server_stream = broker_task.await.expect("Broker task panicked");
    assert_nothing_published(&mut server_stream).await;
}

/// With one extruder and a rack, a cold mounted hotend refuses whatever the extruder entry says,
/// and an entry that is missing or has no temperature changes nothing (#889).
#[tokio::test]
async fn test_extrude_refuses_a_cold_mounted_hotend_on_a_rack_printer() {
    const MOUNTED: Extrude = Extrude::Refuses("device.nozzle.info");
    const EXTRUDER: Extrude = Extrude::Refuses("active extruder");
    let extruder = |temp: u32| {
        format!(r#"{{"device":{{"extruder":{{"state":1,"info":[{{"id":0,"temp":{temp}}}]}}}}}}"#)
    };
    // The docked hotend is listed first and stays cold, as in ha-bambulab's captures.
    let hotends = |mounted: &str| {
        format!(
            r#"{{"device":{{"nozzle":{{"info":[{{"id":16,"addr_id":0,"temp":17}}{mounted}]}}}}}}"#
        )
    };
    let mounted = |target: u32, actual: u32| {
        hotends(&format!(
            r#",{{"id":0,"addr_id":5,"temp":{}}}"#,
            (target << 16) | actual
        ))
    };
    for model in [PrinterModel::P3C, PrinterModel::H3C] {
        check_extrude_after_each(
            model,
            vec![
                // No extruder entry yet: a hot hotend leaves the warn-and-send policy alone.
                (mounted(220, 220), Extrude::Sends),
                (mounted(0, 25), MOUNTED),
                (extruder(220), MOUNTED),
                (mounted(220, 220), Extrude::Sends),
                (mounted(220, 169), MOUNTED),
                (mounted(220, 170), Extrude::Sends),
                // The list replaces the cached one, so the cold entry goes with it.
                (mounted(0, 25), MOUNTED),
                (hotends(""), Extrude::Sends),
                (mounted(0, 25), MOUNTED),
                (hotends(r#",{"id":0,"addr_id":5}"#), Extrude::Sends),
                (
                    hotends(r#",{"id":0,"addr_id":5,"temp":"x"}"#),
                    Extrude::Sends,
                ),
                // A hot mounted hotend never lets a cold extruder entry through.
                (mounted(220, 220), Extrude::Sends),
                (extruder(25), EXTRUDER),
            ],
        )
        .await;
    }
}

/// The H2C mounts two hotends, so its `nozzle.info` entries aren't judged, not even with a `temp`.
#[tokio::test]
async fn test_extrude_does_not_judge_the_h2c_nozzle_entries() {
    let report = |extruder: u32, temp: &str| {
        format!(
            r#"{{"device":{{"extruder":{{"state":2,"info":[{{"id":0,"temp":{extruder}}},{{"id":1,"temp":40}}]}},"nozzle":{{"info":[{{"id":0{temp}}},{{"id":1{temp}}},{{"id":16}}]}}}}}}"#
        )
    };
    check_extrude_after_each(
        PrinterModel::H2C,
        vec![
            // Without `temp`, as in the one capture.
            (report(220, ""), Extrude::Sends),
            (report(220, r#","temp":25"#), Extrude::Sends),
            (report(44, ""), Extrude::Refuses("active extruder")),
        ],
    )
    .await;
}

/// On a rack printer the flat `nozzle_temper` never stands in for a mounted temperature that
/// wasn't reported, so it can't let an extrusion through.
#[tokio::test]
async fn test_extrude_refuses_a_flat_only_temperature_on_a_rack_printer() {
    for model in [PrinterModel::P3C, PrinterModel::H3C] {
        for report in [
            br#"{"print":{"nozzle_temper":220}}"#.as_slice(),
            br#"{"print":{"nozzle_temper":220,"device":{"extruder":{"state":1,"info":[{"id":0}]}}}}"#,
        ] {
            let (mut client, broker_task) =
                with_broker(SERIAL, model, move |mut server_stream| async move {
                    let mut reports = ReportPublisher::new(SERIAL);
                    handle_mqtt_handshake(&mut server_stream).await;
                    reports.publish(&mut server_stream, report).await;
                    server_stream
                })
                .await;

            client.poll_telemetry().await.expect("report");
            let mut server_stream = broker_task.await.expect("Broker task panicked");
            let result = client.extrude(Some(2.0), None).await;
            assert!(
                matches!(result, Err(Error::InvalidState(_))),
                "{model:?}: {result:?}"
            );
            assert_nothing_published(&mut server_stream).await;
        }
    }
}

// ============================================================================
// extrude on "np" firmware: set_extrusion_length selected by `is_enable_np` alone
// ============================================================================

const NP_PROBE_FRAME: &[u8] =
    br#"{"print":{"command":"push_status","cfg":"0","fun":"0","aux":"0","stat":"0"}}"#;

#[tokio::test]
async fn test_extrude_np_sends_set_extrusion_length() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports.publish(&mut server_stream, NP_PROBE_FRAME).await;
            let default = read_publish_payload(&mut server_stream).await;
            assert_eq!(default["print"]["command"], "set_extrusion_length");
            assert_eq!(default["print"]["extruder_index"], 0);
            assert_eq!(default["print"]["length"], 10);
            assert!(default["print"]["sequence_id"].is_string());
            assert!(default["print"].get("param").is_none());
            let retract = read_publish_payload(&mut server_stream).await;
            assert_eq!(retract["print"]["command"], "set_extrusion_length");
            assert_eq!(retract["print"]["length"], -10);
            // Truncation toward zero; the feedrate is validated but not sent.
            let fractional = read_publish_payload(&mut server_stream).await;
            assert_eq!(fractional["print"]["length"], 10);
            assert!(fractional["print"].get("feedrate").is_none());
            let negative = read_publish_payload(&mut server_stream).await;
            assert_eq!(negative["print"]["length"], -1);
        })
        .await;

    client.poll_telemetry().await.expect("np report");
    client.extrude(None, None).await.expect("default extrude");
    client.retract(None, Some(900)).await.expect("retract");
    client
        .extrude(Some(10.7), Some(600))
        .await
        .expect("fractional length");
    // A feedrate above the model cap is still refused on the np path.
    assert!(matches!(
        client.extrude(Some(5.0), Some(1801)).await,
        Err(Error::ModelMismatch(_))
    ));
    client
        .extrude(Some(-1.9), None)
        .await
        .expect("truncates to -1");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_extrude_np_refuses_sub_millimetre_length() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports.publish(&mut server_stream, NP_PROBE_FRAME).await;
            // The first publish is the valid call: the refused ones published nothing.
            let sent = read_publish_payload(&mut server_stream).await;
            assert_eq!(sent["print"]["command"], "set_extrusion_length");
            assert_eq!(sent["print"]["length"], 1);
        })
        .await;

    client.poll_telemetry().await.expect("np report");
    for length in [0.5, -0.5, 0.99] {
        assert!(
            matches!(
                client.extrude(Some(length), None).await,
                Err(Error::InvalidArgument(_))
            ),
            "length {length}"
        );
    }
    client.extrude(Some(1.0), None).await.expect("1 mm");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_extrude_np_addresses_the_active_extruder() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports.publish(&mut server_stream, NP_PROBE_FRAME).await;
            // `state` 530 = 0x212: two extruders, active index 1.
            reports
                .publish(
                    &mut server_stream,
                    br#"{"device":{"extruder":{"state":530}}}"#,
                )
                .await;
            let sent = read_publish_payload(&mut server_stream).await;
            assert_eq!(sent["print"]["command"], "set_extrusion_length");
            assert_eq!(sent["print"]["extruder_index"], 1);
            assert_eq!(sent["print"]["length"], 10);
        })
        .await;

    client.poll_telemetry().await.expect("np report");
    // The probe frame's `fun` says Developer Mode is on, which is an event of its own.
    client.poll_telemetry().await.expect("control access");
    client.poll_telemetry().await.expect("extruder report");
    client.extrude(None, None).await.expect("extrude");

    broker_task.await.expect("Broker task panicked");
}

/// Issue #807: index 0xF means "switching", and used to go out as `extruder_index` 15.
#[tokio::test]
async fn test_extrude_refuses_while_switching_extruders() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::H2D, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // `state` 242 = 0xF2: two extruders, switching. 18 = 0x12: extruder 1 active.
            reports
                .publish(
                    &mut server_stream,
                    br#"{"device":{"extruder":{"state":242}}}"#,
                )
                .await;
            reports.publish(&mut server_stream, NP_PROBE_FRAME).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"device":{"extruder":{"state":18}}}"#,
                )
                .await;
            // The first publish is the call after the switch: the refused ones sent nothing.
            let sent = read_publish_payload(&mut server_stream).await;
            assert_eq!(sent["print"]["command"], "set_extrusion_length");
            assert_eq!(sent["print"]["extruder_index"], 1);
        })
        .await;

    client.poll_telemetry().await.expect("switching report");
    // Before the np probe this would take the G-code path.
    assert!(matches!(
        client.extrude(None, None).await,
        Err(Error::InvalidState(_))
    ));
    client.poll_telemetry().await.expect("np report");
    // The probe frame's `fun` says Developer Mode is on, which is an event of its own.
    client.poll_telemetry().await.expect("control access");
    assert!(matches!(
        client.extrude(None, None).await,
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        client.retract(None, None).await,
        Err(Error::InvalidState(_))
    ));
    client.poll_telemetry().await.expect("switched report");
    client.extrude(None, None).await.expect("extrude");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_extrude_np_refuses_cold_nozzle() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","cfg":"0","fun":"0","aux":"0","stat":"0","nozzle_temper":169.0}}"#,
                )
                .await;
            reports
                .publish(&mut server_stream, br#"{"print":{"nozzle_temper":170.0}}"#)
                .await;
            let sent = read_publish_payload(&mut server_stream).await;
            assert_eq!(sent["print"]["command"], "set_extrusion_length");
        })
        .await;

    client.poll_telemetry().await.expect("cold np report");
    // The probe frame's `fun` says Developer Mode is on, which is an event of its own.
    client.poll_telemetry().await.expect("control access");
    assert!(matches!(
        client.extrude(Some(2.0), None).await,
        Err(Error::ModelMismatch(_))
    ));
    client.poll_telemetry().await.expect("hot report");
    client.extrude(Some(2.0), None).await.expect("170 degrees");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_extrude_without_np_probe_sends_gcode() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            // A push_status frame without the probe.
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","nozzle_temper":200.0}}"#,
                )
                .await;
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E10.00 F900\n"
            );
            // `flag3` bit 9 is `is_enable_ams_np`, which selects RFID scanning but not extrusion.
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","flag3":512}}"#,
                )
                .await;
            assert_eq!(
                read_gcode_param(&mut server_stream).await,
                "M83\nG0 E-0.50 F900\n"
            );
        })
        .await;

    client.poll_telemetry().await.expect("push_status");
    client.extrude(None, None).await.expect("gcode extrude");
    client.poll_telemetry().await.expect("flag3 report");
    // The fractional length is not truncated on the G-code path.
    client
        .extrude(Some(-0.5), None)
        .await
        .expect("gcode extrude");

    broker_task.await.expect("Broker task panicked");
}

#[tokio::test]
async fn test_extrude_np_stays_sticky_across_partial_frames() {
    let (mut client, broker_task) =
        with_broker(SERIAL, PrinterModel::P1S, |mut server_stream| async move {
            let mut reports = ReportPublisher::new(SERIAL);
            handle_mqtt_handshake(&mut server_stream).await;
            reports.publish(&mut server_stream, NP_PROBE_FRAME).await;
            reports
                .publish(
                    &mut server_stream,
                    br#"{"print":{"command":"push_status","nozzle_temper":200.0}}"#,
                )
                .await;
            let sent = read_publish_payload(&mut server_stream).await;
            assert_eq!(sent["print"]["command"], "set_extrusion_length");
        })
        .await;

    client.poll_telemetry().await.expect("np report");
    // The probe frame's `fun` says Developer Mode is on, which is an event of its own.
    client.poll_telemetry().await.expect("control access");
    client.poll_telemetry().await.expect("partial push_status");
    client.extrude(None, None).await.expect("extrude");

    broker_task.await.expect("Broker task panicked");
}
