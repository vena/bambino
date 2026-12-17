use super::*;

#[test]
fn test_bed_temperatures_ignores_device_bed_temp() {
    // device.bed_temp is confirmed-redundant wire data that
    // decode_bed_temperatures() must never fall back to. Set it to a value that would decode
    // to a visibly different (10, 20) pair if it were consulted, and confirm the result still
    // comes from device.bed.info.temp (70, 70) instead.
    let json = r#"{
            "device": {
                "bed": { "info": { "temp": 4587590 }, "state": 2 },
                "bed_temp": 655380
            }
        }"#;
    let report = parse_report(json);
    assert_eq!(report.bed_temperatures(), temps(70, 70));
}

#[test]
fn test_bed_temperatures_new_gen_nested_in_print() {
    let json = r#"{
            "print": {
                "device": {
                    "bed": { "info": { "temp": 3932261 }, "state": 2 }
                }
            }
        }"#;
    let report = parse_report(json);
    let HeaterTemps { actual, target } = report.bed_temperatures().unwrap();
    // 3932261 = 0x3C0065 → actual = 0x65 = 101, target = 0x3C = 60
    assert_eq!(actual, 101);
    assert_eq!(target, 60);
}

#[test]
fn test_bed_temperatures_old_gen_direct() {
    let json = r#"{
            "print": {
                "bed_temper": 55.5,
                "bed_target_temper": 60.0
            }
        }"#;
    let report = parse_report(json);
    // Rounded, not truncated (#461): 55.5 reads 56.
    assert_eq!(report.bed_temperatures(), temps(56, 60));
}

#[test]
fn test_bed_temperatures_old_gen_direct_above_composite_threshold() {
    // Guards the invariant in `src/types/telemetry/CLAUDE.md`: the flat old-gen fields are a
    // rounded via `round_temp`, never `unpack_temperature`. Every other old-gen test uses values
    // <= 500, so routing these through `unpack_temperature` — e.g. while "fixing" the apparent
    // inconsistency with `chamber_temper` — would decode 600.0 as 0/0 with nothing failing.
    let json = r#"{
            "print": {
                "bed_temper": 600.0,
                "bed_target_temper": 600.0
            }
        }"#;
    let report = parse_report(json);
    assert_eq!(report.bed_temperatures(), temps(600, 600));
}

#[test]
fn test_bed_temperatures_both_present_new_gen_wins() {
    // When both top-level device.bed and print.bed_temper exist, device.bed wins
    let json = r#"{
            "device": {
                "bed": { "info": { "temp": 4587590 }, "state": 2 }
            },
            "print": {
                "bed_temper": 25.0,
                "bed_target_temper": 0.0
            }
        }"#;
    let report = parse_report(json);
    assert_eq!(report.bed_temperatures(), temps(70, 70));
}

#[test]
fn test_bed_temperatures_absent() {
    for json in [r#"{ "print": {} }"#, "{}"] {
        assert_eq!(parse_report(json).bed_temperatures(), None, "{json}");
    }
}
