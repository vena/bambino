use super::*;

#[test]
fn test_temperature_unpacking_composite() {
    let HeaterTemps { actual, target } = unpack_temperature(6553700.0);
    assert_eq!(actual, 100);
    assert_eq!(target, 100);

    let HeaterTemps {
        actual: actual_idle,
        target: target_idle,
    } = unpack_temperature(35.0);
    assert_eq!(actual_idle, 35);
    assert_eq!(target_idle, 0);

    // Fractional temps from P1S/A1 models — rounded to the nearest degree
    let HeaterTemps {
        actual: actual_frac,
        target: target_frac,
    } = unpack_temperature(27.625);
    assert_eq!(actual_frac, 28);
    assert_eq!(target_frac, 0);
}

#[test]
fn test_airduct_deserialization() {
    let json_data = r#"{
            "device": {
                "airduct": {
                    "parts": [
                        { "id": 160, "state": 85 }
                    ]
                }
            }
        }"#;

    let report = parse_report(json_data);
    let device = report.device.unwrap();
    let airduct = device.airduct.unwrap();
    let parts = airduct.parts.unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].id, 160);
    assert_eq!(parts[0].state, Some(85));
}

#[test]
fn test_print_error_deserialization() {
    let json_data = r#"{
            "print": {
                "print_error": 83902476
            }
        }"#;

    let report = parse_report(json_data);
    let print = report.print.unwrap();
    assert_eq!(print.print_error, Some(83902476));
}

#[test]
fn test_hms_array_deserialization() {
    let json_data = r#"{
            "print": {
                "hms": [
                    { "attr": 50331904, "code": 65543 },
                    { "attr": 83886336, "code": 81924 }
                ]
            }
        }"#;

    let report = parse_report(json_data);
    let print = report.print.unwrap();
    let hms = print.hms.unwrap();
    assert_eq!(hms.len(), 2);
    assert_eq!(hms[0].attr, 50331904);
    assert_eq!(hms[0].code, 65543);
    assert_eq!(hms[1].attr, 83886336);
    assert_eq!(hms[1].code, 81924);
}

#[test]
fn test_hms_entry_tolerates_hex_string_attr_and_code() {
    // A hex-string attr/code (or any other malformed shape) must default to 0
    // instead of failing the whole telemetry message's deserialize.
    let json_data = r#"{
            "print": {
                "hms": [
                    { "attr": "0x03000005", "code": "0x00010002" },
                    { "attr": 50331904, "code": 65543 },
                    { "attr": null, "code": true }
                ]
            }
        }"#;

    let report = parse_report(json_data);
    let hms = report.print.unwrap().hms.unwrap();
    assert_eq!(hms.len(), 3);
    assert_eq!(hms[0].attr, 0x03000005);
    assert_eq!(hms[0].code, 0x00010002);
    assert_eq!(hms[1].attr, 50331904);
    assert_eq!(hms[1].code, 65543);
    assert_eq!(hms[2].attr, 0);
    assert_eq!(hms[2].code, 0);
}

#[test]
fn test_hms_entry_missing_attr_code_defaults_to_zero() {
    // A key absent from the wire message must default to 0, not fail the whole
    // `hms` vec — the permissive deserializer only absorbs present-but-wrong-typed
    // values, so absence needs #[serde(default)] on the fields themselves.
    let json_data = r#"{
            "print": {
                "hms": [
                    { "code": 65543 },
                    { "attr": 50331904 }
                ]
            }
        }"#;

    let report = parse_report(json_data);
    let hms = report.print.unwrap().hms.unwrap();
    assert_eq!(hms.len(), 2);
    assert_eq!(hms[0].attr, 0);
    assert_eq!(hms[0].code, 65543);
    assert_eq!(hms[1].attr, 50331904);
    assert_eq!(hms[1].code, 0);
}

#[test]
fn test_hms_absent_vs_empty() {
    let absent = r#"{ "print": {} }"#;
    let report = parse_report(absent);
    assert!(report.print.unwrap().hms.is_none());

    let empty = r#"{ "print": { "hms": [] } }"#;
    let report = parse_report(empty);
    let hms = report.print.unwrap().hms.unwrap();
    assert!(hms.is_empty());
}

#[test]
fn test_camera_fields_deserialization() {
    let json_data = r#"{
            "print": {
                "ipcam": {
                    "ipcam_dev": "1",
                    "ipcam_record": "enable",
                    "timelapse": "enable",
                    "mode_bits": 3,
                    "resolution": "",
                    "tutk_server": "disable"
                }
            }
        }"#;

    let report = parse_report(json_data);
    let ipcam = report.print.unwrap().ipcam.unwrap();
    assert_eq!(ipcam.ipcam_dev.as_deref(), Some("1"));
    assert_eq!(ipcam.ipcam_record.as_deref(), Some("enable"));
    assert_eq!(ipcam.timelapse.as_deref(), Some("enable"));
    assert_eq!(ipcam.mode_bits, Some(3));
    assert_eq!(ipcam.tutk_server.as_deref(), Some("disable"));
}

#[test]
fn test_multi_camera_fields_deserialization() {
    // Shape of `print.ipcam` in ha-bambulab's MOCK-H3C capture.
    let report = parse_report(
        r#"{"print":{"ipcam":{
            "cam_present":[1,4],
            "current_liveview":4,
            "enable_record_cams":[4],
            "ipcam_dev":"1",
            "ipcam_record":"enable",
            "support_liveview_cams":[4],
            "support_record_cams":[4]
        }}}"#,
    );
    let ipcam = report.print.unwrap().ipcam.unwrap();
    assert_eq!(ipcam.current_liveview, Some(4));
    assert_eq!(ipcam.support_liveview_cams, Some(vec![4]));
    assert_eq!(ipcam.support_record_cams, Some(vec![4]));
    assert_eq!(ipcam.enable_record_cams, Some(vec![4]));
    assert_eq!(ipcam.cam_present, Some(vec![1, 4]));

    // Printers without the fields leave them unset.
    let report = parse_report(r#"{"print":{"ipcam":{"ipcam_dev":"1"}}}"#);
    let ipcam = report.print.unwrap().ipcam.unwrap();
    assert_eq!(ipcam.current_liveview, None);
    assert_eq!(ipcam.support_liveview_cams, None);
}

#[test]
fn test_ipcam_telemetry_merge_from_preserves_fields_on_absence() {
    // A partial `print.ipcam` push (e.g. just `ipcam_record` toggling) must not
    // clobber previously-known fields the push didn't repeat.
    let mut cached = IpcamTelemetry {
        ipcam_dev: Some("1".into()),
        ipcam_record: Some("enable".into()),
        timelapse: Some("enable".into()),
        mode_bits: Some(3),
        resolution: Some("1080p".into()),
        tutk_server: Some("disable".into()),
        rtsp_url: Some("rtsps://192.168.1.64/streaming/live/1".into()),
        current_liveview: Some(4),
        support_liveview_cams: Some(vec![4, 5]),
        support_record_cams: Some(vec![4]),
        enable_record_cams: Some(vec![4]),
        cam_present: Some(vec![1, 4]),
    };

    let partial = IpcamTelemetry {
        ipcam_dev: None,
        ipcam_record: Some("disable".into()),
        timelapse: None,
        mode_bits: None,
        resolution: None,
        tutk_server: None,
        rtsp_url: None,
        current_liveview: None,
        support_liveview_cams: None,
        support_record_cams: None,
        enable_record_cams: Some(vec![]),
        cam_present: None,
    };

    cached.merge_from(&partial);
    assert_eq!(cached.current_liveview, Some(4));
    assert_eq!(cached.support_liveview_cams, Some(vec![4, 5]));
    assert_eq!(cached.cam_present, Some(vec![1, 4]));
    assert_eq!(
        cached.enable_record_cams,
        Some(vec![]),
        "an empty list is a report, not an absence"
    );

    assert_eq!(
        cached.ipcam_record.as_deref(),
        Some("disable"),
        "new field applies"
    );
    assert_eq!(
        cached.ipcam_dev.as_deref(),
        Some("1"),
        "ipcam_dev must survive an ipcam_record-only push"
    );
    assert_eq!(cached.mode_bits, Some(3));
    assert_eq!(cached.resolution.as_deref(), Some("1080p"));
}

#[test]
fn test_xcam_deserialization() {
    let json_data = r#"{
            "print": {
                "xcam": {
                    "first_layer_inspector": true,
                    "spaghetti_detector": false
                }
            }
        }"#;

    let report = parse_report(json_data);
    let print = report.print.unwrap();
    let xcam = print.xcam.unwrap();
    assert_eq!(xcam.first_layer_inspector, Some(true));
    assert_eq!(xcam.spaghetti_detector, Some(false));
    // Old-gen payload: no `cfg`, so no detector decodes.
    assert!(!xcam.supports_ai_monitoring());
    assert!(xcam.spaghetti_detection().is_none());
}

/// Every distinct `xcam.cfg` value observed across upstream fixtures decodes to all four
/// detectors enabled, at the sensitivity the capture's model reports.
#[test]
fn test_xcam_cfg_decodes_observed_fixture_values() {
    for (cfg, expected) in [
        (224695_u32, XcamSensitivity::Medium), // H2DPRO, H2S, H2DEXTSPOOL
        (374487, XcamSensitivity::High),       // H2D
        (748983, XcamSensitivity::Medium),     // P2S
        (1797559, XcamSensitivity::Medium),    // H2C
        (8089015, XcamSensitivity::Medium),    // X2D
    ] {
        let xcam = XcamTelemetry {
            cfg: Some(cfg),
            ..Default::default()
        };
        assert!(xcam.supports_ai_monitoring(), "cfg {cfg}");
        for detector in [
            xcam.spaghetti_detection(),
            xcam.purge_chute_pileup_detection(),
            xcam.nozzle_clumping_detection(),
            xcam.air_printing_detection(),
        ] {
            let detector = detector.expect("cfg present");
            assert!(detector.enabled, "cfg {cfg}");
            assert_eq!(detector.sensitivity, Some(expected), "cfg {cfg}");
        }
    }
}

/// The three standalone `cfg` bits vary by model rather than sitting constant, which is what
/// distinguishes them from a misread of the detector triples.
#[test]
fn test_xcam_cfg_standalone_bits() {
    // X2D sets buildplate-align, FOD check and displacement.
    let x2d = XcamTelemetry {
        cfg: Some(8089015),
        ..Default::default()
    };
    assert_eq!(x2d.buildplate_align_detection(), Some(true));
    assert_eq!(x2d.fod_check(), Some(true));
    assert_eq!(x2d.displacement_detection(), Some(true));

    // H2C sets buildplate-align only.
    let h2c = XcamTelemetry {
        cfg: Some(1797559),
        ..Default::default()
    };
    assert_eq!(h2c.buildplate_align_detection(), Some(true));
    assert_eq!(h2c.fod_check(), Some(false));
    assert_eq!(h2c.displacement_detection(), Some(false));

    // H2DPRO sets none of the three.
    let h2dpro = XcamTelemetry {
        cfg: Some(224695),
        ..Default::default()
    };
    assert_eq!(h2dpro.buildplate_align_detection(), Some(false));
    assert_eq!(h2dpro.fod_check(), Some(false));
    assert_eq!(h2dpro.displacement_detection(), Some(false));
}

/// A synthetic `cfg` with a different sensitivity per detector — the case no real capture
/// provides, and the only one that distinguishes BambuStudio's bit phase from bambuddy's.
#[test]
fn test_xcam_cfg_mixed_sensitivities_follow_bambustudio_phase() {
    // Enable bits 7/10/13/16 set; sensitivity pairs above each: low(0), medium(1), high(2), low(0).
    #[allow(clippy::identity_op)] // `0 << 8` spells out the low(0) pair, not a no-op typo.
    let cfg = (1 << 7) | (0 << 8) | (1 << 10) | (1 << 11) | (1 << 13) | (2 << 14) | (1 << 16);
    let xcam = XcamTelemetry {
        cfg: Some(cfg),
        ..Default::default()
    };
    assert_eq!(
        xcam.spaghetti_detection().unwrap().sensitivity,
        Some(XcamSensitivity::Low)
    );
    assert_eq!(
        xcam.purge_chute_pileup_detection().unwrap().sensitivity,
        Some(XcamSensitivity::Medium)
    );
    assert_eq!(
        xcam.nozzle_clumping_detection().unwrap().sensitivity,
        Some(XcamSensitivity::High)
    );
    assert_eq!(
        xcam.air_printing_detection().unwrap().sensitivity,
        Some(XcamSensitivity::Low)
    );
}

/// The unassigned two-bit sensitivity value `3` has no documented level — BambuStudio leaves
/// its previous value in place rather than mapping it.
#[test]
fn test_xcam_unassigned_sensitivity_is_none() {
    let xcam = XcamTelemetry {
        cfg: Some((1 << 7) | (3 << 8)),
        ..Default::default()
    };
    let detector = xcam.spaghetti_detection().unwrap();
    assert!(detector.enabled);
    assert_eq!(detector.sensitivity, None);
}

/// Keys this struct does not model must survive deserialization rather than being dropped.
#[test]
fn test_xcam_unmodeled_keys_round_trip() {
    let json_data = r#"{
            "print": {
                "xcam": {
                    "cfg": 224695,
                    "halt_print_sensitivity": "medium",
                    "auto_recovery_step_loss": true,
                    "filament_tangle_detect": false
                }
            }
        }"#;

    let report = parse_report(json_data);
    let xcam = report.print.unwrap().xcam.unwrap();
    assert_eq!(xcam.cfg, Some(224695));
    assert_eq!(xcam.halt_print_sensitivity.as_deref(), Some("medium"));
    assert_eq!(xcam.extra["auto_recovery_step_loss"], true);
    assert_eq!(xcam.extra["filament_tangle_detect"], false);

    let reserialized = serde_json::to_string(&xcam).unwrap();
    assert!(reserialized.contains("auto_recovery_step_loss"));
    assert!(reserialized.contains("filament_tangle_detect"));
}

/// A partial frame must not blank fields a previous frame established.
#[test]
fn test_xcam_merge_from_preserves_absent_fields() {
    let mut cached = XcamTelemetry {
        cfg: Some(224695),
        first_layer_inspector: Some(true),
        allow_skip_parts: Some(false),
        ..Default::default()
    };
    cached
        .extra
        .insert("unknown_key".into(), serde_json::Value::Bool(true));

    let incoming = XcamTelemetry {
        first_layer_inspector: Some(false),
        ..Default::default()
    };
    cached.merge_from(&incoming);

    assert_eq!(cached.cfg, Some(224695));
    assert_eq!(cached.first_layer_inspector, Some(false));
    assert_eq!(cached.allow_skip_parts, Some(false));
    assert_eq!(cached.extra["unknown_key"], true);
}

#[test]
fn test_mc_print_sub_stage_deserialization() {
    let json_data = r#"{
            "print": {
                "mc_print_sub_stage": 3
            }
        }"#;

    let report = parse_report(json_data);
    let print = report.print.unwrap();
    assert_eq!(print.mc_print_sub_stage, Some(3));
}

#[test]
fn test_full_telemetry_with_diagnostics() {
    let json_data = r#"{
            "print": {
                "gcode_state": "RUNNING",
                "mc_print_sub_stage": 0,
                "print_error": 0,
                "hms": [],
                "ipcam": {
                    "ipcam_dev": "1",
                    "ipcam_record": "enable",
                    "timelapse": "disable"
                },
                "xcam": { "allow_skip_parts": false }
            }
        }"#;

    let report = parse_report(json_data);
    let print = report.print.unwrap();
    assert_eq!(print.gcode_state.as_deref(), Some("RUNNING"));
    assert_eq!(print.mc_print_sub_stage, Some(0));
    assert_eq!(print.print_error, Some(0));
    assert!(print.hms.unwrap().is_empty());
    let ipcam = print.ipcam.unwrap();
    assert_eq!(ipcam.ipcam_record.as_deref(), Some("enable"));
    assert_eq!(ipcam.timelapse.as_deref(), Some("disable"));
    assert_eq!(print.xcam.unwrap().allow_skip_parts, Some(false));
}

#[test]
fn test_p1s_wire_capture_end_to_end() {
    let json_data = include_str!("../../../../tests/mocks/P1S.json");
    let print = parse_print(json_data);

    assert_eq!(print.gcode_state.as_deref(), Some("FINISH"));
    assert_eq!(
        print.subtask_name.as_deref(),
        Some("8_Minute_Print_Multi-Fit_Cardboard_Spool_Ring")
    );
    assert_eq!(print.layer_num, Some(27));
    assert_eq!(print.total_layers, Some(27));
    assert_eq!(print.mc_percent, Some(100));
    assert_eq!(print.mc_remaining_time, Some(0));
    assert_eq!(print.home_flag, Some(6374672));
    assert_eq!(print.stg_cur, Some(0));
    assert_eq!(print.print_error, Some(0));
    assert!(print.hms.unwrap().is_empty());
    assert_eq!(print.sdcard, Some(true));
    assert_eq!(print.wifi_signal.as_deref(), Some("-41dBm"));

    // Float temperatures.
    assert!((print.bed_temper.unwrap() - 27.625).abs() < 0.001);
    assert!((print.nozzle_temper.unwrap() - 29.46875).abs() < 0.001);
    assert_eq!(print.nozzle_target_temper.unwrap() as u32, 0);
    assert_eq!(print.chamber_temper.unwrap() as u32, 5);
    assert_eq!(print.bed_target_temper.unwrap() as u32, 0);

    // Nested ipcam.
    let ipcam = print.ipcam.expect("ipcam present");
    assert_eq!(ipcam.ipcam_dev.as_deref(), Some("1"));
    assert_eq!(ipcam.ipcam_record.as_deref(), Some("disable"));
    assert_eq!(ipcam.timelapse.as_deref(), Some("disable"));
    assert_eq!(ipcam.mode_bits, Some(3));

    // AMS tray ids are strings.
    let ams = print.ams.expect("ams present");
    assert_eq!(ams.units().len(), 1);
    let unit = &ams.units()[0];
    assert_eq!(unit.id, "0");
    let unit_tray = unit.tray.as_ref().unwrap();
    assert_eq!(unit_tray.len(), 4);
    assert_eq!(unit_tray[0].id, "0");
    assert_eq!(unit_tray[3].id, "3");

    let vt = print.vt_tray.expect("vt_tray present");
    assert_eq!(vt.id, "254");
    assert_eq!(vt.tray_color.as_deref(), Some("FFFFFF00"));
    assert_eq!(vt.remain, Some(0));
    assert!((vt.k.unwrap() - 0.02).abs() < 0.001);
    assert_eq!(vt.cali_idx, Some(-1));
}

#[test]
fn test_temperature_fields_accept_float_and_int() {
    let json_float = r#"{ "print": { "bed_temper": 27.625, "nozzle_temper": 29.46875 } }"#;
    let print = parse_print(json_float);
    assert!((print.bed_temper.unwrap() - 27.625).abs() < 0.001);
    assert!((print.nozzle_temper.unwrap() - 29.46875).abs() < 0.001);

    let json_int = r#"{ "print": { "bed_temper": 100, "nozzle_temper": 40 } }"#;
    let print = parse_print(json_int);
    assert_eq!(print.bed_temper.unwrap() as u32, 100);
    assert_eq!(print.nozzle_temper.unwrap() as u32, 40);

    let json_quoted =
        r#"{ "print": { "bed_temper": "27.5", "chamber_temper": "35", "nozzle_temper": "hot" } }"#;
    let print = parse_print(json_quoted);
    assert_eq!(print.bed_temper, Some(27.5));
    assert_eq!(print.chamber_temper, Some(35.0));
    // Unreadable degrades the field, not the frame.
    assert_eq!(print.nozzle_temper, None);
}

#[test]
fn test_temperature_boundary_500_and_501() {
    let HeaterTemps { actual, target } = unpack_temperature(500.0);
    assert_eq!(actual, 500);
    assert_eq!(target, 0);

    // 501 = 0x000001F5 → actual=501, target=0 (but > threshold so unpacked)
    let HeaterTemps { actual, target } = unpack_temperature(501.0);
    assert_eq!(actual, 501);
    assert_eq!(target, 0);

    // Real composite: target=60, actual=48 → (60 << 16) | 48 = 3932208
    let HeaterTemps { actual, target } = unpack_temperature(3932208.0);
    assert_eq!(actual, 48);
    assert_eq!(target, 60);

    // Just above the threshold with non-zero upper bits — the direct/composite branches
    // only diverge once bits above u16 range are actually set, so a boundary case at 500/501
    // with a zero upper half can't detect an off-by-one in the threshold comparison itself.
    // (1 << 16) | 501 = 66037 → target=1, actual=501.
    let HeaterTemps { actual, target } = unpack_temperature(66037.0);
    assert_eq!(actual, 501);
    assert_eq!(target, 1);
}

#[test]
fn test_deserialize_permissive_bool_variants() {
    for (wire, expected) in [
        ("true", Some(true)),
        ("false", Some(false)),
        ("1", Some(true)),
        ("0", Some(false)),
        (r#""HAS_SDCARD_NORMAL""#, Some(true)),
        (r#""TRUE""#, Some(true)),
        (r#""1""#, Some(true)),
        (r#""nope""#, Some(false)),
        ("null", None),
    ] {
        let json = format!(r#"{{ "print": {{ "sdcard": {wire} }} }}"#);
        assert_eq!(parse_print(&json).sdcard, expected, "sdcard: {wire}");
    }
    // Absent is "not reported", distinct from a reported `false`.
    assert_eq!(parse_print(r#"{ "print": {} }"#).sdcard, None);
}

#[test]
fn test_malformed_field_shape_degrades_the_field_not_the_frame() {
    // A value of a shape no field has (an object here) loses that field only; the rest of the
    // push still parses (see `loose.rs`'s error policy).
    let print =
        parse_print(r#"{ "print": { "sdcard": {}, "spd_lvl": {}, "gcode_state": "IDLE" } }"#);
    assert_eq!(print.sdcard, None);
    assert_eq!(print.spd_lvl, None);
    assert_eq!(print.gcode_state.as_deref(), Some("IDLE"));
}

#[test]
fn test_numeric_fields_accept_the_quoted_form() {
    let print =
        parse_print(r#"{ "print": { "spd_lvl": "2", "remain_time": "15", "print_error": "0" } }"#);
    assert_eq!(print.spd_lvl, Some(2));
    assert_eq!(print.remain_time, Some(15));
    assert_eq!(print.print_error, Some(0));

    let print = parse_print(
        r#"{ "print": { "net": { "conf": "1" }, "p_list": { "total": "1", "list": [{ "p": "50", "t": "600", "i": "0", "l": "12" }] } } }"#,
    );
    assert_eq!(print.net.and_then(|n| n.conf), Some(1));
    let pauses = print.p_list.expect("p_list parses");
    assert_eq!(pauses.total, Some(1));
    let point = &pauses.list.expect("list present")[0];
    assert_eq!(
        (
            point.progress_percent,
            point.remaining_time_secs,
            point.pause_index,
            point.layer
        ),
        (Some(50), Some(600), Some(0), Some(12))
    );
}

#[test]
fn test_total_layer_num_alias() {
    // Wire name: total_layer_num
    let json = r#"{ "print": { "total_layer_num": 42 } }"#;
    let print = parse_print(json);
    assert_eq!(print.total_layers, Some(42));

    // Legacy name still works
    let json2 = r#"{ "print": { "total_layers": 99 } }"#;
    let print = parse_print(json2);
    assert_eq!(print.total_layers, Some(99));
}

/// Firmware sends several progress fields as either a JSON number or a decimal string, and a
/// plain numeric binding fails the *whole frame* on the quoted form rather than missing one
/// field. BambuStudio branches on `is_string()` for `mc_percent` and `mc_remaining_time`;
/// bambuddy coerces `layer_num`/`total_layer_num` the same way.
#[test]
fn test_progress_fields_accept_quoted_numbers() {
    let json = r#"{ "print": {
        "mc_percent": "68",
        "mc_remaining_time": "99",
        "layer_num": "516",
        "total_layer_num": "879"
    } }"#;
    let print = parse_print(json);
    assert_eq!(print.mc_percent, Some(68));
    assert_eq!(print.mc_remaining_time, Some(99));
    assert_eq!(print.layer_num, Some(516));
    assert_eq!(print.total_layers, Some(879));

    // An unparseable value degrades to `None` instead of discarding every other field.
    let junk = r#"{ "print": { "mc_percent": "n/a", "layer_num": 7 } }"#;
    let print = parse_print(junk);
    assert_eq!(print.mc_percent, None);
    assert_eq!(print.layer_num, Some(7));
}

/// The mirror case: `mc_print_stage` arrives quoted in every capture, but BambuStudio parses a
/// numeric arm too, so a bare number must not fail the frame.
#[test]
fn test_mc_print_stage_accepts_bare_number() {
    let json = r#"{ "print": { "mc_print_stage": 2 } }"#;
    let print = parse_print(json);
    assert_eq!(print.mc_print_stage.as_deref(), Some("2"));

    let quoted = r#"{ "print": { "mc_print_stage": "2" } }"#;
    let print = parse_print(quoted);
    assert_eq!(print.mc_print_stage.as_deref(), Some("2"));
}

#[test]
fn test_airduct_mode_telemetry() {
    let json_data = r#"{
            "device": {
                "airduct": {
                    "parts": [{ "id": 160, "state": 50 }],
                    "modeCur": 1,
                    "modeList": [
                        { "modeId": 0 },
                        { "modeId": 1 }
                    ]
                }
            }
        }"#;
    let report = parse_report(json_data);
    let airduct = report.device.unwrap().airduct.unwrap();
    assert_eq!(airduct.mode_cur, Some(1));
    let mode_list = airduct.mode_list.as_ref().unwrap();
    assert_eq!(mode_list.len(), 2);
    assert_eq!(mode_list[0].mode_id, 0);
    assert_eq!(mode_list[1].mode_id, 1);
}

#[test]
fn test_airduct_mode_telemetry_with_exhaust() {
    let json_data = r#"{
            "device": {
                "airduct": {
                    "parts": [],
                    "modeCur": 0,
                    "modeList": [
                        { "modeId": 0 },
                        { "modeId": 1 },
                        { "modeId": 2 }
                    ]
                }
            }
        }"#;
    let report = parse_report(json_data);
    let airduct = report.device.unwrap().airduct.unwrap();
    assert_eq!(airduct.mode_cur, Some(0));
    let mode_list = airduct.mode_list.as_ref().unwrap();
    assert_eq!(mode_list.len(), 3);
    assert_eq!(mode_list[2].mode_id, 2);
}

#[test]
fn test_airduct_fan_control_follows_current_mode_lists() {
    // ha-bambulab tests/pybambu/X2D.json's airduct, plus an `off` entry in mode 1.
    let json_data = r#"{
            "device": {
                "airduct": {
                    "parts": [{ "id": 16, "state": 0 }, { "id": 32, "state": 40 },
                              { "id": 160, "state": 40 }, { "id": 48, "state": 70 }],
                    "modeCur": 0,
                    "modeList": [
                        { "ctrl": [16, 32, 160, 48], "modeId": 0, "off": [] },
                        { "ctrl": [16, 48], "modeId": 1, "off": [160] }
                    ]
                }
            }
        }"#;
    let report = parse_report(json_data);
    let mut airduct = report.device.unwrap().airduct.unwrap();
    assert_eq!(
        airduct.mode_list.as_ref().unwrap()[0].ctrl.as_deref(),
        Some(&[16, 32, 160, 48][..])
    );
    assert_eq!(
        airduct.fan_control(32),
        Some(AirductFanControl::Controllable)
    );

    airduct.mode_cur = Some(1);
    assert_eq!(airduct.fan_control(32), Some(AirductFanControl::Auto));
    assert_eq!(airduct.fan_control(160), Some(AirductFanControl::Off));
    assert_eq!(
        airduct.fan_control(48),
        Some(AirductFanControl::Controllable)
    );
    // Compared by port (`id >> 4`), as BambuStudio does.
    assert_eq!(airduct.fan_control(161), Some(AirductFanControl::Off));

    airduct.mode_cur = Some(5);
    assert_eq!(
        airduct.fan_control(32),
        None,
        "no entry for the current mode"
    );
    airduct.mode_cur = None;
    assert_eq!(airduct.fan_control(32), None);
    airduct.mode_cur = Some(-1);
    assert_eq!(
        airduct.fan_control(160),
        Some(AirductFanControl::Controllable)
    );
}

#[test]
fn test_airduct_mode_absent() {
    let json_data = r#"{
            "device": {
                "airduct": {
                    "parts": [{ "id": 160, "state": 85 }]
                }
            }
        }"#;
    let report = parse_report(json_data);
    let airduct = report.device.unwrap().airduct.unwrap();
    assert_eq!(airduct.mode_cur, None);
    assert!(airduct.mode_list.is_none());
}

#[test]
fn test_print_type_and_action_fields() {
    let json = r#"{
            "print": {
                "print_type": "local",
                "print_gcode_action": 0,
                "print_real_action": 0,
                "mc_print_stage": "2",
                "fan_gear": 5373952
            }
        }"#;
    let print = parse_print(json);
    assert_eq!(print.print_type.as_deref(), Some("local"));
    assert_eq!(print.print_gcode_action, Some(0));
    assert_eq!(print.print_real_action, Some(0));
    assert_eq!(print.mc_print_stage.as_deref(), Some("2"));
    assert_eq!(print.fan_gear, Some(5373952));
}

#[test]
fn test_job_identifiers_and_timing() {
    let json = r#"{
            "print": {
                "task_id": "9012",
                "job_id": "0",
                "remain_time": 549,
                "gcode_start_time": "1681479206",
                "gcode_file_prepare_percent": "100",
                "cali_version": 0
            }
        }"#;
    let print = parse_print(json);
    assert_eq!(print.task_id.as_deref(), Some("9012"));
    assert_eq!(print.job_id.as_deref(), Some("0"));
    assert_eq!(print.remain_time, Some(549));
    assert_eq!(print.gcode_start_time.as_deref(), Some("1681479206"));
    assert_eq!(print.gcode_file_prepare_percent.as_deref(), Some("100"));
    assert_eq!(print.cali_version, Some(0));
}

#[test]
fn test_cfg_stg_mapping_fields() {
    let json = r#"{
            "print": {
                "cfg": "3C5FDAD9",
                "stg": [0, 1, 2, 3, 4, 5, 6, 7],
                "mapping": [1]
            }
        }"#;
    let print = parse_print(json);
    assert_eq!(print.cfg.as_deref(), Some("3C5FDAD9"));
    assert_eq!(print.stg, Some(vec![0, 1, 2, 3, 4, 5, 6, 7]));
    assert_eq!(print.mapping, Some(vec![1]));
}

#[test]
fn test_error_and_failure_fields() {
    let json = r#"{
            "print": {
                "err": "0",
                "fail_reason": "0"
            }
        }"#;
    let print = parse_print(json);
    assert_eq!(print.err.as_deref(), Some("0"));
    assert_eq!(print.fail_reason.as_deref(), Some("0"));
}

#[test]
fn test_cloud_project_ids() {
    let json = r#"{
            "print": {
                "design_id": "467269",
                "model_id": "US1fccd3bfcb9084",
                "profile_id": "731239480",
                "project_id": "904240393"
            }
        }"#;
    let print = parse_print(json);
    assert_eq!(print.design_id.as_deref(), Some("467269"));
    assert_eq!(print.model_id.as_deref(), Some("US1fccd3bfcb9084"));
    assert_eq!(print.profile_id.as_deref(), Some("731239480"));
    assert_eq!(print.project_id.as_deref(), Some("904240393"));
}

#[test]
fn test_fire_ext_opaque_value() {
    let json = r#"{
            "device": {
                "fire_ext": { "status": 1, "alarm": false }
            }
        }"#;
    let device = parse_report(json).device.unwrap();
    assert_eq!(
        device.fire_ext,
        Some(serde_json::json!({ "status": 1, "alarm": false }))
    );
}

#[test]
fn test_progress_field_removed() {
    // The legacy "progress" wire field was removed from PrintTelemetry — assert a
    // stray "progress" key in incoming JSON is silently ignored on deserialize rather than
    // erroring.
    let json = r#"{ "print": { "mc_percent": 75, "progress": 75 } }"#;
    let print = parse_print(json);
    assert_eq!(print.mc_percent, Some(75));
}

#[test]
fn test_new_fields_absent_by_default() {
    let json = r#"{ "print": {} }"#;
    let print = parse_print(json);
    assert!(print.print_type.is_none());
    assert!(print.lights_report.is_none());
    assert!(print.hw_switch_state.is_none());
    assert!(print.ams_status.is_none());
    assert!(print.s_obj.is_none());
    assert!(print.vir_slot.is_none());
    assert!(print.fan_gear.is_none());
    assert!(print.task_id.is_none());
    assert!(print.cfg.is_none());
    assert!(print.stg.is_none());
    assert!(print.mapping.is_none());
    assert!(print.err.is_none());
    assert!(print.fail_reason.is_none());
}

#[test]
fn test_h2d_pushall_comprehensive() {
    let json = r#"{
            "print": {
                "gcode_state": "RUNNING",
                "print_type": "local",
                "lights_report": [
                    { "node": "chamber_light", "mode": "on" },
                    { "node": "work_light", "mode": "off" },
                    { "node": "chamber_light2", "mode": "on" }
                ],
                "hw_switch_state": 1,
                "ams_status": 768,
                "task_id": "9012",
                "fan_gear": 5373952,
                "cfg": "3C5FDAD9",
                "stg": [0, 1, 2, 3],
                "vir_slot": [
                    { "id": "254", "tray_type": "PLA", "tray_color": "76D9F4FF", "remain": 0 },
                    { "id": "255", "tray_type": "", "tray_color": "FFFFFF00", "remain": 0 }
                ],
                "ams": {
                    "ams": [
                        { "id": "0", "temp": "26.0", "humidity": "3", "info": "2103", "tray": [] },
                        { "id": "1", "temp": "25.0", "humidity": "4", "info": "2003", "tray": [] }
                    ],
                    "tray_read_done_bits": "ff",
                    "tray_tar": "3",
                    "insert_flag": true,
                    "power_on_flag": false
                },
                "device": {
                    "bed": { "info": { "temp": 4587590 }, "state": 2 },
                    "ext_tool": { "mount": 1, "type": "LB00", "th_temp": 29 },
                    "ctc": { "info": { "temp": 38 }, "state": 0 }
                }
            }
        }"#;
    let report = parse_report(json);
    let print = report.print.unwrap();

    assert_eq!(print.print_type.as_deref(), Some("local"));
    assert_eq!(print.lights_report.as_ref().unwrap().len(), 3);
    assert_eq!(print.hw_switch_state, Some(1));
    assert_eq!(print.ams_status, Some(768));
    assert_eq!(print.fan_gear, Some(5373952));

    let slots = print.vir_slot.as_ref().unwrap();
    assert_eq!(slots.len(), 2);
    assert_eq!(slots[0].tray_type.as_deref(), Some("PLA"));

    let ams = print.ams.as_ref().unwrap();
    assert_eq!(ams.tray_read_done_bits.as_deref(), Some("ff"));
    assert_eq!(ams.insert_flag, Some(true));
    assert_eq!(ams.units()[0].info.as_deref(), Some("2103"));
    assert_eq!(ams.units()[1].info.as_deref(), Some("2003"));

    let device = print.device.unwrap();
    let bed = device.bed.unwrap();
    assert_eq!(bed.state, Some(2));
    let bed_temp = bed.info.unwrap().temp.unwrap();
    let HeaterTemps { actual, target } = unpack_temperature(bed_temp as f64);
    assert_eq!(actual, 70);
    assert_eq!(target, 70);

    let ext_tool = device.ext_tool.unwrap();
    assert_eq!(ext_tool.tool_type.as_deref(), Some("LB00"));
}

#[test]
fn test_p_list_pause_schedule_deserialization() {
    let json = r#"{"print":{"p_list":{"total":2,"list":[
        {"p":45,"t":3600,"i":1,"l":120},
        {"p":20,"t":5400,"i":0,"l":60}
    ]}}}"#;
    let report = parse_report(json);
    let p_list = report.print.as_ref().unwrap().p_list.as_ref().unwrap();

    assert_eq!(p_list.total, Some(2));
    assert_eq!(p_list.list.as_ref().unwrap().len(), 2);

    // next_pause picks the lowest index, not the first array entry.
    let next = p_list.next_pause().unwrap();
    assert_eq!(next.pause_index, Some(0));
    assert_eq!(next.progress_percent, Some(20));
    assert_eq!(next.remaining_time_secs, Some(5400));
    assert_eq!(next.layer, Some(60));
}

#[test]
fn test_p_list_tolerates_partial_points_unlike_upstream() {
    // BambuStudio discards the whole schedule if any point is missing a key; bambino keeps
    // what parsed. A point with no index must not masquerade as the next pause.
    let json = r#"{"print":{"p_list":{"total":2,"list":[{"p":45},{"p":10,"i":3}]}}}"#;
    let report = parse_report(json);
    let p_list = report.print.as_ref().unwrap().p_list.as_ref().unwrap();

    assert_eq!(p_list.list.as_ref().unwrap().len(), 2);
    let next = p_list.next_pause().unwrap();
    assert_eq!(next.pause_index, Some(3), "unindexed point must be skipped");
}

#[test]
fn test_p_list_absent_is_not_an_error() {
    let json = r#"{"print":{"gcode_state":"RUNNING"}}"#;
    let report = parse_report(json);
    assert!(report.print.as_ref().unwrap().p_list.is_none());
}

#[test]
fn test_batch_accessors_decode_wire_spellings() {
    use crate::types::telemetry::{IpcamTelemetry, XcamSensitivity, XcamTelemetry};

    let ipcam: IpcamTelemetry =
        serde_json::from_str(r#"{"ipcam_record":"enable","timelapse":"disable"}"#).unwrap();
    assert_eq!(ipcam.recording(), Some(true));
    assert_eq!(ipcam.timelapse_enabled(), Some(false));
    assert_eq!(ipcam.tutk_server_enabled(), None);

    // Serde uses the printer's lowercase spelling, as as_str() always did.
    assert_eq!(
        serde_json::to_string(&XcamSensitivity::Medium).unwrap(),
        r#""medium""#
    );
    let xcam = XcamTelemetry {
        halt_print_sensitivity: Some("High".into()),
        ..Default::default()
    };
    assert_eq!(
        xcam.halt_print_sensitivity_level(),
        Some(XcamSensitivity::High)
    );

    let print: PrinterTelemetry =
        serde_json::from_str(r#"{"gcode_start_time":"1681479206"}"#).unwrap();
    assert_eq!(print.gcode_start_time_secs(), Some(1_681_479_206));
}

#[test]
fn test_filament_remain_edit_support_flags_parse() {
    let print = parse_print(
        r#"{"print":{"support_filament_remain_edit":true,"support_filament_remain_edit_rfid":false}}"#,
    );
    assert_eq!(print.support_filament_remain_edit, Some(true));
    assert_eq!(print.support_filament_remain_edit_rfid, Some(false));

    let absent = parse_print(r#"{"print":{"gcode_state":"IDLE"}}"#);
    assert_eq!(absent.support_filament_remain_edit, None);
    assert_eq!(absent.support_filament_remain_edit_rfid, None);

    // An integer reads; a value of no boolean shape degrades the one field, not the frame.
    let loose = parse_print(
        r#"{"print":{"support_filament_remain_edit":1,"support_filament_remain_edit_rfid":{"x":1},"gcode_state":"IDLE"}}"#,
    );
    assert_eq!(loose.support_filament_remain_edit, Some(true));
    assert_eq!(loose.support_filament_remain_edit_rfid, None);
    assert_eq!(loose.gcode_state.as_deref(), Some("IDLE"));
}
