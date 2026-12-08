use super::*;

#[test]
fn test_nozzle_info_standard_keys() {
    let json_data = r#"{
            "device": {
                "nozzle": {
                    "info": [{
                        "id": 0,
                        "diameter": 0.4,
                        "tm": 300,
                        "type": "hardened_steel",
                        "sn": "SN123",
                        "color_m": "FF0000",
                        "fila_id": "GFA01"
                    }]
                }
            }
        }"#;
    let nozzle = &parse_report(json_data)
        .device
        .unwrap()
        .nozzle
        .unwrap()
        .info
        .unwrap()[0];
    assert_eq!(nozzle.id, 0);
    assert_eq!(nozzle.tm, Some(300));
    assert_eq!(nozzle.nozzle_type.as_deref(), Some("hardened_steel"));
    assert_eq!(nozzle.sn.as_deref(), Some("SN123"));
}

#[test]
fn test_nozzle_info_idex_keys() {
    let json_data = r#"{
            "device": {
                "nozzle": {
                    "info": [{
                        "id": 1,
                        "diameter": 0.6,
                        "max_temp": 350,
                        "type": "stainless_steel",
                        "serial_number": "IDEX-SN-456",
                        "filament_colour": "00FF00",
                        "filament_id": "GFB02"
                    }]
                }
            }
        }"#;
    let nozzle = &parse_report(json_data)
        .device
        .unwrap()
        .nozzle
        .unwrap()
        .info
        .unwrap()[0];
    assert_eq!(nozzle.id, 1);
    assert_eq!(nozzle.max_temp, Some(350));
    assert_eq!(nozzle.serial_number.as_deref(), Some("IDEX-SN-456"));
    assert_eq!(nozzle.filament_colour.as_deref(), Some("00FF00"));
}

#[test]
fn test_extruder_info_h2d_mock() {
    let json_data = r#"{
            "device": {
                "extruder": {
                    "info": [
                        {
                            "filam_bak": [48],
                            "hnow": 0, "hpre": 0, "htar": 0,
                            "id": 0,
                            "info": 79,
                            "snow": 259, "spre": 259, "star": 259,
                            "stat": 197376,
                            "temp": 16056565
                        },
                        {
                            "filam_bak": [10],
                            "hnow": 1, "hpre": 1, "htar": 1,
                            "id": 1,
                            "info": 8,
                            "snow": 65279, "spre": 65279, "star": 65279,
                            "stat": 0,
                            "temp": 47
                        }
                    ],
                    "state": 2
                }
            }
        }"#;
    let report = parse_report(json_data);
    let extruder = report.device.unwrap().extruder.unwrap();
    let info = extruder.info.as_ref().unwrap();
    assert_eq!(info.len(), 2);
    assert_eq!(extruder.extruder_count(), 2);
    assert_eq!(extruder.active_extruder_index(), 0);

    // id 0 (right/main): temp 16056565 = 0x00F500F5 → composite packed
    let right = &info[0];
    assert_eq!(right.id, 0);
    let HeaterTemps {
        actual: right_actual,
        target: right_target,
    } = right.temperatures().unwrap();
    assert_eq!(right_actual, 245);
    assert_eq!(right_target, 245);
    assert_eq!(right.filam_bak, vec![48]);
    assert_eq!(right.stat, Some(197376));

    // id 1 (left/deputy): temp 47 → direct (≤ 500)
    let left = &info[1];
    assert_eq!(left.id, 1);
    let HeaterTemps {
        actual: left_actual,
        target: left_target,
    } = left.temperatures().unwrap();
    assert_eq!(left_actual, 47);
    assert_eq!(left_target, 0);
}

#[test]
fn test_extruder_info_x2d_mock() {
    let json_data = r#"{
            "device": {
                "extruder": {
                    "info": [
                        {
                            "filam_bak": [],
                            "hnow": 0, "hpre": 0, "htar": 0,
                            "id": 0,
                            "info": 1176,
                            "snow": 65535, "spre": 65535, "star": 65535,
                            "stat": 0,
                            "temp": 50,
                            "z_bias": 0.0
                        },
                        {
                            "filam_bak": [],
                            "hnow": 1, "hpre": 1, "htar": 1,
                            "id": 1,
                            "info": 1102,
                            "snow": 1, "spre": 1, "star": 1,
                            "stat": 197376,
                            "temp": 16384250,
                            "z_bias": 0.0
                        }
                    ],
                    "state": 33042
                }
            }
        }"#;
    let report = parse_report(json_data);
    let extruder = report.device.unwrap().extruder.unwrap();
    let info = extruder.info.as_ref().unwrap();
    assert_eq!(info.len(), 2);

    // state 33042: low 4 bits = 2 (count), bits 4-7 = 1 (active = left)
    assert_eq!(extruder.extruder_count(), 2);
    assert_eq!(extruder.active_extruder_index(), 1);

    // id 0: temp 50 (direct, ≤ 500)
    let right = &info[0];
    let HeaterTemps {
        actual: right_actual,
        target: right_target,
    } = right.temperatures().unwrap();
    assert_eq!(right_actual, 50);
    assert_eq!(right_target, 0);
    assert_eq!(right.z_bias, Some(0.0));

    // id 1: temp 16384250 (composite packed, > 500)
    // 16384250 = 0xFA00FA → target = 250, actual = 250
    let left = &info[1];
    let HeaterTemps {
        actual: left_actual,
        target: left_target,
    } = left.temperatures().unwrap();
    assert_eq!(left_target, 250);
    assert_eq!(left_actual, 250);

    // id 0's snow/spre/star are all the unmapped sentinel 0xFFFF (65535) — this
    // extruder isn't routed to any AMS slot.
    assert_eq!(right.current_ams_slot(), None);
    assert_eq!(right.previous_ams_slot(), None);
    assert_eq!(right.target_ams_slot(), None);

    // id 1's snow/spre/star are all 1: slot_id=1 (low byte), ams_id=0 (high byte).
    assert_eq!(left.current_ams_slot(), Some((0, 1)));
    assert_eq!(left.previous_ams_slot(), Some((0, 1)));
    assert_eq!(left.target_ams_slot(), Some((0, 1)));
}

#[test]
fn test_extruder_absent_on_single_nozzle() {
    let json_data = r#"{
            "device": {
                "nozzle": {
                    "info": [{ "id": 0, "diameter": 0.4 }]
                }
            }
        }"#;
    let report = parse_report(json_data);
    assert!(report.device.unwrap().extruder.is_none());
}

#[test]
fn test_legacy_nozzle_fields() {
    let json = r#"{
            "print": {
                "nozzle_type": "stainless_steel",
                "nozzle_diameter": "0.4"
            }
        }"#;
    let print = parse_print(json);
    assert_eq!(print.nozzle_type.as_deref(), Some("stainless_steel"));
    assert_eq!(print.nozzle_diameter.as_deref(), Some("0.4"));
}

#[test]
fn test_nozzle_collection_extra_fields() {
    let json = r#"{
            "device": {
                "nozzle": {
                    "info": [{ "id": 0, "diameter": 0.4 }],
                    "exist": 3,
                    "state": 1,
                    "src_id": 0,
                    "tar_id": 1
                }
            }
        }"#;
    let nozzle = parse_report(json).device.unwrap().nozzle.unwrap();
    assert_eq!(nozzle.exist, Some(3));
    assert_eq!(nozzle.state, Some(1));
    assert_eq!(nozzle.src_id, Some(0));
    assert_eq!(nozzle.tar_id, Some(1));
}

#[test]
fn test_nozzle_info_stat_field() {
    let json = r#"{
            "device": {
                "nozzle": {
                    "info": [{ "id": 0, "diameter": 0.4, "stat": 256 }]
                }
            }
        }"#;
    let nozzle = &parse_report(json)
        .device
        .unwrap()
        .nozzle
        .unwrap()
        .info
        .unwrap()[0];
    assert_eq!(nozzle.stat, Some(256));
}

#[test]
fn test_nozzle_diameter_permissive() {
    let diameter = |field: &str| {
        let json = format!(
            r#"{{"device": {{"nozzle": {{"info": [{{ "id": 0{field}, "stat": 256 }}]}}}}}}"#
        );
        let nozzle = parse_report(&json)
            .device
            .unwrap()
            .nozzle
            .unwrap()
            .info
            .unwrap()
            .remove(0);
        assert_eq!(
            nozzle.stat,
            Some(256),
            "rest of NozzleInfo must still parse"
        );
        nozzle.diameter
    };
    assert_eq!(diameter(r#", "diameter": 0.4"#), Some(0.4));
    assert_eq!(diameter(r#", "diameter": "0.4""#), Some(0.4));
    assert_eq!(diameter(r#", "diameter": "abc""#), None);
    assert_eq!(diameter(""), None);
}

#[test]
fn test_ams_slot_field_slot_byte_ff_is_empty() {
    let extruder = |raw: u32| {
        let json = format!(r#"{{"id": 0, "snow": {raw}, "spre": {raw}, "star": {raw}}}"#);
        serde_json::from_str::<ExtruderInfo>(&json).unwrap()
    };
    for raw in [0x01FF, 0xFFFF] {
        let e = extruder(raw);
        assert_eq!(e.current_ams_slot(), None, "{raw:#x}");
        assert_eq!(e.previous_ams_slot(), None, "{raw:#x}");
        assert_eq!(e.target_ams_slot(), None, "{raw:#x}");
    }
    let e = extruder(0x0102);
    assert_eq!(e.current_ams_slot(), Some((1, 2)));
    assert_eq!(e.previous_ams_slot(), Some((1, 2)));
    assert_eq!(e.target_ams_slot(), Some((1, 2)));
}

#[test]
fn test_decode_nozzle_temperatures_composite_extruder_path() {
    // 4587590 = (70 << 16) | 70, same composite packing as bed/chamber.
    let json = r#"{
            "device": {
                "extruder": {
                    "info": [
                        { "id": 0, "temp": 4587590 },
                        { "id": 1, "temp": 3211296 }
                    ],
                    "state": 18
                }
            }
        }"#;
    let report = parse_report(json);
    let temps = decode_nozzle_temperatures(report.device(), None, None);
    // 3211296 = (49 << 16) | 32 -> actual=32, target=49
    assert_eq!(nozzle_tuples(&temps), vec![(0, 70, 70), (1, 32, 49)]);
}

#[test]
fn test_decode_nozzle_temperatures_single_nozzle_flat_fallback() {
    // No device.extruder and only one nozzle entry -> single (0, actual, target) tuple from
    // the flat print-level fields.
    let json = r#"{
            "device": {
                "nozzle": { "info": [{ "id": 0 }] }
            },
            "print": {
                "nozzle_temper": 210.0,
                "nozzle_target_temper": 220.0
            }
        }"#;
    let report = parse_report(json);
    let temps = decode_nozzle_temperatures(
        report.device(),
        report.print.as_ref().unwrap().nozzle_temper,
        report.print.as_ref().unwrap().nozzle_target_temper,
    );
    assert_eq!(nozzle_tuples(&temps), vec![(0, 210, 220)]);
}

#[test]
fn test_decode_nozzle_temperatures_falls_back_when_no_extruder_entry_has_a_temp() {
    let json = r#"{
            "device": {
                "extruder": { "info": [{ "id": 0 }, { "id": 1 }], "state": 18 },
                "nozzle": { "info": [{ "id": 0 }] }
            },
            "print": {
                "nozzle_temper": 210.0,
                "nozzle_target_temper": 220.0
            }
        }"#;
    let report = parse_report(json);
    let temps = decode_nozzle_temperatures(
        report.device(),
        report.print.as_ref().unwrap().nozzle_temper,
        report.print.as_ref().unwrap().nozzle_target_temper,
    );
    assert_eq!(nozzle_tuples(&temps), vec![(0, 210, 220)]);
}

#[test]
fn test_decode_nozzle_temperatures_flat_fallback_above_composite_threshold() {
    // Same guard as the bed-side test: the flat `nozzle_temper`/`nozzle_target_temper` fields
    // are rounded via `round_temp`, never `unpack_temperature`. Every other flat-fallback test
    // stays <= 500, so a change routing these through the composite unpacker would silently
    // decode 600.0 as 0/0 (`src/types/telemetry/CLAUDE.md`).
    let json = r#"{
            "device": {
                "nozzle": { "info": [{ "id": 0 }] }
            },
            "print": {
                "nozzle_temper": 600.0,
                "nozzle_target_temper": 600.0
            }
        }"#;
    let report = parse_report(json);
    let temps = decode_nozzle_temperatures(
        report.device(),
        report.print.as_ref().unwrap().nozzle_temper,
        report.print.as_ref().unwrap().nozzle_target_temper,
    );
    assert_eq!(nozzle_tuples(&temps), vec![(0, 600, 600)]);
}

#[test]
fn test_decode_nozzle_temperatures_idex_swapped_fallback() {
    // IDEX model (2 nozzle.info entries) with no live device.extruder telemetry yet — the
    // undocumented wire routing quirk: nozzle_temper is nozzle 1's actual, and
    // nozzle_target_temper is nozzle 0's target, each nozzle getting only half of its own
    // reading from the flat fields.
    let json = r#"{
            "device": {
                "nozzle": { "info": [{ "id": 0 }, { "id": 1 }] }
            },
            "print": {
                "nozzle_temper": 210.0,
                "nozzle_target_temper": 220.0
            }
        }"#;
    let report = parse_report(json);
    let temps = decode_nozzle_temperatures(
        report.device(),
        report.print.as_ref().unwrap().nozzle_temper,
        report.print.as_ref().unwrap().nozzle_target_temper,
    );
    assert_eq!(nozzle_tuples(&temps), vec![(0, 0, 220), (1, 210, 0)]);
}

#[test]
fn test_decode_nozzle_temperatures_h2c_rack_nozzle_not_misclassified_as_idex() {
    // A single installed nozzle (id 0) plus a rack-stored spare (id 16 — high
    // nibble 1 flags rack storage per BambuStudio's get_hex_bits(id, 1) == 1) must not be
    // misclassified as IDEX — H2C has one hotend and a spare-nozzle rack.
    let json = r#"{
            "device": {
                "nozzle": { "info": [{ "id": 0 }, { "id": 16 }] }
            },
            "print": {
                "nozzle_temper": 210.0,
                "nozzle_target_temper": 220.0
            }
        }"#;
    let report = parse_report(json);
    let temps = decode_nozzle_temperatures(
        report.device(),
        report.print.as_ref().unwrap().nozzle_temper,
        report.print.as_ref().unwrap().nozzle_target_temper,
    );
    assert_eq!(
        nozzle_tuples(&temps),
        vec![(0, 210, 220)],
        "must resolve as single-nozzle, not IDEX"
    );
}

#[test]
fn test_nozzle_info_accessors_fall_back_across_wire_spellings() {
    let idex: NozzleInfo = serde_json::from_str(
        r#"{"id":0,"max_temp":300,"serial_number":"SN1","filament_colour":"FF0000FF","filament_id":"GFA00"}"#,
    )
    .unwrap();
    let standard: NozzleInfo = serde_json::from_str(
        r#"{"id":0,"tm":300,"sn":"SN1","color_m":"FF0000FF","fila_id":"GFA00"}"#,
    )
    .unwrap();
    for nozzle in [&idex, &standard] {
        assert_eq!(nozzle.max_temp_c(), Some(300));
        assert_eq!(nozzle.serial(), Some("SN1"));
        assert_eq!(NozzleInfo::filament_colour(nozzle), Some("FF0000FF"));
        assert_eq!(NozzleInfo::filament_id(nozzle), Some("GFA00"));
    }
}

fn nozzle_of_type(nozzle_type: Option<&str>) -> NozzleInfo {
    let mut value = serde_json::json!({ "id": 16 });
    if let Some(nozzle_type) = nozzle_type {
        value["type"] = serde_json::json!(nozzle_type);
    }
    serde_json::from_value(value).unwrap()
}

#[test]
fn test_nozzle_tool_and_flow_from_type() {
    use NozzleFlow::{E3dHighFlow, HighFlow, Standard, Tpu285, TpuHighFlow};
    use NozzleTool::{Cutter, Hotend};
    for (code, tool, flow) in [
        ("HS01", Some(Hotend), Some(Standard)),
        ("HH01", Some(Hotend), Some(HighFlow)),
        ("HE00", Some(Hotend), Some(HighFlow)),
        ("HU00", Some(Hotend), Some(TpuHighFlow)),
        ("HT01", Some(Hotend), Some(Tpu285)),
        ("HB00", Some(Hotend), Some(E3dHighFlow)),
        ("HA00", Some(Hotend), Some(Standard)),
        ("HX00", Some(Hotend), Some(Standard)),
        ("HQ00", Some(Hotend), Some(Standard)),
        ("N/A", Some(Hotend), None),
        ("hardened_steel", Some(Hotend), Some(Standard)),
        ("CA00", Some(Cutter), None),
        ("XA00", None, None),
        // A short unrecognised string is no tool but keeps the standard flow.
        ("CA", None, Some(Standard)),
        ("", None, Some(Standard)),
    ] {
        let nozzle = nozzle_of_type(Some(code));
        assert_eq!((nozzle.tool(), nozzle.flow()), (tool, flow), "{code:?}");
    }
    let absent = nozzle_of_type(None);
    assert_eq!((absent.tool(), absent.flow()), (None, None));
}

#[test]
fn test_nozzle_effective_diameter() {
    let mut nozzle = nozzle_of_type(Some("HS01-0.6"));
    assert_eq!(nozzle.effective_diameter(), 0.6);
    nozzle.nozzle_type = Some("HS01-0.64".into());
    assert_eq!(nozzle.effective_diameter(), 0.6);
    nozzle.nozzle_type = Some("HS01".into());
    assert_eq!(nozzle.effective_diameter(), 0.0);
    nozzle.diameter = Some(0.4);
    assert_eq!(nozzle.effective_diameter(), 0.4);
    nozzle.nozzle_type = Some("HS01-0.8".into());
    assert_eq!(nozzle.effective_diameter(), 0.8);
}

#[test]
fn test_nozzle_filament_at_inlet() {
    let mut nozzle = nozzle_of_type(None);
    assert!(!nozzle.has_filament_at_inlet());
    for (stat, expected) in [(160, true), (64, true), (32, true), (1, false), (0, false)] {
        nozzle.stat = Some(stat);
        assert_eq!(nozzle.has_filament_at_inlet(), expected, "{stat}");
    }
}

#[test]
fn test_nozzle_flow_from_volume_type() {
    for flow in [
        NozzleFlow::Standard,
        NozzleFlow::HighFlow,
        NozzleFlow::TpuHighFlow,
        NozzleFlow::Tpu285,
        NozzleFlow::E3dHighFlow,
    ] {
        assert_eq!(NozzleFlow::from_volume_type(flow.volume_type()), Some(flow));
    }
    assert_eq!(NozzleFlow::from_volume_type("Hybrid"), None);
    assert_eq!(NozzleFlow::from_volume_type("odd"), None);
}

/// bambuddy's P3C `FRAME` carries `vt_tray` as an array of seven holders (`vir_slot` ids
/// 249 to 255), but `PrinterTelemetry::vt_tray` is a single `VirtualTray`.
#[test]
fn test_push_status_with_an_array_vt_tray() {
    let json = r#"{"print": {"command": "push_status", "vt_tray": [
        {"id": "249", "tray_type": "", "remain": -1},
        {"id": "250", "tray_type": "", "remain": -1}
    ]}}"#;
    let parsed = serde_json::from_str::<TelemetryReport>(json);
    // Records what happens today; the finding is in the report on #681.
    // It fails with "invalid type: map, expected a string" at the first element.
    assert!(parsed.is_err(), "array vt_tray now parses: {parsed:?}");
    // The same frame with one holder as an object parses.
    let control = r#"{"print": {"command": "push_status", "vt_tray": {"id": "249"}}}"#;
    assert!(serde_json::from_str::<TelemetryReport>(control).is_ok());
}
