use super::*;

/// An H3C `device` block shaped like ha-bambulab's `MOCK-H3C.json`: a directly connected
/// rack (`info2` 16355), hotends 16 and 17 holding filament, the rest empty docks.
const H3C_DEVICE: &str = r#"{
    "device": {
        "holder": {"info": 1, "info2": 16355, "job": 0, "pos": 2, "stat": 0, "step": [0]},
        "nozzle": {
            "exist": 33488896, "hc": 511, "state": 2101248, "src_id": 255, "tar_id": 255,
            "info": [
                {"id": 16, "addr_id": 0, "temp": 17, "stat": 160, "c_t": 28, "type": "HS01"},
                {"id": 18, "addr_id": 2, "temp": 18, "stat": 1, "c_t": 0, "type": "HS01"}
            ]
        },
        "extruder": {"info": [{"id": 0, "info": 1547, "temp": 17}], "state": 1}
    }
}"#;

fn h3c_device() -> DeviceTelemetry {
    *parse_report(H3C_DEVICE).device.expect("device present")
}

fn nozzle_json(json: &str) -> NozzleInfo {
    serde_json::from_str(json).expect("nozzle parses")
}

fn holder_json(json: &str) -> HolderTelemetry {
    serde_json::from_str(json).expect("holder parses")
}

#[test]
fn test_h3c_holder_parses_and_decodes() {
    let device = h3c_device();
    let holder = device.holder.as_deref().expect("holder present");
    assert_eq!(holder.stat, Some(0));
    assert_eq!(holder.info, Some(1));
    assert_eq!(holder.info2, Some(16355));
    assert_eq!(holder.job, Some(0));
    assert_eq!(holder.pos, Some(2));
    assert_eq!(holder.step.as_deref(), Some(&[0][..]));
    assert_eq!(holder.status(), RackStatus::Idle);
    assert_eq!(holder.rack_type(), Some(RackType::A));
    assert_eq!(holder.is_calibrated(), Some(true));
    assert!(holder.is_direct_connected());
}

#[test]
fn test_h3c_nozzle_fields_decode() {
    let device = h3c_device();
    let nozzles = device.nozzle.as_ref().unwrap();
    let info = nozzles.info.as_ref().unwrap();
    assert_eq!(info[0].temperatures(), temps(17, 0));
    assert_eq!(info[0].switch_count(), Some(28));
    assert_eq!(
        info[0].rack_temperature_state(),
        Some(RackHotendTempState::Idle)
    );
    assert_eq!(info[0].filament_engagement(), FilamentEngagement::Engaged);
    assert_eq!(info[1].filament_engagement(), FilamentEngagement::None);
    assert_eq!(nozzles.hc, Some(511));
    // `exist` is indexed by `id`, `hc` by `addr_id`.
    assert_eq!(nozzles.is_present(&info[0]), Some(true));
    assert!(!nozzles.is_tool_lost_in_holder(&info[0]));
    assert_eq!(nozzles.rack_reading_count(), Some(0));
    assert_eq!(nozzles.reading_index(), Some(0));
    assert_eq!(nozzles.reading_nozzle_flag(), Some(0));
    assert!(!nozzles.is_being_read(&info[0]));
    let extruder = &device.extruder.as_ref().unwrap().info.as_ref().unwrap()[0];
    assert_eq!(
        extruder.extrusion_direction(),
        Some(ExtrusionDirection::Idle)
    );
}

#[test]
fn test_rack_status_decodes_every_code_and_falls_back_to_unknown() {
    use RackStatus::*;
    let expected = [
        Idle,
        HotendCentre,
        ToolheadCentre,
        CalibrateHotendRack,
        WaitHotendHeating,
        CutMaterial,
        UnlockHotend,
        LiftHotendRack,
        PlaceHotend,
        PickHotend,
        LockHotend,
        Move,
        HotendInfoRefresh,
    ];
    for (code, status) in expected.into_iter().enumerate() {
        assert_eq!(RackStatus::from_wire(code as i32), status, "code {code}");
    }
    assert_eq!(RackStatus::from_wire(-1), Unknown);
    assert_eq!(RackStatus::from_wire(13), Unknown);
    assert_eq!(RackStatus::from_wire(i32::MIN), Unknown);
    assert_eq!(HolderTelemetry::default().status(), Unknown);
    assert_eq!(holder_json(r#"{"stat": 9}"#).status(), PickHotend);
}

#[test]
fn test_holder_rack_type_precedence_and_calibration() {
    // `info` alone marks AB; `info2` overrides it.
    let ab = holder_json(r#"{"info": 1}"#);
    assert_eq!(ab.rack_type(), Some(RackType::Ab));
    assert!(!ab.is_direct_connected());
    assert_eq!(ab.is_calibrated(), Some(true));
    assert_eq!(holder_json(r#"{"info": 0}"#).is_calibrated(), Some(false));
    assert_eq!(holder_json(r#"{"info": -1}"#).is_calibrated(), None);
    assert_eq!(HolderTelemetry::default().rack_type(), None);
    assert_eq!(HolderTelemetry::default().is_calibrated(), None);

    // Type is bits 1-4, calibration bit 0; `info2` wins over `info`.
    for (info2, rack_type, calibrated) in [
        (0, RackType::Ab, false),
        (1, RackType::Ab, true),
        (2, RackType::A, false),
        (3, RackType::A, true),
        (4, RackType::B, false),
        (6, RackType::C, false),
    ] {
        let holder = holder_json(&format!(r#"{{"info": 1, "info2": {info2}}}"#));
        assert_eq!(holder.rack_type(), Some(rack_type), "info2 {info2}");
        assert_eq!(holder.is_calibrated(), Some(calibrated), "info2 {info2}");
    }
    // A type BambuStudio does not define, and bits above the field, are not misread.
    assert_eq!(holder_json(r#"{"info2": 8}"#).rack_type(), None);
    assert_eq!(
        holder_json(r#"{"info2": 32}"#).rack_type(),
        Some(RackType::Ab)
    );
}

#[test]
fn test_rack_temperature_state_bit_boundaries() {
    use RackHotendTempState::*;
    for (stat, state) in [(0, Idle), (8, Heating), (16, Keeping), (24, Cooling)] {
        let nozzle = nozzle_json(&format!(r#"{{"id": 16, "stat": {stat}}}"#));
        assert_eq!(nozzle.rack_temperature_state(), Some(state), "stat {stat}");
    }
    // Bits 0-2 and 5+ do not leak in.
    let nozzle = nozzle_json(r#"{"id": 16, "stat": 167}"#);
    assert_eq!(nozzle.rack_temperature_state(), Some(Idle));
    assert_eq!(nozzle_json(r#"{"id": 16}"#).rack_temperature_state(), None);
}

#[test]
fn test_filament_engagement_bit_boundaries() {
    for (stat, engagement) in [
        (0, FilamentEngagement::None),
        (64, FilamentEngagement::Suspect),
        (128, FilamentEngagement::Engaged),
        (192, FilamentEngagement::None),
        (256, FilamentEngagement::None),
        // Bit 5 (inlet) and the temperature bits are not part of the field.
        (32 | 24, FilamentEngagement::None),
        (32 | 24 | 64, FilamentEngagement::Suspect),
    ] {
        let nozzle = nozzle_json(&format!(r#"{{"id": 16, "stat": {stat}}}"#));
        assert_eq!(nozzle.filament_engagement(), engagement, "stat {stat}");
    }
    assert_eq!(
        nozzle_json(r#"{"id": 16}"#).filament_engagement(),
        FilamentEngagement::None
    );
}

#[test]
fn test_engagement_is_none_for_an_absent_hotend() {
    let collection: NozzleCollection = serde_json::from_str(
        r#"{"exist": 65536, "info": [
            {"id": 16, "addr_id": 0, "stat": 128},
            {"id": 17, "addr_id": 1, "stat": 128}]}"#,
    )
    .unwrap();
    let info = collection.info.as_ref().unwrap();
    assert_eq!(
        collection.filament_engagement_of(&info[0]),
        FilamentEngagement::Engaged
    );
    assert_eq!(
        collection.filament_engagement_of(&info[1]),
        FilamentEngagement::None
    );
    // With no `exist` mask, BambuStudio's default (present) applies.
    let bare: NozzleCollection = serde_json::from_str(r#"{"info": []}"#).unwrap();
    assert_eq!(
        bare.filament_engagement_of(&info[1]),
        FilamentEngagement::Engaged
    );
}

#[test]
fn test_rack_hotend_temperature_is_always_packed() {
    // current 215, target 220.
    let nozzle = nozzle_json(r#"{"id": 16, "temp": 14418135}"#);
    assert_eq!(nozzle.temperatures(), temps(215, 220));
    // A small value is an actual reading with no target, as in the H3C capture.
    assert_eq!(
        nozzle_json(r#"{"id": 16, "temp": 17}"#).temperatures(),
        temps(17, 0)
    );
    // The 16-bit boundary: 0xFFFF actual, target 1.
    assert_eq!(
        nozzle_json(r#"{"id": 16, "temp": 131071}"#).temperatures(),
        temps(65535, 1)
    );
    assert_eq!(nozzle_json(r#"{"id": 16}"#).temperatures(), None);
    assert_eq!(nozzle_json(r#"{"id": 16}"#).switch_count(), None);
}

#[test]
fn test_tool_lost_in_holder() {
    // Hotend 16 (addr 0) and 17 (addr 1): `exist` has only id 16; `hc` has both addrs.
    let collection: NozzleCollection = serde_json::from_str(
        r#"{"exist": 65536, "hc": 3, "info": [
            {"id": 16, "addr_id": 0}, {"id": 17, "addr_id": 1}, {"id": 18, "addr_id": 2}]}"#,
    )
    .unwrap();
    let info = collection.info.as_ref().unwrap();
    assert!(!collection.is_tool_lost_in_holder(&info[0]), "present");
    assert!(
        collection.is_tool_lost_in_holder(&info[1]),
        "tool connected, hotend gone"
    );
    assert!(!collection.is_tool_lost_in_holder(&info[2]), "no hc bit");
    // Without `hc` or `exist` nothing is reported lost.
    let no_hc: NozzleCollection = serde_json::from_str(r#"{"exist": 65536, "info": []}"#).unwrap();
    assert!(!no_hc.is_tool_lost_in_holder(&info[1]));
    let no_exist: NozzleCollection = serde_json::from_str(r#"{"hc": 3, "info": []}"#).unwrap();
    assert!(!no_exist.is_tool_lost_in_holder(&info[1]));
    // An index past the word is clear, not a shift overflow.
    let high = nozzle_json(r#"{"id": 40, "addr_id": 40}"#);
    assert!(!collection.is_tool_lost_in_holder(&high));
}

#[test]
fn test_rack_reading_state_fields() {
    // count 3 (bits 4-7), index 5 (bits 8-11), target 0x11 (bits 13-20).
    let state = (3 << 4) | (5 << 8) | (0x11 << 13);
    let collection: NozzleCollection =
        serde_json::from_str(&format!(r#"{{"state": {state}}}"#)).unwrap();
    assert_eq!(collection.rack_reading_count(), Some(3));
    assert_eq!(collection.reading_index(), Some(5));
    assert_eq!(collection.reading_nozzle_flag(), Some(0x11));
    let first = nozzle_json(r#"{"id": 16, "addr_id": 1}"#);
    let second = nozzle_json(r#"{"id": 17, "addr_id": 2}"#);
    assert!(collection.is_being_read(&first), "0x10 + addr 1");
    assert!(!collection.is_being_read(&second));

    // 0xFF reads every hotend; the neighbouring bits stay out of the fields.
    let all: NozzleCollection =
        serde_json::from_str(&format!(r#"{{"state": {}}}"#, 0xFF << 13)).unwrap();
    assert_eq!(all.reading_nozzle_flag(), Some(0xFF));
    assert_eq!(all.rack_reading_count(), Some(0));
    assert!(all.is_being_read(&first) && all.is_being_read(&second));
    let above: NozzleCollection =
        serde_json::from_str(&format!(r#"{{"state": {}}}"#, 1 << 21)).unwrap();
    assert_eq!(above.reading_nozzle_flag(), Some(0));
    let bare: NozzleCollection = serde_json::from_str("{}").unwrap();
    assert_eq!(bare.reading_nozzle_flag(), None);
}

#[test]
fn test_no_read_target_reads_no_nozzle_even_without_an_addr_id() {
    // Target byte 0 means no read; a hotend with id 0 and no `addr_id` must not match it.
    let collection: NozzleCollection = serde_json::from_str(r#"{"state": 0}"#).unwrap();
    assert_eq!(collection.reading_nozzle_flag(), Some(0));
    let bare = nozzle_json(r#"{"id": 0}"#);
    assert!(!collection.is_being_read(&bare));
}

#[test]
fn test_extrusion_direction_bit_boundaries() {
    use ExtrusionDirection::*;
    let decode = |info: u32| {
        let json = format!(r#"{{"id": 0, "info": {info}}}"#);
        serde_json::from_str::<ExtruderInfo>(&json)
            .unwrap()
            .extrusion_direction()
    };
    assert_eq!(decode(0), Some(Idle));
    assert_eq!(decode(1 << 11), Some(Extruding));
    assert_eq!(decode(2 << 11), Some(Retracting));
    assert_eq!(decode(3 << 11), Some(Unknown));
    // Neighbouring bits (10 and 13) are not part of the field.
    assert_eq!(decode((1 << 10) | (1 << 13)), Some(Idle));
    assert_eq!(decode(1547), Some(Idle));
    let absent: ExtruderInfo = serde_json::from_str(r#"{"id": 0}"#).unwrap();
    assert_eq!(absent.extrusion_direction(), None);
}

#[test]
fn test_holder_merge_keeps_absent_fields() {
    let mut cached = h3c_device();
    let partial: DeviceTelemetry =
        serde_json::from_str(r#"{"holder": {"stat": 9, "job": 2}}"#).unwrap();
    cached.merge_from(&partial);
    let holder = cached.holder.as_deref().unwrap();
    assert_eq!(holder.status(), RackStatus::PickHotend);
    assert_eq!(holder.job, Some(2));
    assert_eq!(holder.info2, Some(16355), "absent keeps cache");
    assert_eq!(holder.step.as_deref(), Some(&[0][..]));
    // A push with no `holder` leaves it alone, and `hc` survives a nozzle push without it.
    cached.merge_from(&serde_json::from_str("{}").unwrap());
    assert!(cached.holder.is_some());
    cached.merge_from(&serde_json::from_str(r#"{"nozzle": {"state": 16}}"#).unwrap());
    let nozzle = cached.nozzle.as_ref().unwrap();
    assert_eq!(nozzle.hc, Some(511));
    assert_eq!(nozzle.rack_reading_count(), Some(1));
}
