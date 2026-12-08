use super::*;

/// A unit carrying only the fields the `info` accessors need.
fn unit_with_info(info: &str) -> AmsUnit {
    AmsUnit {
        id: "0".into(),
        info: Some(info.into()),
        ..Default::default()
    }
}

/// Every known unit type: wire value (BambuStudio `DevAmsType`, `DevDefs.h`), drying range
/// (only the AMS 2 Pro and AMS-HT have heaters: BambuStudio `AMSItem.hpp`, bambuddy
/// `print_scheduler.py`), and slot count (`None` where upstream counts observed trays).
type UnitModelRow = (u8, AmsUnitModel, Option<(u32, u32)>, Option<u8>);

const UNIT_MODELS: [UnitModelRow; 8] = [
    (0, AmsUnitModel::ExternalSpool, None, None),
    (1, AmsUnitModel::Ams, None, Some(4)),
    (2, AmsUnitModel::AmsLite, None, Some(4)),
    (3, AmsUnitModel::Ams2Pro, Some((45, 65)), Some(4)),
    (4, AmsUnitModel::AmsHt, Some((45, 85)), Some(1)),
    (5, AmsUnitModel::AmsLiteMixed, None, None),
    // Whether it dries is per zone, not per type (`test_ams_3h_zone_info_and_drying_support`);
    // the range is the zone's, BambuStudio's `ams_limits`.
    (6, AmsUnitModel::Ams3H, Some((45, 85)), Some(9)),
    (7, AmsUnitModel::Ams3P, None, Some(7)),
];

#[test]
fn test_unit_info_rfid_support_bits_32_and_33() {
    // AMS 3P info "140001007" (bambuddy P3C capture) has bit 32 set, bit 33 clear.
    let unit = unit_with_info("140001007");
    assert_eq!(unit.supports_filament_tab_auto_read_rfid(), Some(true));
    assert_eq!(unit.supports_external_rfid_read(), Some(false));
    assert_eq!(unit.unit_model(), Some(AmsUnitModel::Ams3P));
    // Bit 33 alone.
    let unit = unit_with_info("200000000");
    assert_eq!(unit.supports_filament_tab_auto_read_rfid(), Some(false));
    assert_eq!(unit.supports_external_rfid_read(), Some(true));
    // No `info`: unknown, not unsupported.
    let unit = AmsUnit::default();
    assert_eq!(unit.supports_filament_tab_auto_read_rfid(), None);
    assert_eq!(unit.supports_external_rfid_read(), None);
}

#[test]
fn test_ams_nested_wire_format() {
    let json_data = r#"{
            "print": {
                "ams": {
                    "ams": [
                        {
                            "id": "0",
                            "temp": "26.0",
                            "humidity": "3",
                            "tray": [
                                { "id": "0", "state": 10, "tray_type": "PLA", "tray_color": "FF0000FF", "remain": 85 },
                                { "id": "1", "state": 11, "tray_type": "PETG", "tray_color": "0000FFFF", "remain": 42 },
                                { "id": "2" },
                                { "id": "3", "state": 10, "tray_type": "PLA", "tray_color": "FFFFFFFF", "remain": 100 }
                            ]
                        }
                    ],
                    "ams_exist_bits": "1",
                    "tray_exist_bits": "b",
                    "tray_now": "1",
                    "version": 0
                }
            }
        }"#;

    let report = parse_report(json_data);
    let print = report.print.unwrap();
    let ams_status = print.ams.unwrap();

    assert_eq!(ams_status.ams_exist_bits.as_deref(), Some("1"));
    assert_eq!(ams_status.tray_exist_bits.as_deref(), Some("b"));
    assert_eq!(ams_status.tray_now.as_deref(), Some("1"));
    assert_eq!(ams_status.units().len(), 1);

    let unit = &ams_status.units()[0];
    assert_eq!(unit.id, "0");
    assert_eq!(unit.temp.as_deref(), Some("26.0"));
    assert_eq!(unit.humidity.as_deref(), Some("3"));
    let unit_tray = unit.tray.as_ref().unwrap();
    assert_eq!(unit_tray.len(), 4);

    assert_eq!(unit_tray[0].tray_type.as_deref(), Some("PLA"));
    assert_eq!(unit_tray[0].state, Some(10));
    assert_eq!(unit_tray[1].state, Some(11));
    assert_eq!(unit_tray[1].tray_type.as_deref(), Some("PETG"));
    // Slot 2: empty (truncated JSON — P1S firmware behavior)
    assert_eq!(unit_tray[2].state, None);
    assert_eq!(unit_tray[2].state(), 9);
}

/// The A2L reports its AMS Lite as physical unit id 16, which falls through every id range in
/// the crate (standard 0-3, AMS-HT 128-135, external 254/255) and resolves to the unmapped
/// sentinel. It is normalized to 6 at the deserialization boundary so `tray_exist_bits`,
/// `resolve_global_tray_id` and the mapping builders all address one id.
#[test]
fn test_ams_lite_on_a2l_unit_id_16_is_normalized_to_6_on_ingest() {
    let json =
        r#"{ "print": { "ams": { "ams": [ { "id": "16", "temp": "0", "humidity": "5" } ] } } }"#;
    let report = parse_report(json);
    let units = &report.print.unwrap().ams.unwrap().ams.unwrap();
    assert_eq!(units[0].id, "6");

    // Every other unit id is passed through byte-for-byte.
    let json = r#"{ "print": { "ams": { "ams": [
        { "id": "0", "temp": "0", "humidity": "5" },
        { "id": "128", "temp": "0", "humidity": "5" }
    ] } } }"#;
    let report = parse_report(json);
    let units = &report.print.unwrap().ams.unwrap().ams.unwrap();
    assert_eq!(units[0].id, "0");
    assert_eq!(units[1].id, "128");
}

#[test]
fn test_ams_drying_fields() {
    let json_data = r#"{
            "print": {
                "ams": {
                    "ams": [
                        {
                            "id": "0",
                            "temp": "55.0",
                            "humidity": "1",
                            "humidity_raw": "8",
                            "dry_time": 142,
                            "dry_setting": {
                                "dry_temperature": 55,
                                "dry_duration": 8,
                                "dry_filament": "PA-CF"
                            },
                            "tray": []
                        }
                    ]
                }
            }
        }"#;

    let report = parse_report(json_data);
    let unit = &report.print.unwrap().ams.unwrap().ams.unwrap()[0];
    assert_eq!(unit.dry_time, Some(142));
    assert_eq!(unit.humidity_raw.as_deref(), Some("8"));
    let dry = unit.dry_setting.as_ref().unwrap();
    assert_eq!(dry.dry_temperature, Some(55));
    assert_eq!(dry.dry_duration, Some(8));
    assert_eq!(dry.dry_filament.as_deref(), Some("PA-CF"));
}

#[test]
fn test_virtual_tray_deserialization() {
    let json_data = r#"{
            "print": {
                "vt_tray": {
                    "id": "254",
                    "tray_type": "PLA",
                    "tray_color": "FF0000FF",
                    "nozzle_temp_max": "220",
                    "nozzle_temp_min": "190",
                    "tray_diameter": "1.75",
                    "remain": 85,
                    "k": 0.02,
                    "n": 1,
                    "cali_idx": -1,
                    "tag_uid": "0000000000000000",
                    "tray_uuid": "00000000000000000000000000000000"
                }
            }
        }"#;
    let print = parse_print(json_data);
    let vt = print.vt_tray.unwrap();
    assert_eq!(vt.id, "254");
    assert_eq!(vt.tray_type.as_deref(), Some("PLA"));
    assert_eq!(vt.tray_color.as_deref(), Some("FF0000FF"));
    assert_eq!(vt.nozzle_temp_max.as_deref(), Some("220"));
    assert_eq!(vt.remain, Some(85));
    assert_eq!(vt.cali_idx, Some(-1));
}

#[test]
fn test_virtual_tray_empty() {
    let json_data = r#"{
            "print": {
                "vt_tray": {
                    "id": "254",
                    "tray_type": "",
                    "tray_color": "FFFFFF00",
                    "remain": 0
                }
            }
        }"#;
    let vt = parse_print(json_data).vt_tray.unwrap();
    assert_eq!(vt.tray_type.as_deref(), Some(""));
    assert_eq!(vt.remain, Some(0));
}

#[test]
fn test_hw_switch_state_and_ams_status() {
    let json = r#"{
            "print": {
                "hw_switch_state": 1,
                "ams_status": 768,
                "s_obj": [2, 5, 7]
            }
        }"#;
    let print = parse_print(json);
    assert_eq!(print.hw_switch_state, Some(1));
    assert_eq!(print.ams_status, Some(768));
    assert_eq!(print.s_obj, Some(vec![2, 5, 7]));
}

#[test]
fn test_vir_slot_deserialization() {
    let json = r#"{
            "print": {
                "vir_slot": [
                    {
                        "id": "254",
                        "tray_type": "PLA",
                        "tray_color": "76D9F4FF",
                        "remain": 0,
                        "cali_idx": -1,
                        "k": 0.02
                    },
                    {
                        "id": "255",
                        "tray_type": "PETG",
                        "tray_color": "FF0000FF",
                        "remain": 50
                    }
                ]
            }
        }"#;
    let print = parse_print(json);
    let slots = print.vir_slot.unwrap();
    assert_eq!(slots.len(), 2);
    assert_eq!(slots[0].id, "254");
    assert_eq!(slots[0].tray_type.as_deref(), Some("PLA"));
    assert_eq!(slots[1].id, "255");
    assert_eq!(slots[1].tray_type.as_deref(), Some("PETG"));
    assert_eq!(slots[1].remain, Some(50));
}

#[test]
fn test_ams_status_report_extra_fields() {
    let json = r#"{
            "print": {
                "ams": {
                    "ams": [],
                    "tray_read_done_bits": "ff",
                    "tray_reading_bits": "0",
                    "tray_tar": "3",
                    "insert_flag": true,
                    "power_on_flag": false,
                    "cali_id": 1,
                    "cali_stat": 0
                }
            }
        }"#;
    let ams = parse_print(json).ams.unwrap();
    assert_eq!(ams.tray_read_done_bits.as_deref(), Some("ff"));
    assert_eq!(ams.tray_reading_bits.as_deref(), Some("0"));
    assert_eq!(ams.tray_tar.as_deref(), Some("3"));
    assert_eq!(ams.insert_flag, Some(true));
    assert_eq!(ams.power_on_flag, Some(false));
    assert_eq!(ams.cali_id, Some(1));
    assert_eq!(ams.cali_stat, Some(0));
}

#[test]
fn test_ams_status_report_calibrate_remain_flag_and_cfs() {
    // calibrate_remain_flag (bool) and cfs (typed Vec<AmsFilamentStep>).
    let json = r#"{
            "print": {
                "ams": {
                    "ams": [],
                    "calibrate_remain_flag": true,
                    "cfs": [2, 9, 5, 7]
                }
            }
        }"#;
    let ams = parse_print(json).ams.unwrap();
    assert_eq!(ams.calibrate_remain_flag, Some(true));
    assert_eq!(
        ams.cfs,
        Some(vec![
            AmsFilamentStep::HeatNozzle,
            AmsFilamentStep::SwitchExtruder,
            AmsFilamentStep::PushNewFilament,
            AmsFilamentStep::PurgeOldFilament,
        ])
    );
}

#[test]
fn test_ams_filament_step_unknown_value_preserved() {
    let json = r#"{
            "print": {
                "ams": { "ams": [], "cfs": [99] }
            }
        }"#;
    let ams = parse_print(json).ams.unwrap();
    assert_eq!(ams.cfs, Some(vec![AmsFilamentStep::Unknown(99)]));
}

#[test]
fn test_ams_unit_dry_fan_status() {
    // Bits 18-19 = dry_fan1_status, bits 20-21 = dry_fan2_status.
    // "3c0000" = 0b0011_1100 at bits 16-23: fan1 (bits18-19) = 0b11 = 3, fan2 (bits20-21) = 0b11 = 3.
    let unit = unit_with_info("3c0000");
    assert_eq!(unit.dry_fan1_status(), Some(AmsDryFanStatus::Other(3)));
    assert_eq!(unit.dry_fan2_status(), Some(AmsDryFanStatus::Other(3)));

    let unit_off = AmsUnit {
        info: Some("0".into()),
        ..unit
    };
    assert_eq!(unit_off.dry_fan1_status(), Some(AmsDryFanStatus::Off));
    assert_eq!(unit_off.dry_fan2_status(), Some(AmsDryFanStatus::Off));
}

#[test]
fn test_ams_unit_info_bitmask() {
    let json = r#"{
            "print": {
                "ams": {
                    "ams": [
                        {
                            "id": "0",
                            "temp": "26.0",
                            "humidity": "3",
                            "info": "11002103",
                            "dry_sf_reason": [0, 0, 0, 0],
                            "tray": []
                        }
                    ]
                }
            }
        }"#;
    let unit = &parse_print(json).ams.unwrap().ams.unwrap()[0];
    assert_eq!(unit.info.as_deref(), Some("11002103"));
    assert_eq!(unit.dry_sf_reason, Some(vec![0, 0, 0, 0]));

    // Call the real accessors instead of hand-rolling the same bit math here — a
    // regression in ams_type()/extruder_assignment()'s shift/mask constants wouldn't have been
    // caught by this test recomputing the expected value independently.
    assert_eq!(unit.ams_type(), Some(3));
    // Type 3 is an AMS 2 Pro (BambuStudio `DevAmsType::N3F`), not an AMS Lite — that is `2`. The
    // earlier comment here said AMS Lite, which is also what the doc comment on ams_type() used
    // to claim; asserting through the typed accessor makes the claim checkable instead of prose.
    assert_eq!(unit.unit_model(), Some(AmsUnitModel::Ams2Pro));
    assert_eq!(unit.extruder_assignment(), Some(1)); // Left/deputy extruder
}

/// A `print.ams` block shaped like ha-bambulab's `MOCK-H3C.json` (unit id 32, type 6, two zones),
/// reduced to three trays. No serials or access codes.
///
/// The `state` values are the captured ones: `283` on loaded trays, `160` on empty ones.
const H3C_AMS_JSON: &str = r#"{
    "print": { "ams": {
        "ams": [{
            "id": "32",
            "info": "240002006",
            "dry_info": "1",
            "zone_info": [
                { "zone_id": 0, "zone_slots": [5, 7], "temp": "16.7", "humidity": "4",
                  "humidity_raw": "27", "dry_time": 8, "info": "240002006", "zone_dry_info": "1",
                  "dry_sf_reason": [],
                  "dry_setting": { "dry_duration": -1, "dry_filament": "", "dry_temperature": -1 } },
                { "zone_id": 1, "zone_slots": [0, 1, 2, 3, 4, 6, 8], "temp": "16.2",
                  "humidity": "2", "humidity_raw": "41", "dry_time": 8, "info": "240002006",
                  "zone_dry_info": "0", "dry_sf_reason": [] }
            ],
            "tray": [
                { "id": "0", "state": 283, "tray_type": "PLA", "tray_color": "000000FF", "remain": 34 },
                { "id": "1", "state": 283, "tray_type": "PLA", "tray_color": "FFFFFFFF", "remain": 90 },
                { "id": "2", "state": 160 },
                { "id": "8", "state": 160 }
            ]
        }],
        "ams_exist_bits": "2000",
        "tray_exist_bits": "30000000",
        "tray_now": "255"
    } }
}"#;

#[test]
fn test_ams_3h_zone_info_and_drying_support() {
    let report = parse_report(H3C_AMS_JSON);
    let ams = report.print.unwrap().ams.unwrap();
    let unit = ams.unit(32).expect("unit 32 is addressable by its id");
    assert_eq!(unit.unit_model(), Some(AmsUnitModel::Ams3H));
    assert_eq!(unit.display_name().as_deref(), Some("AMS-3H"));
    // BambuStudio's `s_ams_display_formats` labels `ZMULTI_B` (type 7) "AMS-3P".
    let ams_3p = parse_report(r#"{"print":{"ams":{"ams":[{"id":"33","info":"7"}]}}}"#);
    let ams_3p = &ams_3p.print.unwrap().ams.unwrap().ams.unwrap()[0];
    assert_eq!(ams_3p.unit_model(), Some(AmsUnitModel::Ams3P));
    assert_eq!(ams_3p.display_name().as_deref(), Some("AMS-3P"));
    assert_eq!(unit.tray.as_ref().unwrap().len(), 4);
    assert_eq!(ams.tray(32, 8).and_then(AmsTray::slot), Some(8));

    let zones = unit.zone_info.as_deref().unwrap();
    assert_eq!(zones.len(), 2);
    assert_eq!(zones[0].zone_id, Some(0));
    assert_eq!(zones[0].zone_slots, vec![5, 7]);
    assert_eq!(zones[0].humidity_percent(), Some(27));
    assert_eq!(zones[0].humidity_level(), Some(4));
    assert_eq!(zones[0].temperature_c(), Some(16.7));
    assert_eq!(zones[0].dry_time, Some(8));
    assert_eq!(
        zones[0].dry_setting.as_ref().unwrap().dry_temperature,
        Some(-1)
    );
    assert_eq!(zones[1].zone_slots.len(), 7);

    // `DevAmsZone::SupportDrying`: exactly two slots.
    assert!(zones[0].supports_drying());
    assert!(!zones[1].supports_drying());
    // `DevAms::SupportDrying`: any zone.
    assert_eq!(unit.supports_drying(), Some(true));

    // No zone with two slots, or no zones at all: no drying.
    let mut no_dry = unit.clone();
    no_dry.zone_info.as_mut().unwrap().remove(0);
    assert_eq!(no_dry.supports_drying(), Some(false));
    no_dry.zone_info = None;
    assert_eq!(no_dry.supports_drying(), Some(false));
}

#[test]
fn test_ams_zone_slots_accept_numeric_strings_and_drop_junk() {
    let ams = parse_report(
        r#"{"print":{"ams":{"ams":[{"id":"32","zone_info":[
            {"zone_id":0,"zone_slots":["5", 7, "x", null, 300]},
            {"zone_id":1,"zone_slots":null},
            {"zone_id":2}]}]}}}"#,
    )
    .print
    .unwrap()
    .ams
    .unwrap();
    let zones = ams.unit(32).unwrap().zone_info.as_deref().unwrap();
    assert_eq!(zones[0].zone_slots, vec![5, 7]);
    assert!(zones[1].zone_slots.is_empty() && zones[2].zone_slots.is_empty());
}

#[test]
fn test_ams_3h_tray_states_above_255_parse_and_read_loaded_by_metadata() {
    let ams = parse_report(H3C_AMS_JSON).print.unwrap().ams.unwrap();
    for slot in [0, 1] {
        let tray = ams.tray(32, slot).unwrap();
        assert_eq!(tray.state, Some(283));
        assert_eq!(tray.state(), 283);
        // 283 is none of 0 / 9 / 10, so the metadata rule decides: `tray_type` is set.
        assert!(tray.is_loaded(32));
        assert_eq!(tray.material(), Some("PLA"));
    }
    for slot in [2, 8] {
        let tray = ams.tray(32, slot).unwrap();
        assert_eq!(tray.state, Some(160));
        assert_eq!(tray.material(), None);
        // No metadata and not state 11: empty.
        assert!(!tray.is_loaded(32));
    }
}

#[test]
fn test_ams_3h_tray_exist_bits_decode_against_28_plus_slot() {
    use crate::ams::evaluate_spool_presence;
    let ams = parse_report(H3C_AMS_JSON).print.unwrap().ams.unwrap();
    let bits = ams.tray_exist_bits.as_deref().unwrap();
    // "30000000" is bits 28 and 29: slots 0 and 1 are present, slot 2 is not. (Both are loaded
    // in the capture's tray list as well.)
    assert_eq!(ams.ams_exist_bits.as_deref(), Some("2000")); // bit 13
    assert_eq!(evaluate_spool_presence(bits, 32, 0), Some(true));
    assert_eq!(evaluate_spool_presence(bits, 32, 1), Some(true));
    assert_eq!(evaluate_spool_presence(bits, 32, 2), Some(false));
    assert_eq!(evaluate_spool_presence(bits, 32, 9), None);
}

#[test]
fn test_ams_zone_info_merges_by_replacement_and_survives_absence() {
    let first = parse_report(H3C_AMS_JSON).print.unwrap().ams.unwrap();
    let mut cached = first.clone();
    // A push for the unit that omits `zone_info` leaves the cached zones alone.
    let partial =
        parse_report(r#"{"print":{"ams":{"ams":[{"id":"32","info":"240002006","temp":"20"}]}}}"#)
            .print
            .unwrap()
            .ams
            .unwrap();
    cached.merge_from(&partial);
    assert_eq!(
        cached.unit(32).unwrap().zone_info.as_ref().unwrap().len(),
        2
    );
    // A present array replaces them.
    let one = parse_report(
        r#"{"print":{"ams":{"ams":[{"id":"32","zone_info":[{"zone_id":1,"zone_slots":[0,1]}]}]}}}"#,
    )
    .print
    .unwrap()
    .ams
    .unwrap();
    cached.merge_from(&one);
    let zones = cached.unit(32).unwrap().zone_info.as_ref().unwrap();
    assert_eq!(zones.len(), 1);
    assert_eq!(zones[0].zone_id, Some(1));
}

#[test]
fn test_ams_unit_model_table() {
    for (wire, model, dry_range, slots) in UNIT_MODELS {
        assert_eq!(
            AmsUnitModel::from_wire(wire),
            Some(model),
            "wire type {wire}"
        );
        // Both bounds, not just the ceiling — BambuStudio rejects sub-45 °C as well.
        assert_eq!(model.dry_temp_range(), dry_range, "{model:?}");
        // Zoned types (AMS 3H, AMS 3P) answer drying per zone, so the type says no.
        let zoned = matches!(model, AmsUnitModel::Ams3H | AmsUnitModel::Ams3P);
        assert_eq!(
            model.supports_drying(),
            dry_range.is_some() && !zoned,
            "{model:?}"
        );
        assert_eq!(model.slot_count(), slots, "{model:?}");
    }

    // An unknown type must not be folded onto a neighbouring variant — a wrong guess here is how
    // a drying command reaches a unit with no heater.
    for wire in 8..=0xF {
        assert_eq!(AmsUnitModel::from_wire(wire), None, "wire type {wire}");
    }
}

#[test]
fn test_dry_block_reason_code_roundtrip_and_user_action_split() {
    // BambuStudio's CannotDryReason: 0-8 (which bambuddy also enumerates) and 10. 9 is unassigned.
    for code in (0..=8).chain([10]) {
        assert_eq!(DryBlockReason::from_code(code).code(), code);
        assert!(
            !matches!(DryBlockReason::from_code(code), DryBlockReason::Other(_)),
            "code {code} must be a known reason"
        );
    }

    // A code newer firmware may add survives as Other rather than being folded onto a
    // neighbouring variant, and round-trips.
    assert_eq!(DryBlockReason::from_code(42), DryBlockReason::Other(42));
    assert_eq!(DryBlockReason::Other(42).code(), 42);
    assert_eq!(DryBlockReason::from_code(9), DryBlockReason::Other(9));

    // bambuddy's POWER_REASON_CODES = {1, 8} plus RETRACT_REASON_CODE = 3, and BambuStudio's
    // manual-unload 10. Everything else, including an unknown code, reads as transient so a
    // caller keeps retrying.
    for code in (0..=8).chain([10]) {
        let expected = matches!(code, 1 | 3 | 8 | 10);
        assert_eq!(
            DryBlockReason::from_code(code).needs_user_action(),
            expected,
            "code {code}"
        );
    }
    assert!(!DryBlockReason::Other(42).needs_user_action());
}

#[test]
fn test_dry_block_reasons_decode_from_unit() {
    let json_data = r#"{
        "print": {
            "ams": {
                "ams": [
                    { "id": "0", "temp": "26.0", "humidity": "3", "dry_sf_reason": [2, 8, 6] }
                ]
            }
        }
    }"#;
    let report = parse_report(json_data);
    let unit = &report.print.as_ref().unwrap().ams.as_ref().unwrap().units()[0];

    // Decoded in reported order, raw field untouched — the enum is a layer over the Vec<i32>,
    // not a replacement for it.
    assert_eq!(unit.dry_sf_reason.as_deref(), Some([2, 8, 6].as_slice()));
    assert_eq!(
        unit.dry_block_reasons(),
        Some(vec![
            DryBlockReason::AmsBusy,
            DryBlockReason::ExternalPowerRequired,
            DryBlockReason::AlreadyDrying,
        ])
    );

    // Two transient reasons bracket one that needs the user — the user-action reason is the one
    // worth showing, even though it is not first.
    assert_eq!(
        unit.primary_dry_block_reason(),
        Some(DryBlockReason::ExternalPowerRequired)
    );
}

#[test]
fn test_primary_dry_block_reason_falls_back_to_first_reported() {
    let json_data = r#"{
        "print": {
            "ams": {
                "ams": [
                    { "id": "0", "temp": "26.0", "humidity": "3", "dry_sf_reason": [6, 2] },
                    { "id": "1", "temp": "26.0", "humidity": "3" }
                ]
            }
        }
    }"#;
    let report = parse_report(json_data);
    let units = &report.print.as_ref().unwrap().ams.as_ref().unwrap().units();

    // No reason needs the user, so reported order decides.
    assert_eq!(
        units[0].primary_dry_block_reason(),
        Some(DryBlockReason::AlreadyDrying)
    );

    // An absent field stays None rather than becoming an empty list — "the firmware said
    // nothing" and "the firmware reported no blockers" are not the same claim.
    assert_eq!(units[1].dry_block_reasons(), None);
    assert_eq!(units[1].primary_dry_block_reason(), None);
}

#[test]
fn test_ams_unit_model_none_when_info_absent_or_unknown() {
    let mut unit = AmsUnit {
        id: "0".into(),
        temp: Some("26.0".into()),
        humidity: Some("3".into()),
        ..Default::default()
    };
    // Older firmware omits `info` entirely; "unknown" must not read as a capability.
    assert_eq!(unit.unit_model(), None);

    // A type this crate doesn't know still surfaces raw through ams_type().
    unit.info = Some("1100210F".into());
    assert_eq!(unit.ams_type(), Some(0xF));
    assert_eq!(unit.unit_model(), None);
}

#[test]
fn test_ams_unit_display_name() {
    // BambuStudio `DevAms::GetDisplayName` (`DeviceCore/DevFilaSystem.cpp`).
    let named = |json: &str| {
        serde_json::from_str::<AmsUnit>(json)
            .unwrap()
            .display_name()
    };
    assert_eq!(
        named(r#"{"id":"0","info":"2003"}"#).as_deref(),
        Some("AMS 2 Pro(1)")
    );
    assert_eq!(
        named(r#"{"id":"1","info":"1001"}"#).as_deref(),
        Some("AMS(2)")
    );
    assert_eq!(
        named(r#"{"id":"0","info":"2"}"#).as_deref(),
        Some("AMS Lite(1)")
    );
    assert_eq!(
        named(r#"{"id":"128","info":"4"}"#).as_deref(),
        Some("AMS HT(1)")
    );
    assert_eq!(
        named(r#"{"id":"130","info":"4"}"#).as_deref(),
        Some("AMS HT(3)")
    );
    // The A2L's AMS Lite: physical 16, normalized to 6 on ingest, numbered from 16 upstream.
    assert_eq!(
        named(r#"{"id":"16","info":"5"}"#).as_deref(),
        Some("AMS Lite(1)")
    );
    // A type this crate doesn't know, or no `info` at all, falls back to "AMS" as upstream does.
    assert_eq!(named(r#"{"id":"2","info":"F"}"#).as_deref(), Some("AMS(3)"));
    assert_eq!(named(r#"{"id":"2"}"#).as_deref(), Some("AMS(3)"));
    assert_eq!(named(r#"{"id":"x","info":"1"}"#), None);
}

#[test]
fn test_p1s_capture_reports_an_ams_2_pro() {
    // Regression pin for the mislabelling this replaced: tests/mocks/P1S.json carries
    // info "2003" with a populated humidity_raw, which is an AMS 2 Pro attached to a P1S — a
    // combination that is real (the unit dries; the P1S just can't command it remotely) and was
    // previously read as an AMS Lite.
    let unit = AmsUnit {
        id: "0".into(),
        temp: Some("28.4".into()),
        humidity: Some("5".into()),
        humidity_raw: Some("12".into()),
        info: Some("2003".into()),
        ..Default::default()
    };
    assert_eq!(unit.unit_model(), Some(AmsUnitModel::Ams2Pro));
    assert!(unit.unit_model().unwrap().supports_drying());
}

#[test]
fn test_kprofile_ams_linking_fields() {
    let json = r#"{
            "cali_idx": 4,
            "filament_id": "GFA01",
            "nozzle_diameter": "0.4",
            "nozzle_id": "HS00-0.4",
            "extruder_id": 0,
            "name": "PLA Matte",
            "k_value": "0.022000",
            "setting_id": "GFSA00",
            "ams_id": 0,
            "tray_id": 2
        }"#;
    let entry: crate::diagnostics::KProfileEntry = serde_json::from_str(json).unwrap();
    assert_eq!(entry.ams_id, 0);
    assert_eq!(entry.tray_id, 2);
}

#[test]
fn test_kprofile_ams_fields_absent() {
    let json = r#"{
            "cali_idx": 4,
            "filament_id": "GFA01",
            "nozzle_diameter": "0.4",
            "nozzle_id": "HS00-0.4",
            "extruder_id": 0,
            "name": "PLA",
            "k_value": "0.022",
            "setting_id": "GFSA00"
        }"#;
    let entry: crate::diagnostics::KProfileEntry = serde_json::from_str(json).unwrap();
    assert_eq!(entry.ams_id, 0);
    assert_eq!(entry.tray_id, 0);
    assert_eq!(entry.slot_id, 0);
}

#[test]
fn test_ams_unit_info_accessors_full_bitmask() {
    // "11002103": bits 0-3 = 3, bits 4-7 = 0, bits 8-11 = 1, bits 22-23 = 0
    let unit = unit_with_info("11002103");
    assert_eq!(unit.parse_info(), Some(0x11002103));
    assert_eq!(unit.ams_type(), Some(3));
    assert_eq!(unit.dry_status(), Some(AmsDryStatus::Off));
    assert_eq!(unit.extruder_assignment(), Some(1));
    assert_eq!(unit.dry_sub_status(), Some(AmsDrySubStatus::Off));
}

#[test]
fn test_ams_unit_info_accessors_short_bitmask() {
    // "2103": bits 0-3 = 3, bits 4-7 = 0, bits 8-11 = 1, bits 22-25 = 0
    let unit = unit_with_info("2103");
    assert_eq!(unit.parse_info(), Some(0x2103));
    assert_eq!(unit.ams_type(), Some(3));
    assert_eq!(unit.dry_status(), Some(AmsDryStatus::Off));
    assert_eq!(unit.extruder_assignment(), Some(1));
    assert_eq!(unit.dry_sub_status(), Some(AmsDrySubStatus::Off));
}

#[test]
fn test_ams_unit_info_accessors_dry_sub_status_distinct_bits() {
    // "19c0153": type=3 (bits 0-3), dry_status=5 (bits 4-7), extruder=1 (bits 8-11),
    // fan1=3 (bits 18-19), fan2=1 (bits 20-21), dry_sub_status=2 (bits 22-23),
    // plus a nonzero bit 24 outside every known field's mask. Every field gets a distinct
    // nonzero value so a shift/mask regression reading a neighboring field's bits instead
    // of its own would fail here, unlike the all-zero-except-one
    // fixtures elsewhere in this file.
    let unit = unit_with_info("19c0153");
    assert_eq!(unit.ams_type(), Some(3));
    assert_eq!(unit.dry_status(), Some(AmsDryStatus::Error));
    assert_eq!(unit.extruder_assignment(), Some(1));
    assert_eq!(unit.dry_fan1_status(), Some(AmsDryFanStatus::Other(3)));
    assert_eq!(unit.dry_fan2_status(), Some(AmsDryFanStatus::On));
    assert_eq!(unit.dry_sub_status(), Some(AmsDrySubStatus::Dehumidifying));
}

#[test]
fn test_ams_unit_info_accessors_right_extruder() {
    // "2003": bits 0-3 = 3, bits 4-7 = 0, bits 8-11 = 0 (right/main)
    let unit = AmsUnit {
        id: "1".into(),
        temp: Some("25.0".into()),
        humidity: Some("4".into()),
        info: Some("2003".into()),
        ..Default::default()
    };
    assert_eq!(unit.ams_type(), Some(3));
    assert_eq!(unit.dry_status(), Some(AmsDryStatus::Off));
    assert_eq!(unit.extruder_assignment(), Some(0));
    assert_eq!(unit.dry_sub_status(), Some(AmsDrySubStatus::Off));
}

#[test]
fn test_filament_switch_inlet_decodes_four_bits_not_two() {
    // bind_switch_in occupies bits 24-27 (BUG-136). Raw 0 => In-B, 1 => In-A.
    let unit = |info: &str| AmsUnit {
        id: "0".into(),
        temp: Some("26.0".into()),
        humidity: Some("3".into()),
        info: Some(info.into()),
        ..Default::default()
    };

    // 0x00000E03: bits 24-27 = 0 => In-B, and bits 8-11 = 0xE => unfixed.
    assert_eq!(
        unit("E03").filament_switch_inlet(),
        Some(FilamentSwitchInlet::InB)
    );
    assert!(unit("E03").has_unfixed_extruder());

    // 0x01000E03: bits 24-27 = 1 => In-A.
    assert_eq!(
        unit("1000E03").filament_switch_inlet(),
        Some(FilamentSwitchInlet::InA)
    );

    // 0x04000E03: bits 24-27 = 4 => not bound. A 2-bit read would mask this to 0 and
    // wrongly report In-B — this assertion is the whole point of BUG-136.
    assert_eq!(unit("4000E03").filament_switch_inlet(), None);

    // 0x0F000E03: bits 24-27 = 0xF => not bound. A 2-bit read would mask to 3.
    assert_eq!(unit("F000E03").filament_switch_inlet(), None);

    // A unit wired to a fixed extruder is not unfixed, whatever bits 24-27 hold.
    assert!(!unit("1000103").has_unfixed_extruder());

    // Absent info yields neither.
    let mut bare = unit("E03");
    bare.info = None;
    assert_eq!(bare.filament_switch_inlet(), None);
    assert!(!bare.has_unfixed_extruder());
}

#[test]
fn test_ams_unit_info_uninitialized_extruder() {
    // 0xE in bits 8-11 → extruder_assignment returns None
    let unit = unit_with_info("E03");
    assert_eq!(unit.ams_type(), Some(3));
    assert_eq!(unit.extruder_assignment(), None);
}

#[test]
fn test_ams_unit_info_absent() {
    let unit = AmsUnit {
        id: "0".into(),
        temp: Some("26.0".into()),
        humidity: Some("3".into()),
        ..Default::default()
    };
    assert_eq!(unit.parse_info(), None);
    assert_eq!(unit.ams_type(), None);
    assert_eq!(unit.dry_status(), None);
    assert_eq!(unit.extruder_assignment(), None);
    assert_eq!(unit.dry_sub_status(), None);
}

#[test]
fn test_ams_unit_info_with_dry_status() {
    // bits 4-7 = 5 → dry_status = 5
    let unit = unit_with_info("2053");
    assert_eq!(unit.ams_type(), Some(3));
    assert_eq!(unit.dry_status(), Some(AmsDryStatus::Error));
    assert_eq!(unit.extruder_assignment(), Some(0));
}

#[test]
fn test_ams_status_report_merge_from_preserves_array_on_partial_update() {
    // Confirmed via a real P1S wire capture — an incremental `print.ams` push during
    // a tray-switch can carry only `{"tray_tar": "3"}`, with the unit/tray array (and every
    // other field) entirely absent rather than explicitly emptied.
    let mut cached = AmsStatusReport {
        ams: Some(vec![AmsUnit {
            id: "0".into(),
            temp: Some("26.0".into()),
            humidity: Some("3".into()),
            ..Default::default()
        }]),
        ams_exist_bits: Some("1".into()),
        tray_exist_bits: Some("b".into()),
        tray_now: Some("3".into()),
        version: Some(20),
        ..Default::default()
    };

    let partial = AmsStatusReport {
        ams: None,
        tray_tar: Some("3".into()),
        ..Default::default()
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.units().len(),
        1,
        "unit array must survive a partial push"
    );
    assert_eq!(cached.units()[0].id, "0");
    assert_eq!(cached.tray_tar.as_deref(), Some("3"), "new field applies");
    assert_eq!(
        cached.tray_now.as_deref(),
        Some("3"),
        "untouched field stays cached"
    );
    assert_eq!(cached.ams_exist_bits.as_deref(), Some("1"));
    assert_eq!(cached.version, Some(20));
}

#[test]
fn test_ams_status_report_merge_from_prunes_units_not_in_incoming_array() {
    // BambuStudio's `DevFilaSystemParser::ParseV1_0` (`DevFilaSystem.cpp`) drops every cached
    // unit absent from a present `ams.ams` list. A push mentioning only unit "1" therefore
    // removes cached unit "0" while merging unit "1" into place.
    let mut cached = AmsStatusReport {
        ams: Some(vec![AmsUnit {
            id: "0".into(),
            temp: Some("26.0".into()),
            ..Default::default()
        }]),
        ..Default::default()
    };

    let incoming = AmsStatusReport {
        ams: Some(vec![AmsUnit {
            id: "1".into(),
            temp: Some("27.0".into()),
            ..Default::default()
        }]),
        ..Default::default()
    };

    cached.merge_from(&incoming);

    assert_eq!(
        cached.units().len(),
        1,
        "unit 0 is pruned by a unit-1-only list"
    );
    assert_eq!(cached.units()[0].id, "1");
}

#[test]
fn test_ams_status_report_merge_from_ams_list_absent_vs_present_vs_empty() {
    fn report(json: &str) -> AmsStatusReport {
        serde_json::from_str(json).unwrap()
    }
    fn cached() -> AmsStatusReport {
        report(r#"{"ams":[{"id":"0","temp":"25.0"},{"id":"1","temp":"26.0"}]}"#)
    }
    let ids = |r: &AmsStatusReport| r.units().iter().map(|u| u.id.clone()).collect::<Vec<_>>();

    // Key absent: both cached units stay.
    let mut c = cached();
    c.merge_from(&report(r#"{"tray_tar":"3"}"#));
    assert_eq!(ids(&c), ["0", "1"]);
    assert_eq!(c.tray_tar.as_deref(), Some("3"));

    // Present list naming unit 0 only: unit 1 is pruned, unit 0's fields merge.
    let mut c = cached();
    c.merge_from(&report(r#"{"ams":[{"id":"0","humidity":"4"}]}"#));
    assert_eq!(ids(&c), ["0"]);
    assert_eq!(c.units()[0].temp.as_deref(), Some("25.0"));
    assert_eq!(c.units()[0].humidity.as_deref(), Some("4"));

    // Present empty list: every unit is removed.
    let mut c = cached();
    c.merge_from(&report(r#"{"ams":[]}"#));
    assert!(c.units().is_empty());
    assert!(c.ams.as_ref().is_some_and(Vec::is_empty));
}

#[test]
fn test_ams_unit_merge_from_preserves_fields_on_absence() {
    // Confirmed against BambuStudio's DevFilaSystem.cpp — dry_time/humidity_raw/
    // dry_sf_reason (and temp/humidity/dry_setting/tray) all preserve on absence within a
    // matched unit, rather than a partial per-unit push nulling out previously-known values.
    let mut cached = AmsUnit {
        id: "0".into(),
        temp: Some("26.0".into()),
        humidity: Some("3".into()),
        humidity_raw: Some("42".into()),
        dry_time: Some(120),
        dry_setting: Some(AmsDrySetting {
            dry_temperature: Some(55),
            dry_duration: Some(12),
            dry_filament: Some("PA-CF".into()),
        }),
        info: Some("10001003".into()),
        dry_sf_reason: Some(vec![1, 2]),
        ..Default::default()
    };

    let partial = AmsUnit {
        id: "0".into(),
        temp: Some("27.0".into()),
        humidity: Some("4".into()),
        ..Default::default()
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.temp.as_deref(),
        Some("27.0"),
        "a present temp takes the incoming value"
    );
    assert_eq!(
        cached.humidity.as_deref(),
        Some("4"),
        "a present humidity takes the incoming value"
    );
    assert_eq!(
        cached.humidity_raw.as_deref(),
        Some("42"),
        "humidity_raw must survive a temp/humidity-only push"
    );
    assert_eq!(cached.dry_time, Some(120), "dry_time must survive");
    assert!(cached.dry_setting.is_some(), "dry_setting must survive");
    assert_eq!(cached.info.as_deref(), Some("10001003"));
    assert_eq!(
        cached.dry_sf_reason,
        Some(vec![1, 2]),
        "dry_sf_reason must survive"
    );
}

#[test]
fn test_p1s_print_sequence_ams_merge_never_regresses() {
    // Regression test: replays a real P1S wire capture (342 incremental pushes across
    // a full print — start through finish — including the exact partial `{"tray_tar":"3"}`-only
    // pushes that proved the bug) through `AmsStatusReport::merge_from` and asserts the merged
    // unit array never drops from non-empty back to empty mid-sequence, the failure mode
    // `merge_from` fixes. Captured via `bambino-cli dump --follow` during a
    // real tray-load on a P1S.
    let capture = include_str!("../../../../tests/mocks/P1S_print_sequence.ndjson");

    let mut merged: Option<AmsStatusReport> = None;
    let mut saw_non_empty = false;

    for line in capture.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let report: TelemetryReport = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("failed to parse capture line: {e}\n{line}"));
        let Some(ams) = report.print.and_then(|p| p.ams) else {
            continue;
        };

        match &mut merged {
            Some(cached) => cached.merge_from(&ams),
            None => merged = Some(*ams),
        }

        let unit_count = merged.as_ref().unwrap().units().len();
        if unit_count > 0 {
            saw_non_empty = true;
        } else if saw_non_empty {
            panic!(
                "AMS unit array regressed to empty after being non-empty earlier in the \
                 sequence — merge_from must preserve it across a partial push"
            );
        }
    }

    assert!(
        saw_non_empty,
        "capture never reported a non-empty AMS unit array — fixture may be stale"
    );
}

#[test]
fn test_ams_tray_merge_from_preserves_fields_on_absence() {
    // Confirmed against BambuStudio's `ParseAmsTrayInfo` — a partial per-tray push (e.g. just
    // `state` changing) must not clobber previously-known fields the push didn't repeat.
    let mut cached = AmsTray {
        id: "0".into(),
        state: Some(11),
        tray_type: Some("PLA".into()),
        tray_color: Some("FF0000FF".into()),
        tag_uid: Some("ABCDEF1234567890".into()),
        tray_uuid: Some("UUID_MOCK".into()),
        remain: Some(80),
        nozzle_temp_max: Some("220".into()),
        nozzle_temp_min: Some("190".into()),
        k: Some(0.02),
        n: Some(1),
        ..Default::default()
    };

    let partial = AmsTray {
        id: "0".into(),
        state: Some(10),
        ..Default::default()
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.state,
        Some(10),
        "state always takes the incoming value"
    );
    assert_eq!(
        cached.tray_type.as_deref(),
        Some("PLA"),
        "tray_type must survive a state-only push"
    );
    assert_eq!(cached.tray_color.as_deref(), Some("FF0000FF"));
    assert_eq!(
        cached.tag_uid.as_deref(),
        Some("ABCDEF1234567890"),
        "tag_uid must survive absence — deliberately diverges from BambuStudio's literal \
         reset-to-default, see AmsTray::merge_from's doc comment"
    );
    assert_eq!(cached.tray_uuid.as_deref(), Some("UUID_MOCK"));
    assert_eq!(
        cached.remain,
        Some(80),
        "remain must survive absence — same deliberate divergence as tag_uid"
    );
    assert_eq!(cached.nozzle_temp_max.as_deref(), Some("220"));
    assert_eq!(cached.k, Some(0.02));
    assert_eq!(cached.n, Some(1));
}

#[test]
fn test_ams_tray_remain_g_and_filament_setting_id() {
    // Wire keys are `remain_g` and `setting_id` (the latter renamed to
    // `filament_setting_id` in this crate to avoid confusion with `tray_info_idx`).
    let json = r#"{
            "print": {
                "ams": {
                    "ams": [
                        {
                            "id": "0",
                            "temp": "26.0",
                            "humidity": "3",
                            "tray": [
                                { "id": "0", "remain_g": 420, "setting_id": "GFL99" },
                                { "id": "1", "remain_g": -1 },
                                { "id": "2", "remain_g": 0 }
                            ]
                        }
                    ]
                }
            }
        }"#;
    let unit = &parse_print(json).ams.unwrap().ams.unwrap()[0];
    let trays = unit.tray.as_ref().unwrap();

    assert_eq!(trays[0].remain_g, Some(420));
    assert_eq!(trays[0].filament_setting_id.as_deref(), Some("GFL99"));
    assert_eq!(trays[0].remaining_weight_grams(), Some(420));

    // -1 sentinel ("not provided by firmware") translates to None via the accessor.
    assert_eq!(trays[1].remain_g, Some(-1));
    assert_eq!(trays[1].remaining_weight_grams(), None);

    // 0 ("confirmed empty") also translates to None, matching BambuStudio's
    // get_filament_remain_weight().
    assert_eq!(trays[2].remain_g, Some(0));
    assert_eq!(trays[2].remaining_weight_grams(), None);
}

#[test]
fn test_ams_tray_remain_g_absent() {
    let tray = AmsTray::default();
    assert_eq!(tray.remain_g, None);
    assert_eq!(tray.remaining_weight_grams(), None);
    assert_eq!(tray.filament_setting_id, None);
}

#[test]
fn test_ams_unit_merge_from_keys_and_prunes_trays() {
    // Finding 1: a tray_id present in both cached and incoming arrays must field-merge (not
    // get wholesale-replaced by whatever subset of fields the incoming push repeats), a new
    // tray_id must be added, and a cached tray_id absent from a *present* incoming array must
    // be pruned — confirmed against `ParseAmsInfo`'s `existing_tray_set`-gated erase loop.
    let mut cached = AmsUnit {
        id: "0".into(),
        temp: Some("26.0".into()),
        humidity: Some("3".into()),
        tray: Some(vec![
            AmsTray {
                id: "0".into(),
                state: Some(11),
                tray_type: Some("PLA".into()),
                tray_color: Some("FF0000FF".into()),
                remain: Some(85),
                ..Default::default()
            },
            AmsTray {
                id: "1".into(),
                state: Some(9),
                ..Default::default()
            },
        ]),
        ..Default::default()
    };

    // Incoming push: tray 0 gets a partial field update (remain only), tray 1 is absent
    // (pruned), tray 2 is new (added).
    let partial = AmsUnit {
        id: "0".into(),
        temp: Some("27.0".into()),
        humidity: Some("4".into()),
        tray: Some(vec![
            AmsTray {
                id: "0".into(),
                remain: Some(70),
                ..Default::default()
            },
            AmsTray {
                id: "2".into(),
                state: Some(11),
                tray_type: Some("PETG".into()),
                ..Default::default()
            },
        ]),
        ..Default::default()
    };

    cached.merge_from(&partial);

    let trays = cached.tray.as_ref().unwrap();
    assert_eq!(
        trays.len(),
        2,
        "tray 1 must be pruned, tray 2 must be added"
    );
    assert!(
        !trays.iter().any(|t| t.id == "1"),
        "tray absent from a present incoming array must be pruned"
    );

    let tray0 = trays.iter().find(|t| t.id == "0").unwrap();
    assert_eq!(tray0.remain, Some(70), "new field applies");
    assert_eq!(
        tray0.tray_type.as_deref(),
        Some("PLA"),
        "fields absent from the incoming partial tray push must survive"
    );
    assert_eq!(tray0.tray_color.as_deref(), Some("FF0000FF"));

    let tray2 = trays.iter().find(|t| t.id == "2").unwrap();
    assert_eq!(tray2.tray_type.as_deref(), Some("PETG"));
}

#[test]
fn test_ams_unit_merge_from_absent_tray_key_leaves_cache_untouched() {
    // `tray: None` (the wire's `tray` key entirely absent from this push) must leave the
    // cached trays untouched — distinct from `tray: Some(vec![])` (key present but empty),
    // which prunes every cached tray. See AmsUnit::tray's doc comment.
    let mut cached = AmsUnit {
        id: "0".into(),
        temp: Some("26.0".into()),
        humidity: Some("3".into()),
        tray: Some(vec![AmsTray {
            id: "0".into(),
            tray_type: Some("PLA".into()),
            ..Default::default()
        }]),
        ..Default::default()
    };

    let partial = AmsUnit {
        id: "0".into(),
        temp: Some("27.0".into()),
        humidity: Some("4".into()),
        ..Default::default()
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.tray.as_ref().unwrap().len(),
        1,
        "absent tray key must not touch cached trays"
    );
}

#[test]
fn test_partial_ams_unit_without_temp_or_humidity_keeps_cached_values() {
    // Regression (#338): `temp`/`humidity` were required, so a partial unit push without them
    // failed `print.ams` and with it the whole frame.
    let partial: AmsUnit =
        serde_json::from_str(r#"{ "id": "0", "dry_time": 30 }"#).expect("partial unit");
    assert_eq!(partial.temp, None);
    assert_eq!(partial.humidity, None);

    let mut cached: AmsUnit =
        serde_json::from_str(r#"{ "id": "0", "temp": "26.0", "humidity": "3" }"#).expect("unit");
    cached.merge_from(&partial);
    assert_eq!(
        cached.temp.as_deref(),
        Some("26.0"),
        "absent temp keeps the cached value"
    );
    assert_eq!(
        cached.humidity.as_deref(),
        Some("3"),
        "absent humidity keeps the cached value"
    );
    assert_eq!(cached.dry_time, Some(30));
}

#[test]
fn test_ams_unit_merge_from_present_empty_tray_prunes_all() {
    // `tray: Some(vec![])` — key present but empty — must prune every cached tray, matching
    // `ParseAmsInfo`'s prune loop running (with an empty existing_tray_set) whenever the
    // `tray` key is present at all, even with zero elements.
    let mut cached = AmsUnit {
        id: "0".into(),
        temp: Some("26.0".into()),
        humidity: Some("3".into()),
        tray: Some(vec![AmsTray {
            id: "0".into(),
            tray_type: Some("PLA".into()),
            ..Default::default()
        }]),
        ..Default::default()
    };

    let partial = AmsUnit {
        id: "0".into(),
        temp: Some("27.0".into()),
        humidity: Some("4".into()),
        tray: Some(vec![]),
        ..Default::default()
    };

    cached.merge_from(&partial);

    assert_eq!(
        cached.tray.as_ref().unwrap().len(),
        0,
        "a present-but-empty tray array must prune every cached tray"
    );
}

#[test]
fn test_ams_filament_step_codes_roundtrip() {
    for code in 0..=0x12 {
        let step = AmsFilamentStep::from(code);
        assert!(!matches!(step, AmsFilamentStep::Unknown(_)), "code {code}");
        assert_eq!(i64::from(step), code);
    }
    assert_eq!(AmsFilamentStep::from(0x13), AmsFilamentStep::Unknown(0x13));
    assert_eq!(i64::from(AmsFilamentStep::Unknown(99)), 99);
}

#[test]
fn test_ams_unit_drying_accessors_separate_unknown_from_unable() {
    // AMS 2 Pro (type 3) dries; the original AMS (type 1) can't; no `info` means unknown.
    assert_eq!(unit_with_info("3").supports_drying(), Some(true));
    assert_eq!(unit_with_info("3").dry_temp_range(), Some((45, 65)));
    assert_eq!(unit_with_info("1").supports_drying(), Some(false));
    let unknown = AmsUnit {
        id: "0".into(),
        ..Default::default()
    };
    assert_eq!(unknown.supports_drying(), None);
    assert_eq!(unknown.dry_temp_range(), None);
}

#[test]
fn test_ams_typed_accessors() {
    let tray = AmsTray {
        id: "2".into(),
        tray_type: Some("PETG".into()),
        tray_color: Some("FF8000CC".into()),
        nozzle_temp_min: Some("230".into()),
        nozzle_temp_max: Some("260".into()),
        remain: Some(42),
        ..Default::default()
    };
    assert_eq!(tray.slot(), Some(2));
    assert_eq!(tray.material(), Some("PETG"));
    assert_eq!(tray.color_rgba(), Some([0xFF, 0x80, 0x00, 0xCC]));
    assert_eq!(tray.nozzle_temp_range(), Some((230, 260)));
    assert_eq!(tray.remain_percent(), Some(42));

    let blank = AmsTray {
        id: "x".into(),
        tray_type: Some("Empty".into()),
        tray_color: Some("FF8000".into()),
        remain: Some(-1),
        ..Default::default()
    };
    assert_eq!(blank.slot(), None);
    assert_eq!(blank.material(), None);
    assert_eq!(blank.color_rgba(), None);
    assert_eq!(blank.nozzle_temp_range(), None);
    assert_eq!(blank.remain_percent(), None);

    let unit = AmsUnit {
        id: "1".into(),
        temp: Some("26.5".into()),
        humidity: Some("4".into()),
        humidity_raw: Some("17".into()),
        tray: Some(vec![tray]),
        ..Default::default()
    };
    assert_eq!(unit.ams_id(), Some(1));
    assert_eq!(unit.temperature_c(), Some(26.5));
    assert_eq!(unit.humidity_level(), Some(4));
    assert_eq!(unit.humidity_percent(), Some(17));

    let report = AmsStatusReport {
        ams: Some(vec![unit]),
        ..Default::default()
    };
    assert_eq!(report.unit(1).and_then(AmsUnit::ams_id), Some(1));
    assert!(report.unit(0).is_none());
    assert_eq!(report.tray(1, 2).and_then(AmsTray::material), Some("PETG"));
    assert!(report.tray(1, 3).is_none());
}

/// Parses an `ams` object (the value of `print.ams`) on its own.
fn parse_ams_status(json: &str) -> AmsStatusReport {
    serde_json::from_str(json).expect("ams object parses")
}

#[test]
fn test_ams_filament_change_fields_parse() {
    let ams = parse_ams_status(
        r#"{"ams":[],"stat":257,"cfs":[2,5],"cfs_m":[[2,5],[3,99]],"csl":[8192,8193],"cs":[1]}"#,
    );
    assert_eq!(ams.stat, Some(257));
    assert_eq!(
        ams.cfs_m,
        Some(vec![
            vec![
                AmsFilamentStep::HeatNozzle,
                AmsFilamentStep::PushNewFilament
            ],
            vec![AmsFilamentStep::CutFilament, AmsFilamentStep::Unknown(99)],
        ])
    );
    assert_eq!(ams.csl, Some(vec![8192, 8193]));
    assert_eq!(ams.cs, Some(vec![1]));
}

/// The H3C/P3C captures (ha-bambulab `MOCK-H3C.json`, `MOCK-P3C.json`) idle with these values.
#[test]
fn test_ams_filament_change_fields_idle_capture_shape() {
    let ams = parse_ams_status(r#"{"ams":[],"cfs":[2,5,7],"cfs_m":[],"csl":[8192],"stat":0}"#);
    assert_eq!(ams.cfs_m, Some(vec![]));
    assert_eq!(ams.csl, Some(vec![8192]));
    assert_eq!(ams.cs, None);
    assert_eq!(ams.task_run_status(), Some(AmsTaskRunStatus::Normal));
}

#[test]
fn test_ams_filament_change_fields_absent_are_none() {
    let ams = parse_ams_status(r#"{"ams":[]}"#);
    assert_eq!(ams.stat, None);
    assert_eq!(ams.cfs_m, None);
    assert_eq!(ams.csl, None);
    assert_eq!(ams.cs, None);
    assert_eq!(ams.task_run_status(), None);
    assert!(ams.changing_slot_codes().is_empty());
    assert!(ams.filament_change_steps(0).is_empty());
}

#[test]
fn test_ams_task_run_status_reads_the_low_four_bits() {
    let status = |stat: i32| {
        AmsStatusReport {
            stat: Some(stat),
            ..Default::default()
        }
        .task_run_status()
    };
    assert_eq!(status(0), Some(AmsTaskRunStatus::Normal));
    assert_eq!(status(1), Some(AmsTaskRunStatus::Abnormal));
    // Bits above the low four belong to other fields.
    assert_eq!(status(0x10), Some(AmsTaskRunStatus::Normal));
    assert_eq!(status(0x21), Some(AmsTaskRunStatus::Abnormal));
    assert_eq!(status(0x7), Some(AmsTaskRunStatus::Unknown(7)));
}

/// A wrong type degrades its own field, never the whole report.
#[test]
fn test_ams_filament_change_fields_tolerate_wrong_types() {
    let ams = parse_ams_status(
        r#"{"ams":[],"stat":"3","cfs_m":"x","csl":{"a":1},"cs":[1,"b",2.5,3],"tray_now":"1"}"#,
    );
    assert_eq!(ams.stat, Some(3));
    assert_eq!(ams.cfs_m, Some(vec![]));
    assert_eq!(ams.csl, Some(vec![]));
    assert_eq!(ams.cs, Some(vec![1, 3]));
    assert_eq!(ams.tray_now.as_deref(), Some("1"));

    // A bad row stays in place, empty, so later rows keep their sub-step index.
    let ams = parse_ams_status(r#"{"ams":[],"cfs_m":[[2],"x",[5]]}"#);
    assert_eq!(
        ams.cfs_m,
        Some(vec![
            vec![AmsFilamentStep::HeatNozzle],
            vec![],
            vec![AmsFilamentStep::PushNewFilament],
        ])
    );

    let ams = parse_ams_status(r#"{"ams":[],"stat":null,"cfs_m":null,"csl":null}"#);
    assert_eq!(ams.stat, None);
    assert_eq!(ams.cfs_m, Some(vec![]));
    assert_eq!(ams.csl, Some(vec![]));
}

#[test]
fn test_ams_changing_slot_codes_prefer_csl_over_cs() {
    let both = parse_ams_status(r#"{"csl":[1],"cs":[2]}"#);
    assert_eq!(both.changing_slot_codes(), [1]);
    let cs_only = parse_ams_status(r#"{"cs":[2]}"#);
    assert_eq!(cs_only.changing_slot_codes(), [2]);
    // A present but unreadable `csl` still wins, as BambuStudio's key test is on presence.
    let bad_csl = parse_ams_status(r#"{"csl":"x","cs":[2]}"#);
    assert!(bad_csl.changing_slot_codes().is_empty());
}

#[test]
fn test_ams_changing_slots_decode_against_reported_trays() {
    let ams = parse_ams_status(
        r#"{"ams":[
            {"id":"0","tray":[{"id":"0"},{"id":"1"}]},
            {"id":"2","tray":[{"id":"0"},{"id":"1"}]},
            {"id":"16","tray":[{"id":"1"}]}
        ],"csl":[1,2,65280,-1,3584,4097,4096]}"#,
    );
    assert_eq!(
        ams.changing_slots(),
        [
            // 0x0001: unit 0, slot 1.
            (0, 1),
            // 0x0002: unit 0 has no slot 2, so the bytes swap to unit 2, slot 0.
            (2, 0),
            // 0xFF00: an external spool decodes to slot 0.
            (255, 0),
            // 0x1001: the physical 16 is the A2L-attached AMS Lite, reported as 6.
            (6, 1),
        ]
    );
    // Negative (-1), 0x0E00 (no unit 14) and 0x1000 (16 has no slot 0, nor unit 0 a slot 16)
    // match no tray.
}

#[test]
fn test_ams_filament_change_steps_pick_the_sub_step_row_only_for_a_multi_slot_change() {
    let base = r#"{"ams":[{"id":"0","tray":[{"id":"0"},{"id":"1"}]}],"cfs":[2],
        "cfs_m":[[3],[4]]"#;
    // Two slots changing: the row for the sub-step.
    let ams = parse_ams_status(&format!(r#"{base},"csl":[0,1]}}"#));
    assert_eq!(
        ams.filament_change_steps(1),
        [AmsFilamentStep::PullCurrFilament]
    );
    assert_eq!(ams.filament_change_steps(0), [AmsFilamentStep::CutFilament]);
    // A sub-step with no row falls back to `cfs`.
    assert_eq!(ams.filament_change_steps(5), [AmsFilamentStep::HeatNozzle]);
    // One slot changing: `cfs`, whatever `cfs_m` holds.
    let ams = parse_ams_status(&format!(r#"{base},"csl":[1]}}"#));
    assert_eq!(ams.filament_change_steps(1), [AmsFilamentStep::HeatNozzle]);
}

#[test]
fn test_ams_status_report_merge_clears_change_fields_only_with_the_unit_array() {
    let cached = || {
        parse_ams_status(
            r#"{"ams":[{"id":"0"}],"stat":1,"cfs":[3],"cfs_m":[[2]],"csl":[1],"cs":[2]}"#,
        )
    };

    // A partial push without the unit array leaves everything as it was.
    let mut c = cached();
    c.merge_from(&parse_ams_status(r#"{"tray_tar":"3"}"#));
    assert_eq!(c.cfs, Some(vec![AmsFilamentStep::CutFilament]));
    assert_eq!(c.cfs_m, Some(vec![vec![AmsFilamentStep::HeatNozzle]]));
    assert_eq!(c.csl, Some(vec![1]));
    assert_eq!(c.cs, Some(vec![2]));
    assert_eq!(c.stat, Some(1));

    // A push carrying the unit array replaces the change fields, so an omitted one is cleared,
    // while `stat` keeps its last value like any other field.
    let mut c = cached();
    c.merge_from(&parse_ams_status(r#"{"ams":[{"id":"0"}],"csl":[7]}"#));
    assert_eq!(c.cfs, None);
    assert_eq!(c.cfs_m, None);
    assert_eq!(c.csl, Some(vec![7]));
    assert_eq!(c.cs, None);
    assert_eq!(c.stat, Some(1));

    // `stat` takes a new value when sent.
    c.merge_from(&parse_ams_status(r#"{"stat":0}"#));
    assert_eq!(c.stat, Some(0));
}

#[test]
fn test_wrong_typed_ams_and_holder_values_degrade_the_field_not_the_frame() {
    let report = parse_report(
        r#"{
        "print": {
            "gcode_state": "RUNNING",
            "ams": {
                "version": "1", "cali_id": "2", "cali_stat": [1], "insert_flag": "1",
                "power_on_flag": 1, "calibrate_remain_flag": null, "cfs": "x", "tray_tar": 3, "tray_exist_bits": 15, "ams_exist_bits": "1",
                "ams": [{
                    "id": "0", "humidity": 3, "temp": 25.5, "dry_time": -1,
                    "dry_sf_reason": [1, "x", null, 2],
                    "dry_setting": {"dry_temperature": "55", "dry_duration": "x", "dry_filament": 7},
                    "zone_info": [{"zone_id": "1", "zone_slots": "nope", "dry_time": "5", "temp": "16.7"}],
                    "tray": [{
                        "id": "0", "remain": "50", "state": -1, "k": "0.02", "n": "x",
                        "tray_type": 7, "total_len": -5, "cols": "x", "ctype": 1.0,
                        "tray_color": "FF0000FF", "tag_uid": 123
                    }]
                }]
            }
        },
        "device": {
            "holder": {"step": [1, "x", null, 2.5, 3], "info2": "x", "stat": 4},
            "extruder": {"info": [{"id": 0, "filam_bak": null}]},
            "nozzle": {"info": [{"id": 0, "bind_ams": "x"}]},
            "ht_dryer": null
        }
    }"#,
    );
    let print = report.print.as_ref().unwrap();
    assert_eq!(print.gcode_state.as_deref(), Some("RUNNING"));
    let ams = print.ams.as_ref().unwrap();
    assert_eq!(ams.version, Some(1));
    assert_eq!(ams.cali_id, Some(2));
    assert_eq!(ams.cali_stat, None);
    assert_eq!(ams.insert_flag, Some(true));
    assert_eq!(ams.power_on_flag, Some(true));
    assert_eq!(ams.calibrate_remain_flag, None);
    assert_eq!(ams.cfs, None);
    // A hex bitmask sent as a bare number would read as the wrong bits, so it reads None.
    assert_eq!(ams.tray_exist_bits, None);
    assert_eq!(ams.ams_exist_bits.as_deref(), Some("1"));
    assert_eq!(ams.tray_tar.as_deref(), Some("3"));
    let unit = &ams.units()[0];
    assert_eq!(unit.humidity.as_deref(), Some("3"));
    assert_eq!(unit.temp.as_deref(), Some("25.5"));
    assert_eq!(
        unit.dry_time, None,
        "negative into u32 reads None, not a wrap"
    );
    assert_eq!(unit.dry_sf_reason, Some(vec![1, 2]));
    let dry = unit.dry_setting.as_ref().unwrap();
    assert_eq!(dry.dry_temperature, Some(55));
    assert_eq!(dry.dry_duration, None);
    assert_eq!(dry.dry_filament.as_deref(), Some("7"));
    let zone = &unit.zone_info.as_ref().unwrap()[0];
    assert_eq!(zone.zone_id, Some(1));
    assert!(zone.zone_slots.is_empty());
    assert_eq!(zone.dry_time, Some(5));
    assert_eq!(zone.temp.as_deref(), Some("16.7"));
    let tray = &unit.tray.as_ref().unwrap()[0];
    assert_eq!(tray.remain, Some(50));
    assert_eq!(tray.state, None);
    assert_eq!(tray.k, Some(0.02));
    assert_eq!(tray.n, None);
    assert_eq!(tray.tray_type.as_deref(), Some("7"));
    assert_eq!(tray.total_len, None);
    assert_eq!(tray.cols, None);
    assert_eq!(tray.ctype, Some(1));
    assert_eq!(tray.tray_color.as_deref(), Some("FF0000FF"));
    assert_eq!(tray.tag_uid, None);

    let device = report.device().unwrap();
    let holder = device.holder.as_deref().unwrap();
    assert_eq!(holder.step.as_deref(), Some(&[1, 3][..]));
    assert_eq!(holder.info2, None);
    assert_eq!(holder.stat, Some(4));
    assert!(
        device.extruder.as_ref().unwrap().info.as_ref().unwrap()[0]
            .filam_bak
            .is_empty()
    );
    assert_eq!(
        device.nozzle.as_ref().unwrap().info.as_ref().unwrap()[0].bind_ams,
        None,
        "a non-array bind_ams reads as not reported"
    );
}

#[test]
fn test_ams_tray_print_status_parses_and_round_trips() {
    let status = |json: &str| {
        serde_json::from_str::<AmsTray>(json)
            .expect("tray parses")
            .print_status
    };
    assert_eq!(status(r#"{"id":"0"}"#), None);
    assert_eq!(
        status(r#"{"id":"0","print_status":0}"#),
        Some(AmsTrayPrintStatus::Idle)
    );
    assert_eq!(
        status(r#"{"id":"0","print_status":1}"#),
        Some(AmsTrayPrintStatus::Using)
    );
    assert_eq!(
        status(r#"{"id":"0","print_status":2}"#),
        Some(AmsTrayPrintStatus::RefillBackup)
    );
    assert_eq!(
        status(r#"{"id":"0","print_status":9}"#),
        Some(AmsTrayPrintStatus::Unknown(9))
    );
    // A string integer reads; an unreadable value leaves the tray's other fields intact.
    assert_eq!(
        status(r#"{"id":"0","print_status":"1"}"#),
        Some(AmsTrayPrintStatus::Using)
    );
    let tray: AmsTray =
        serde_json::from_str(r#"{"id":"3","print_status":{"x":1},"tray_type":"PLA"}"#).unwrap();
    assert_eq!(tray.print_status, None);
    assert_eq!(tray.tray_type.as_deref(), Some("PLA"));

    let tray = AmsTray {
        print_status: Some(AmsTrayPrintStatus::Unknown(9)),
        ..Default::default()
    };
    let back: AmsTray = serde_json::from_slice(&serde_json::to_vec(&tray).unwrap()).unwrap();
    assert_eq!(back.print_status, Some(AmsTrayPrintStatus::Unknown(9)));
}

#[test]
fn test_ams_tray_print_status_applies_to_virtual_trays_and_merges() {
    // `VirtualTray` is the same type, so an external holder carries the field too.
    let holder: VirtualTray = serde_json::from_str(r#"{"id":"254","print_status":1}"#).unwrap();
    assert_eq!(holder.print_status, Some(AmsTrayPrintStatus::Using));

    // A minimal push keeps the last reported value; a new one replaces it.
    let mut cached = AmsTray {
        id: "0".into(),
        print_status: Some(AmsTrayPrintStatus::Using),
        ..Default::default()
    };
    cached.merge_from(&AmsTray {
        id: "0".into(),
        ..Default::default()
    });
    assert_eq!(cached.print_status, Some(AmsTrayPrintStatus::Using));
    cached.merge_from(&AmsTray {
        id: "0".into(),
        print_status: Some(AmsTrayPrintStatus::Idle),
        ..Default::default()
    });
    assert_eq!(cached.print_status, Some(AmsTrayPrintStatus::Idle));
}
