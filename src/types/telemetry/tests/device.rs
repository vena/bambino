use super::*;

#[test]
fn test_door_open_from_home_flag() {
    let json_open = r#"{ "print": { "home_flag": 8388608 } }"#;
    let print = parse_print(json_open);
    assert!(print.is_door_open_from_home_flag());

    let json_closed = r#"{ "print": { "home_flag": 0 } }"#;
    let print = parse_print(json_closed);
    assert!(!print.is_door_open_from_home_flag());
}

#[test]
fn test_is_220v_power_from_home_flag() {
    let json_220v = r#"{ "print": { "home_flag": 8 } }"#;
    let print = parse_print(json_220v);
    assert!(print.is_220v_power());

    let json_110v = r#"{ "print": { "home_flag": 0 } }"#;
    let print = parse_print(json_110v);
    assert!(!print.is_220v_power());

    let json_missing = r#"{ "print": {} }"#;
    let print = parse_print(json_missing);
    assert!(!print.is_220v_power());
}

#[test]
fn test_door_open_from_stat() {
    let json_open = r#"{ "print": { "stat": "0x00800000" } }"#;
    let print = parse_print(json_open);
    assert!(print.is_door_open_from_stat());

    let json_closed = r#"{ "print": { "stat": "0x00000000" } }"#;
    let print = parse_print(json_closed);
    assert!(!print.is_door_open_from_stat());
}

#[test]
fn test_door_open_from_long_new_gen_stat() {
    // Regression (#341): H2/P2/X2 `stat` values are 9-13 hex digits and overflowed the old u32
    // parse, reading every door as closed.
    for (stat, open) in [
        ("640A58000", true),
        ("640258000", false),
        ("1001000208070", false),
        ("1001000A08070", true),
    ] {
        let json = format!(r#"{{ "print": {{ "stat": "{stat}" }} }}"#);
        let print = parse_print(&json);
        assert_eq!(print.is_door_open_from_stat(), open, "stat {stat}");
    }
}

#[test]
fn test_new_gen_numeric_ids_and_float_wear_keep_the_frame() {
    // Regression (#339, #340): new-generation pushalls send `canvas_id`/`batch_id` as integers
    // and nozzle `wear` as a float, and either one used to fail the whole report.
    let json = r#"{ "print": {
        "gcode_state": "IDLE",
        "canvas_id": 0,
        "batch_id": 0,
        "task_id": 12345,
        "subtask_id": "67890",
        "design_id": 0,
        "device": { "nozzle": { "info": [ { "id": 0, "wear": 0.0 } ] } }
    } }"#;
    let print = parse_print(json);
    assert_eq!(print.canvas_id.as_deref(), Some("0"));
    assert_eq!(print.batch_id.as_deref(), Some("0"));
    assert_eq!(print.task_id.as_deref(), Some("12345"));
    assert_eq!(print.subtask_id.as_deref(), Some("67890"));

    let nozzle: NozzleInfo =
        serde_json::from_str(r#"{ "id": 0, "wear": 0.5 }"#).expect("float wear");
    assert_eq!(nozzle.wear, Some(0.5));
}

#[test]
fn test_door_open_missing_fields() {
    let json_empty = r#"{ "print": {} }"#;
    let print = parse_print(json_empty);
    assert!(!print.is_door_open_from_home_flag());
    assert!(!print.is_door_open_from_stat());
}

#[test]
fn test_device_nesting_in_pushall() {
    let json_data = r#"{
            "print": {
                "gcode_state": "IDLE",
                "device": {
                    "ctc": {
                        "info": { "temp": 3932208 }
                    },
                    "nozzle": {
                        "info": [{ "id": 0, "diameter": 0.4 }]
                    },
                    "airduct": {
                        "parts": [{ "id": 160, "state": 50 }]
                    }
                }
            }
        }"#;
    let report = parse_report(json_data);
    let device = report.device().cloned().expect("device nested in print");
    let ctc_temp = device.ctc.unwrap().info.unwrap().temp.unwrap();
    assert_eq!(ctc_temp, 3932208);
    assert_eq!(device.nozzle.unwrap().info.unwrap()[0].id, 0);
    assert_eq!(device.airduct.unwrap().parts.unwrap()[0].state, Some(50));
}

#[test]
fn test_device_incremental_top_level() {
    let json_data = r#"{
            "device": {
                "nozzle": {
                    "info": [{ "id": 0, "diameter": 0.4 }, { "id": 1, "diameter": 0.6 }]
                }
            }
        }"#;
    let report = parse_report(json_data);
    assert!(report.print.is_none());
    let device = report.device().cloned().unwrap();
    let nozzles = device.nozzle.unwrap().info.unwrap();
    assert_eq!(nozzles.len(), 2);
    assert_eq!(nozzles[1].id, 1);
}

#[test]
fn test_ethernet_active_net_conf_bitmask() {
    // is_ethernet_active() reads print.net.conf bit 0, not the confirmed-wrong
    // home_flag bit 18.
    let json = r#"{ "print": { "net": { "conf": 1 } } }"#;
    let print = parse_print(json);
    assert!(print.is_ethernet_active());

    let json_off = r#"{ "print": { "net": { "conf": 0 } } }"#;
    let print = parse_print(json_off);
    assert!(!print.is_ethernet_active());

    let json_missing = r#"{ "print": {} }"#;
    let print = parse_print(json_missing);
    assert!(!print.is_ethernet_active());
}

#[test]
fn test_sdcard_state_bitmask() {
    // home_flag bits 8-9 decode the real SD-card state; sdcard bool alone can
    // never distinguish a degraded card.
    let cases = [
        (0u32 << 8, SdcardState::NoSdcard),
        (1u32 << 8, SdcardState::Normal),
        (2u32 << 8, SdcardState::Abnormal),
        (3u32 << 8, SdcardState::ReadOnly),
    ];
    for (home_flag, expected) in cases {
        let json = format!(r#"{{ "print": {{ "home_flag": {home_flag} }} }}"#);
        let print = parse_print(&json);
        assert_eq!(print.sdcard_state(), Some(expected));
    }

    let json_missing = r#"{ "print": {} }"#;
    let print = parse_print(json_missing);
    assert_eq!(print.sdcard_state(), None);
}

#[test]
fn test_ethernet_active_via_wifi_signal() {
    let json = r#"{ "print": { "wifi_signal": "-90dBm" } }"#;
    let print = parse_print(json);
    assert!(print.is_ethernet_active_via_wifi_signal());

    let json_off = r#"{ "print": { "wifi_signal": "-52dBm" } }"#;
    let print = parse_print(json_off);
    assert!(!print.is_ethernet_active_via_wifi_signal());

    let json_missing = r#"{ "print": {} }"#;
    let print = parse_print(json_missing);
    assert!(!print.is_ethernet_active_via_wifi_signal());
}

#[test]
fn test_plate_idx_accepts_number_and_string() {
    // BambuStudio branches on is_number()/is_string() for this field
    // (DeviceManager.cpp), so both forms are real. A bare Option<i32> would not
    // merely miss the string form — it would fail the whole frame, losing every other field
    // in that push to gain one.
    let as_number = r#"{ "print": { "plate_idx": 2, "layer_num": 516 } }"#;
    let print = parse_print(as_number);
    assert_eq!(print.plate_idx, Some(2));
    assert_eq!(print.layer_num, Some(516));

    let as_string = r#"{ "print": { "plate_idx": "2", "layer_num": 516 } }"#;
    let print = parse_print(as_string);
    assert_eq!(print.plate_idx, Some(2));
    assert_eq!(
        print.layer_num,
        Some(516),
        "sibling fields must survive the string form"
    );

    // Unparseable degrades to None rather than discarding the frame.
    let junk = r#"{ "print": { "plate_idx": "", "layer_num": 516 } }"#;
    let print = parse_print(junk);
    assert_eq!(print.plate_idx, None);
    assert_eq!(print.layer_num, Some(516));

    let absent = r#"{ "print": {} }"#;
    let print = parse_print(absent);
    assert_eq!(print.plate_idx, None);
}

#[test]
fn test_power_on_flag_and_tray_exist_bits_are_nested_under_ams() {
    // Both keys live inside `print.ams`, never at `print.*` — verified against a P1S
    // pushall capture and both upstreams (pybambu reads them off `data.get("ams", {})`,
    // bambuddy off `ams_data`). `PrinterTelemetry` deliberately does not bind them.
    let json = r#"{ "print": { "ams": { "power_on_flag": false, "tray_exist_bits": "c" } } }"#;
    let ams = parse_print(json).ams.unwrap();
    assert_eq!(ams.power_on_flag, Some(false));
    assert_eq!(ams.tray_exist_bits.as_deref(), Some("c"));

    let json_true = r#"{ "print": { "ams": { "power_on_flag": true } } }"#;
    let ams = parse_print(json_true).ams.unwrap();
    assert_eq!(ams.power_on_flag, Some(true));

    let json_missing = r#"{ "print": { "ams": {} } }"#;
    let ams = parse_print(json_missing).ams.unwrap();
    assert_eq!(ams.power_on_flag, None);
    assert_eq!(ams.tray_exist_bits, None);
}

#[test]
fn test_is_developer_mode() {
    // Bit 0x20000000 SET → signature required → developer mode OFF
    assert_eq!(is_developer_mode("3EC1AFFF9CFF"), Some(false));
    // Bit 0x20000000 CLEAR → developer mode ON
    assert_eq!(is_developer_mode("3EC18FFF9CFF"), Some(true));
    // Short value with bit clear
    assert_eq!(is_developer_mode("0"), Some(true));
    // Exact bit value
    assert_eq!(is_developer_mode("20000000"), Some(false));
    // Invalid hex
    assert_eq!(is_developer_mode("zzzz"), None);
    // Empty string
    assert_eq!(is_developer_mode(""), None);
}

#[test]
fn test_is_developer_mode_real_mock_values() {
    // From pybambu MOCK-H2D.json
    assert_eq!(is_developer_mode("1AFFF9CFF"), Some(false));
    // From pybambu MOCK-P2S.json
    assert_eq!(is_developer_mode("60029FD1A3FF9CB7"), Some(false));
    // From pybambu MOCK-X2D.json
    assert_eq!(is_developer_mode("40029FD1B30F9CB7"), Some(false));
}

#[test]
fn test_lights_report_deserialization() {
    let json = r#"{
            "print": {
                "lights_report": [
                    { "node": "chamber_light", "mode": "on" },
                    { "node": "work_light", "mode": "flashing" },
                    { "node": "chamber_light2", "mode": "off" }
                ]
            }
        }"#;
    let print = parse_print(json);
    let lights = print.lights_report.unwrap();
    assert_eq!(lights.len(), 3);
    assert_eq!(lights[0].node.as_deref(), Some("chamber_light"));
    assert_eq!(lights[0].mode.as_deref(), Some("on"));
    assert_eq!(lights[1].node.as_deref(), Some("work_light"));
    assert_eq!(lights[1].mode.as_deref(), Some("flashing"));
    assert_eq!(lights[1].is_on(), Some(true));
    assert_eq!(lights[2].is_on(), Some(false));
}

#[test]
fn test_ext_tool_laser_mounted() {
    let json = r#"{
            "device": {
                "ext_tool": {
                    "calib": 0,
                    "low_prec": false,
                    "mount": 1,
                    "th_temp": 29,
                    "type": "LB00"
                }
            }
        }"#;
    let device = parse_report(json).device.unwrap();
    let ext_tool = device.ext_tool.unwrap();
    assert_eq!(ext_tool.mount, Some(1));
    assert_eq!(ext_tool.tool_type.as_deref(), Some("LB00"));
    assert_eq!(ext_tool.calib, Some(0));
    assert_eq!(ext_tool.low_prec, Some(false));
    assert_eq!(ext_tool.th_temp, Some(29));
}

#[test]
fn test_ext_tool_not_mounted() {
    let json = r#"{
            "device": {
                "ext_tool": { "mount": 0 }
            }
        }"#;
    let ext_tool = parse_report(json).device.unwrap().ext_tool.unwrap();
    assert_eq!(ext_tool.mount, Some(0));
    assert!(ext_tool.tool_type.is_none());
}

#[test]
fn test_ipcam_rtsp_url() {
    let json = r#"{
            "print": {
                "ipcam": {
                    "ipcam_dev": "1",
                    "ipcam_record": "enable",
                    "timelapse": "disable",
                    "rtsp_url": "rtsps://192.168.1.64/streaming/live/1"
                }
            }
        }"#;
    let ipcam = parse_print(json).ipcam.unwrap();
    assert_eq!(
        ipcam.rtsp_url.as_deref(),
        Some("rtsps://192.168.1.64/streaming/live/1")
    );
}

#[test]
fn test_ipcam_rtsp_url_disabled() {
    let json = r#"{
            "print": {
                "ipcam": {
                    "rtsp_url": "disable"
                }
            }
        }"#;
    let ipcam = parse_print(json).ipcam.unwrap();
    assert_eq!(ipcam.rtsp_url.as_deref(), Some("disable"));
}

#[test]
fn test_version_module_extra_fields() {
    let json = r#"{
            "name": "ap2",
            "hw_ver": "AP04",
            "sw_ver": "00.01.02.03",
            "sn": "00W000000000001",
            "project_name": "C12",
            "loader_ver": "00.00.02.04",
            "ota_ver": "01.00.00.00",
            "flag": 0
        }"#;
    let module: crate::types::version::VersionModule = serde_json::from_str(json).unwrap();
    assert_eq!(module.project_name.as_deref(), Some("C12"));
    assert_eq!(module.loader_ver.as_deref(), Some("00.00.02.04"));
    assert_eq!(module.ota_ver.as_deref(), Some("01.00.00.00"));
    assert_eq!(module.flag, Some(0));
}

#[test]
fn test_device_both_present_top_level_wins() {
    let json = r#"{
            "device": {
                "airduct": { "parts": [{ "id": 1, "state": 1 }] }
            },
            "print": {
                "device": {
                    "airduct": { "parts": [{ "id": 2, "state": 2 }] }
                }
            }
        }"#;
    let report = parse_report(json);
    let device = report.device().unwrap();
    assert_eq!(
        device.airduct.as_ref().unwrap().parts.as_ref().unwrap()[0].id,
        1
    );
}

#[test]
fn test_device_absent() {
    for json in [r#"{ "print": {} }"#, "{}"] {
        assert!(parse_report(json).device().is_none(), "{json}");
    }
}

#[test]
fn test_device_telemetry_merge_from_preserves_absent_sub_objects() {
    // A `device` push touching only `ctc` must not wipe the previously-cached
    // `nozzle`/`extruder`/`airduct` sub-objects sitting alongside it.
    let mut cached = DeviceTelemetry {
        nozzle: Some(NozzleCollection {
            info: Some(vec![NozzleInfo {
                id: 0,
                diameter: Some(0.4),
                tm: None,
                max_temp: None,
                nozzle_type: None,
                wear: None,
                serial_number: None,
                sn: None,
                filament_colour: None,
                color_m: None,
                filament_id: None,
                fila_id: None,
                stat: None,
                p_t: None,
                snow: None,
                addr_id: None,
                bind_ams: None,
                temp: None,
                c_t: None,
            }]),
            exist: Some(1),
            state: None,
            src_id: None,
            tar_id: None,
            hc: None,
        }),
        extruder: None,
        airduct: None,
        ctc: None,
        bed: None,
        ext_tool: None,
        fire_ext: None,
        bed_temp: None,
        aps: None,
        ht: None,
        holder: None,
    };

    let partial = DeviceTelemetry {
        nozzle: None,
        extruder: None,
        airduct: None,
        ctc: Some(CtcTelemetry {
            info: None,
            state: Some(2),
        }),
        bed: None,
        ext_tool: None,
        fire_ext: None,
        bed_temp: None,
        aps: None,
        ht: None,
        holder: None,
    };

    cached.merge_from(&partial);

    assert!(
        cached.nozzle.is_some(),
        "nozzle must survive a ctc-only partial push"
    );
    assert_eq!(
        cached.nozzle.as_ref().unwrap().info.as_ref().unwrap().len(),
        1
    );
    assert_eq!(cached.ctc.unwrap().state, Some(2), "new field applies");
}

#[test]
fn test_ht_dryer_telemetry_parses_and_decodes_state() {
    use crate::types::telemetry::DryBlockReason;
    use crate::types::{AmsDryStatus, AmsDrySubStatus, HtDryerTelemetry};

    // Hand-written: numbers as JSON numbers and as strings, as BambuStudio's `parse_number` allows.
    // state = 1 (adapter) | 2 << 2 (Drying) | 1 << 6 (damper open) | 2 << 7 (Dehumidifying).
    let state = 1 | (2 << 2) | (1 << 6) | (2 << 7);
    let json = format!(
        r#"{{ "print": {{ "device": {{ "ht": {{
            "temp_cur": 52.5, "temp_tar": "60", "humidity_level": 3, "humidity_raw": "41",
            "total_time": 480, "remain_time": 120, "state": {state},
            "forbid_reason": [1, 99], "filament": "PA-CF" }} }} }} }}"#
    );
    let report = parse_report(&json);
    let ht = report.device().unwrap().ht.as_deref().unwrap();
    assert_eq!(ht.temp_cur, Some(52.5));
    assert_eq!(ht.temp_tar, Some(60.0));
    assert_eq!(ht.humidity_level, Some(3));
    assert_eq!(ht.humidity_raw, Some(41));
    assert_eq!(ht.total_time, Some(480));
    assert_eq!(ht.remain_time, Some(120));
    assert_eq!(ht.filament.as_deref(), Some("PA-CF"));
    assert_eq!(ht.power_adapter_connected(), Some(true));
    assert_eq!(ht.dry_status(), Some(AmsDryStatus::Drying));
    assert_eq!(ht.damper_open(), Some(true));
    assert_eq!(ht.dry_sub_status(), Some(AmsDrySubStatus::Dehumidifying));
    assert_eq!(
        ht.forbid_reasons(),
        Some(vec![
            DryBlockReason::InsufficientPower,
            DryBlockReason::Other(99)
        ])
    );

    let none = HtDryerTelemetry::default();
    assert_eq!(none.power_adapter_connected(), None);
    assert_eq!(none.dry_status(), None);
    // Adapter field 2 is not "connected"; an all-zero state is idle and closed.
    let idle = HtDryerTelemetry {
        state: Some(2),
        ..Default::default()
    };
    assert_eq!(idle.power_adapter_connected(), Some(false));
    assert_eq!(idle.dry_status(), Some(AmsDryStatus::Off));
    assert_eq!(idle.damper_open(), Some(false));
}

#[test]
fn test_ht_dryer_telemetry_merge_preserves_absent_fields() {
    use crate::types::HtDryerTelemetry;

    let mut cached = DeviceTelemetry {
        nozzle: None,
        extruder: None,
        airduct: None,
        ctc: None,
        bed: None,
        ext_tool: None,
        fire_ext: None,
        bed_temp: None,
        aps: None,
        ht: Some(Box::new(HtDryerTelemetry {
            temp_cur: Some(50.0),
            filament: Some("PETG".into()),
            state: Some(8),
            ..Default::default()
        })),
        holder: None,
    };
    let partial: DeviceTelemetry =
        serde_json::from_str(r#"{ "ht": { "temp_cur": 55, "remain_time": 30 } }"#).unwrap();
    cached.merge_from(&partial);
    let ht = cached.ht.as_deref().unwrap();
    assert_eq!(ht.temp_cur, Some(55.0), "incoming applies");
    assert_eq!(ht.remain_time, Some(30));
    assert_eq!(ht.filament.as_deref(), Some("PETG"), "absent keeps cache");
    assert_eq!(ht.state, Some(8));

    // A push with no `ht` at all leaves it alone.
    let none: DeviceTelemetry = serde_json::from_str("{}").unwrap();
    cached.merge_from(&none);
    assert!(cached.ht.is_some());
}

#[test]
fn test_nozzle_collection_merge_from_preserves_info_on_absence() {
    // Confirmed via pybambu/bambuddy — device.nozzle.info can be absent while
    // sibling nozzle fields (e.g. exist) change.
    let mut cached = NozzleCollection {
        info: Some(vec![NozzleInfo {
            id: 0,
            diameter: Some(0.4),
            tm: None,
            max_temp: None,
            nozzle_type: None,
            wear: None,
            serial_number: None,
            sn: None,
            filament_colour: None,
            color_m: None,
            filament_id: None,
            fila_id: None,
            stat: None,
            p_t: None,
            snow: None,
            addr_id: None,
            bind_ams: None,
            temp: None,
            c_t: None,
        }]),
        exist: Some(1),
        state: None,
        src_id: None,
        tar_id: None,
        hc: None,
    };

    let partial = NozzleCollection {
        info: None,
        exist: Some(3),
        state: None,
        src_id: None,
        tar_id: None,
        hc: None,
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.info.as_ref().unwrap().len(),
        1,
        "info array must survive an absent-key push"
    );
    assert_eq!(cached.exist, Some(3), "new field applies");
}

#[test]
fn test_nozzle_collection_merge_from_clears_info_on_present_empty() {
    // Confirmed against BambuStudio's json_diff::restore_objects (generic recursive
    // JSON-delta merge, verified live via a P1S_print_sequence.ndjson capture for a
    // sibling field) — a present-but-empty array in the delta must replace the cached value,
    // not be treated the same as an absent key. `info: Some(vec![])` (key present, empty) is
    // distinguishable from `info: None` (key absent) only because `info` is `Option<Vec<_>>`.
    let mut cached = NozzleCollection {
        info: Some(vec![NozzleInfo {
            id: 0,
            diameter: Some(0.4),
            tm: None,
            max_temp: None,
            nozzle_type: None,
            wear: None,
            serial_number: None,
            sn: None,
            filament_colour: None,
            color_m: None,
            filament_id: None,
            fila_id: None,
            stat: None,
            p_t: None,
            snow: None,
            addr_id: None,
            bind_ams: None,
            temp: None,
            c_t: None,
        }]),
        exist: Some(1),
        state: None,
        src_id: None,
        tar_id: None,
        hc: None,
    };

    let partial = NozzleCollection {
        info: Some(vec![]),
        exist: None,
        state: None,
        src_id: None,
        tar_id: None,
        hc: None,
    };

    cached.merge_from(&partial);

    assert!(
        cached.info.as_ref().is_some_and(Vec::is_empty),
        "a present-but-empty info array must clear the cached entries, got {:?}",
        cached.info
    );
}

#[test]
fn test_extruder_collection_merge_from_preserves_info_on_absence() {
    let mut cached = ExtruderCollection {
        info: Some(vec![ExtruderInfo {
            id: 0,
            temp: Some(16056565),
            snow: None,
            spre: None,
            star: None,
            hnow: None,
            hpre: None,
            htar: None,
            stat: None,
            info: None,
            filam_bak: vec![],
            z_bias: None,
        }]),
        state: Some(2),
    };

    let partial = ExtruderCollection {
        info: None,
        state: Some(3),
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.info.as_ref().unwrap().len(),
        1,
        "info array must survive an absent-key push"
    );
    assert_eq!(cached.state, Some(3), "new field applies");
}

#[test]
fn test_extruder_collection_merge_from_clears_info_on_present_empty() {
    // Same present-empty-clears rule as NozzleCollection.info — see
    // test_nozzle_collection_merge_from_clears_info_on_present_empty.
    let mut cached = ExtruderCollection {
        info: Some(vec![ExtruderInfo {
            id: 0,
            temp: Some(16056565),
            snow: None,
            spre: None,
            star: None,
            hnow: None,
            hpre: None,
            htar: None,
            stat: None,
            info: None,
            filam_bak: vec![],
            z_bias: None,
        }]),
        state: None,
    };

    let partial = ExtruderCollection {
        info: Some(vec![]),
        state: None,
    };

    cached.merge_from(&partial);

    assert!(
        cached.info.as_ref().is_some_and(Vec::is_empty),
        "a present-but-empty info array must clear the cached entries, got {:?}",
        cached.info
    );
}

#[test]
fn test_airduct_collection_merge_from_preserves_fields_independently() {
    // Confirmed via bambuddy — device.airduct.modeCur can change while parts/modeList
    // are absent from that same push, and vice versa.
    let mut cached = AirductCollection {
        parts: Some(vec![AirductPart {
            id: 160,
            state: Some(50),
        }]),
        mode_cur: Some(0),
        mode_list: Some(vec![AirductModeListEntry {
            mode_id: 0,
            ..Default::default()
        }]),
    };

    let partial = AirductCollection {
        parts: None,
        mode_cur: Some(1),
        mode_list: None,
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.parts.as_ref().unwrap().len(),
        1,
        "parts must survive a mode_cur-only push"
    );
    assert_eq!(
        cached.mode_list.as_ref().unwrap().len(),
        1,
        "mode_list must survive a mode_cur-only push"
    );
    assert_eq!(cached.mode_cur, Some(1), "new field applies");
}

#[test]
fn test_airduct_collection_merge_from_clears_parts_and_mode_list_on_present_empty() {
    // Same present-empty-clears rule as NozzleCollection.info, confirmed against
    // BambuStudio's json_diff::restore_objects for these two fields specifically — see
    // AirductCollection::merge_from's doc comment.
    let mut cached = AirductCollection {
        parts: Some(vec![AirductPart {
            id: 160,
            state: Some(50),
        }]),
        mode_cur: None,
        mode_list: Some(vec![AirductModeListEntry {
            mode_id: 0,
            ..Default::default()
        }]),
    };

    let partial = AirductCollection {
        parts: Some(vec![]),
        mode_cur: None,
        mode_list: Some(vec![]),
    };

    cached.merge_from(&partial);

    assert!(
        cached.parts.as_ref().is_some_and(Vec::is_empty),
        "a present-but-empty parts array must clear the cached entries, got {:?}",
        cached.parts
    );
    assert!(
        cached.mode_list.as_ref().is_some_and(Vec::is_empty),
        "a present-but-empty mode_list array must clear the cached entries, got {:?}",
        cached.mode_list
    );
}

#[test]
fn test_airduct_collection_merge_from_upserts_parts_by_id_on_partial_frame() {
    // A partial frame (a non-empty subset of part ids, not present-but-empty) must upsert
    // by id, not wholesale-replace — otherwise a frame that only repeats id 160 would wipe
    // previously-known parts like id 10 (aux) or id 3 (exhaust). See
    // AirductCollection::merge_from's doc comment.
    let mut cached = AirductCollection {
        parts: Some(vec![
            AirductPart {
                id: 10,
                state: Some(40),
            },
            AirductPart {
                id: 160,
                state: Some(50),
            },
        ]),
        mode_cur: None,
        mode_list: None,
    };

    let partial = AirductCollection {
        parts: Some(vec![AirductPart {
            id: 160,
            state: Some(75),
        }]),
        mode_cur: None,
        mode_list: None,
    };

    cached.merge_from(&partial);

    let parts = cached.parts.as_ref().unwrap();
    assert_eq!(
        parts.len(),
        2,
        "id 10 must survive a partial frame missing it"
    );
    assert_eq!(
        parts.iter().find(|p| p.id == 10).unwrap().state,
        Some(40),
        "id 10 must retain its prior state"
    );
    assert_eq!(
        parts.iter().find(|p| p.id == 160).unwrap().state,
        Some(75),
        "id 160 must be updated to the incoming state"
    );
}

#[test]
fn test_ctc_telemetry_merge_from_preserves_info_on_absence() {
    // Confirmed via BambuStudio's DevChamber::ParseChamberV2_0 — device.ctc.info can
    // be absent while device.ctc.state is present (and changes) in the same push.
    let mut cached = CtcTelemetry {
        info: Some(CtcInfo {
            temp: Some(1900000),
            target: Some(30),
        }),
        state: Some(0),
    };

    let partial = CtcTelemetry {
        info: None,
        state: Some(2),
    };

    cached.merge_from(&partial);

    assert!(cached.info.is_some(), "info must survive a state-only push");
    assert_eq!(cached.info.unwrap().target, Some(30));
    assert_eq!(cached.state, Some(2), "new field applies");
}

#[test]
fn test_ctc_info_merge_from_preserves_target_on_absence() {
    // target is a real, independently-arriving wire key per bambuddy's own
    // `if "target" in ctc_info:` guard — a ctc.info push repeating only temp must not wipe
    // a previously-cached target.
    let mut cached = CtcInfo {
        temp: Some(1900000),
        target: Some(30),
    };

    let partial = CtcInfo {
        temp: Some(2000000),
        target: None,
    };

    cached.merge_from(&partial);

    assert_eq!(cached.temp, Some(2000000), "new field applies");
    assert_eq!(
        cached.target,
        Some(30),
        "target must survive a temp-only push"
    );
}

#[test]
fn test_bed_telemetry_merge_from_preserves_info_on_absence() {
    // Confirmed via BambuStudio's json_diff::restore_objects generic reconstruction
    // layer — device.bed.info can be absent while device.bed.state is present (and changes)
    // in the same push, same shape as `CtcTelemetry`'s device.ctc.info/.state.
    let mut cached = BedTelemetry {
        info: Some(BedInfo {
            temp: Some(1900000),
        }),
        state: Some(0),
    };

    let partial = BedTelemetry {
        info: None,
        state: Some(2),
    };

    cached.merge_from(&partial);

    assert!(cached.info.is_some(), "info must survive a state-only push");
    assert_eq!(cached.info.unwrap().temp, Some(1900000));
    assert_eq!(cached.state, Some(2), "new field applies");
}

#[test]
fn test_ext_tool_telemetry_merge_from_preserves_fields_independently() {
    // Confirmed via BambuStudio's DevExtensionToolParser::ParseV2_0 — mount_3d/calib
    // (ParseVal with current-value default) and type/tool_type (unrecognized/absent falls
    // through without writing) all preserve on absence.
    let mut cached = ExtToolTelemetry {
        mount: Some(1),
        tool_type: Some("LB00".into()),
        calib: Some(1),
        low_prec: Some(false),
        th_temp: Some(45),
        mount_3d: Some(0),
    };

    let partial = ExtToolTelemetry {
        mount: None,
        tool_type: None,
        calib: None,
        low_prec: None,
        th_temp: Some(50),
        mount_3d: None,
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.mount,
        Some(1),
        "mount must survive a th_temp-only push"
    );
    assert_eq!(cached.tool_type.as_deref(), Some("LB00"));
    assert_eq!(cached.calib, Some(1));
    assert_eq!(cached.low_prec, Some(false));
    assert_eq!(cached.th_temp, Some(50), "new field applies");
    assert_eq!(cached.mount_3d, Some(0));
}

// An empty hotend is still reported in nozzle_info, keeping a stale diameter. Presence must be
// stated by the "N/A" serial *and* an absent/zero temperature rating together — either check
// alone gives a wrong answer on some model.
#[test]
fn test_nozzle_info_is_installed() {
    let empty_h2c = NozzleInfo {
        id: 0,
        diameter: Some(0.4), // stale: the diameter of whatever it last held
        tm: None,
        max_temp: Some(0),
        nozzle_type: None,
        wear: None,
        serial_number: None,
        sn: Some("N/A".into()),
        filament_colour: None,
        color_m: None,
        filament_id: None,
        fila_id: None,
        stat: Some(0), // reads 0 on occupied entries too; not usable for presence
        p_t: None,
        snow: None,
        addr_id: None,
        bind_ams: None,
        temp: None,
        c_t: None,
    };
    assert!(!empty_h2c.is_installed());

    let occupied = NozzleInfo {
        sn: Some("ABC12345".into()),
        max_temp: Some(300),
        ..empty_h2c.clone()
    };
    assert!(occupied.is_installed());

    // Serial says empty but the rating is real — not an empty hotend.
    let serial_only = NozzleInfo {
        sn: Some("N/A".into()),
        max_temp: Some(300),
        ..empty_h2c.clone()
    };
    assert!(serial_only.is_installed());

    // A firmware reporting neither field normalizes to the empty shape; requiring both means it
    // reads as installed, which is the safe direction.
    let reports_neither = NozzleInfo {
        sn: None,
        serial_number: None,
        max_temp: None,
        tm: None,
        ..empty_h2c.clone()
    };
    assert!(reports_neither.is_installed());

    // The verbose IDEX key pair must behave the same as the abbreviated one.
    let empty_verbose = NozzleInfo {
        sn: None,
        serial_number: Some("N/A".into()),
        max_temp: None,
        tm: Some(0),
        ..empty_h2c.clone()
    };
    assert!(!empty_verbose.is_installed());
}

#[test]
fn test_air_purifier_present_reads_aux_bit_37() {
    // 0x20_0000_0000 is bit 37; 0x10_0000_0000 is bit 36.
    assert_eq!(
        parse_print(r#"{"print":{"aux":"2000000000"}}"#).air_purifier_present(),
        Some(true)
    );
    assert_eq!(
        parse_print(r#"{"print":{"aux":"1000000000"}}"#).air_purifier_present(),
        Some(false)
    );
    assert_eq!(
        parse_print(r#"{"print":{"aux":"3a"}}"#).air_purifier_present(),
        Some(false),
        "a short aux reads bit 37 clear"
    );
    assert_eq!(parse_print(r#"{"print":{}}"#).air_purifier_present(), None);
}

#[test]
fn test_device_aps_parses_and_decodes_gear() {
    use crate::mqtt::commands::PurifierGear;
    let json = r#"{"print":{"device":{"aps":{"type":1,"pm":12,"gear":"2","rpm":900,"f_use":5}}}}"#;
    let report = parse_report(json);
    let aps = report
        .device()
        .and_then(|d| d.aps.as_ref())
        .expect("aps parsed");
    assert_eq!(aps.kind, Some(1));
    assert_eq!(aps.pm, Some(12));
    assert_eq!(aps.gear, Some(2));
    assert_eq!(aps.rpm, Some(900));
    assert_eq!(aps.purifier_gear(), Some(PurifierGear::Standard));

    let unknown: DeviceTelemetry = serde_json::from_str(r#"{"aps":{"gear":7}}"#).unwrap();
    assert_eq!(unknown.aps.unwrap().purifier_gear(), None);
}

#[test]
fn test_device_aps_merge_keeps_absent_fields() {
    let mut cached: DeviceTelemetry =
        serde_json::from_str(r#"{"aps":{"type":1,"pm":12,"gear":2,"rpm":900}}"#).unwrap();
    let partial: DeviceTelemetry = serde_json::from_str(r#"{"aps":{"pm":40}}"#).unwrap();
    cached.merge_from(&partial);
    let aps = cached.aps.unwrap();
    assert_eq!(
        (aps.kind, aps.pm, aps.gear, aps.rpm),
        (Some(1), Some(40), Some(2), Some(900))
    );
}

#[test]
fn test_nozzle_info_decodes_snow_addr_id_and_bind_ams() {
    // The first three `print.device.nozzle.info[]` entries of ha-bambulab's MOCK-H3C.json.
    let info: Vec<NozzleInfo> = serde_json::from_str(
        r#"[{"id":16,"addr_id":0,"bind_ams":[],"snow":8192},
            {"id":17,"addr_id":1,"bind_ams":null,"snow":8193},
            {"id":18,"addr_id":2,"bind_ams":null,"snow":65023}]"#,
    )
    .expect("nozzle info parses");
    assert_eq!(info[0].current_ams_slot(), Some((32, 0)));
    assert_eq!(info[1].current_ams_slot(), Some((32, 1)));
    // 0xFDFF: slot byte 0xFF means no slot.
    assert_eq!(info[2].current_ams_slot(), None);
    assert_eq!(info[0].bind_ams, Some(vec![]));
    assert_eq!(info[1].bind_ams, None);
    assert_eq!(info[2].addr_id, Some(2));

    let bare: NozzleInfo = serde_json::from_str(r#"{"id":0}"#).expect("bare entry parses");
    assert_eq!((bare.snow, bare.addr_id), (None, None));
    assert_eq!(bare.bind_ams, None);
    assert_eq!(bare.current_ams_slot(), None);
}
