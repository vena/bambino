//! Trimmed H3C and P3C fixtures, with no serials: the H3C's from ha-bambulab's `MOCK-H3C.json`,
//! the P3C's from bambuddy's `test_p3c_ams3p.py` `FRAME`. The expected values are what
//! BambuStudio's rack path gives by hand-tracing it; none is hardware-verified.

#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};
#[cfg(not(feature = "std"))]
use alloc::vec;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde_json::{Value, json};

use super::super::{AmsMappingResult, MappingNozzles, derive_ams_mapping};
use super::*;
use crate::ams::mapping::{AmsMapping2Entry, build_ams_mapping};
use crate::ftps::project::{PlateFilament, PlateFilaments};
use crate::quirks::NozzleLayout;

const H3C_DOCKS: u8 = 9;
const P3C_DOCKS: u8 = 7;
/// `nozzle.exist` of the H3C capture: bits 16 to 24.
const H3C_EXIST: u32 = 33_488_896;

fn tray(id: u8, color: &str, remain: i32, idx: &str) -> AmsTray {
    AmsTray {
        id: id.to_string(),
        state: Some(283),
        tray_type: Some("PLA".into()),
        tray_color: Some(color.into()),
        tray_info_idx: Some(idx.into()),
        remain: Some(remain),
        ..AmsTray::default()
    }
}

/// An empty slot, as the AMS 3H reports one: a state and nothing else.
fn bare(id: u8) -> AmsTray {
    AmsTray {
        id: id.to_string(),
        state: Some(160),
        ..AmsTray::default()
    }
}

fn unit(id: &str, info: &str, trays: Vec<AmsTray>) -> AmsUnit {
    AmsUnit {
        id: id.into(),
        info: Some(info.into()),
        tray: Some(trays),
        ..AmsUnit::default()
    }
}

fn report(units: Vec<AmsUnit>) -> AmsStatusReport {
    AmsStatusReport {
        ams: Some(units),
        ..AmsStatusReport::default()
    }
}

/// The AMS 3H of the capture: slots 0 and 1 loaded, 2 to 8 empty.
fn ams_3h(first: AmsTray, second: AmsTray) -> AmsUnit {
    let mut trays = vec![first, second];
    trays.extend((2..9).map(bare));
    unit("32", "240002006", trays)
}

fn h3c_ams() -> AmsStatusReport {
    report(vec![ams_3h(
        tray(0, "000000FF", 34, "GFA00"),
        tray(1, "FFFFFFFF", 66, "GFA00"),
    )])
}

/// An AMS with the one tray the test needs, type nibble `1`.
fn sub_ams(id: &str, trays: Vec<AmsTray>) -> AmsUnit {
    unit(id, "1", trays)
}

fn external(id: u8, color: Option<&str>) -> VirtualTray {
    VirtualTray {
        id: id.to_string(),
        tray_type: Some(color.map_or(String::new(), |_| "PLA".to_string())),
        tray_color: color.map(Into::into),
        ..VirtualTray::default()
    }
}

/// The H3C's nine `vir_slot` inputs, `247..=255`, empty except where `loaded` fills one.
fn h3c_external(loaded: &[(u8, &str)]) -> Vec<VirtualTray> {
    (247..=255)
        .map(|id| {
            let color = loaded.iter().find(|(l, _)| *l == id).map(|(_, c)| *c);
            external(id, color)
        })
        .collect()
}

fn hotend(addr: u32, snow: Option<u32>, stat: u32, kind: &str) -> Value {
    let mut value = json!({
        "id": 16 + addr,
        "addr_id": addr,
        "diameter": 0.4,
        "type": kind,
        "stat": stat,
    });
    if let Some(snow) = snow {
        value["snow"] = json!(snow);
    }
    value
}

/// The nine hotends of `MOCK-H3C.json`, `bind_ams` left off (`[]` on the first).
fn h3c_hotends() -> Vec<Value> {
    const SNOW: [u32; 9] = [8192, 8193, 65023, 64767, 64511, 64255, 63999, 63488, 63487];
    const STAT: [u32; 9] = [160, 160, 1, 1, 1, 1, 1, 1, 1];
    (0..9)
        .map(|addr| {
            let kind = if addr == 7 { "HT01" } else { "HS01" };
            hotend(addr, Some(SNOW[addr as usize]), STAT[addr as usize], kind)
        })
        .collect()
}

fn collection(info: Vec<Value>, exist: Option<u32>) -> NozzleCollection {
    let mut value = json!({ "info": info });
    if let Some(exist) = exist {
        value["exist"] = json!(exist);
    }
    serde_json::from_value(value).expect("fixture parses")
}

fn h3c_nozzles() -> NozzleCollection {
    collection(h3c_hotends(), Some(H3C_EXIST))
}

fn fil(id: u32, kind: &str, color: &str) -> PlateFilament {
    PlateFilament {
        id,
        filament_type: kind.into(),
        color: color.into(),
        tray_info_idx: "GFA00".into(),
        nozzle_diameter: None,
        nozzle_volume_type: None,
        nozzle_groups: Vec::new(),
    }
}

fn sliced_for(
    mut filament: PlateFilament,
    diameter: Option<f32>,
    volume: Option<&str>,
) -> PlateFilament {
    filament.nozzle_diameter = diameter;
    filament.nozzle_volume_type = volume.map(Into::into);
    filament
}

fn plate(filaments: Vec<PlateFilament>, maps: Option<Vec<u8>>) -> PlateFilaments {
    PlateFilaments {
        plate: 1,
        filaments,
        filament_maps: maps,
        printer_model_id: None,
        dynamic_nozzle_map: false,
        nozzles: Vec::new(),
    }
}

fn run(
    filaments: Vec<PlateFilament>,
    ams: &AmsStatusReport,
    external: &[VirtualTray],
    nozzles: Option<&NozzleCollection>,
    docks: u8,
    allow_manual_feed: bool,
) -> AmsMappingResult {
    derive_ams_mapping(
        &plate(filaments, None),
        Some(ams),
        external,
        MappingNozzles::DirectRack(RackMapping {
            docks,
            nozzles,
            allow_manual_feed,
        }),
    )
}

fn h3c(filaments: Vec<PlateFilament>, ams: &AmsStatusReport) -> AmsMappingResult {
    run(
        filaments,
        ams,
        &h3c_external(&[]),
        Some(&h3c_nozzles()),
        H3C_DOCKS,
        false,
    )
}

fn sources(result: &AmsMappingResult) -> Vec<Option<MaterialSource>> {
    result.matches.iter().map(|m| m.source).collect()
}

fn h3(slot_id: u8) -> Option<MaterialSource> {
    Some(MaterialSource::Ams3H { slot_id })
}

fn p3(slot_id: u8) -> Option<MaterialSource> {
    Some(MaterialSource::Ams3P { slot_id })
}

fn entry(ams_id: u8, slot_id: u8) -> AmsMapping2Entry {
    AmsMapping2Entry { ams_id, slot_id }
}

fn flat(result: &AmsMappingResult) -> Vec<i32> {
    let allocations: Vec<_> = result
        .matches
        .iter()
        .map(|m| {
            (
                m.filament_id as usize,
                m.source.unwrap_or(MaterialSource::Unmapped),
            )
        })
        .collect();
    build_ams_mapping(&allocations)
}

fn distance(result: &AmsMappingResult, index: usize) -> f32 {
    result.matches[index].distance.expect("matched")
}

#[test]
fn test_capture_as_is() {
    let file = vec![
        fil(1, "PLA", "#000000"),
        fil(2, "PLA", "#FFFFFF"),
        fil(3, "PETG", "#FF0000"),
    ];
    let result = h3c(file, &h3c_ams());
    assert_eq!(sources(&result), [h3(0), h3(1), None]);
    assert_eq!(distance(&result, 0), 10_000.0);
    assert_eq!(distance(&result, 1), 10_000.0);
    assert_eq!(
        result.mapping2,
        [entry(32, 0), entry(32, 1), AmsMapping2Entry::UNMAPPED]
    );
}

#[test]
fn test_filaments_share_a_slot() {
    // The greedy path would have sent the second filament, the worse match, to the other slot.
    let file = vec![fil(1, "PLA", "#303030"), fil(2, "PLA", "#000000")];
    let result = h3c(file, &h3c_ams());
    assert_eq!(sources(&result), [h3(0), h3(0)]);
    let first = distance(&result, 0);
    assert!(
        (10_000.0 + 15.0..10_000.0 + 25.0).contains(&first),
        "{first}"
    );
}

#[test]
fn test_filament_maps_are_ignored() {
    let file = plate(
        vec![fil(1, "PLA", "#000000"), fil(2, "PLA", "#FFFFFF")],
        Some(vec![1, 2]),
    );
    let nozzles = h3c_nozzles();
    let result = derive_ams_mapping(
        &file,
        Some(&h3c_ams()),
        &h3c_external(&[]),
        MappingNozzles::DirectRack(RackMapping {
            docks: H3C_DOCKS,
            nozzles: Some(&nozzles),
            allow_manual_feed: false,
        }),
    );
    assert_eq!(sources(&result), [h3(0), h3(1)]);
}

#[test]
fn test_remain_breaks_a_tie() {
    let file = vec![fil(1, "PLA", "#000000")];
    let both_black = |first, second| {
        report(vec![ams_3h(
            tray(0, "000000FF", first, "GFA00"),
            tray(1, "000000FF", second, "GFA00"),
        )])
    };
    assert_eq!(sources(&h3c(file.clone(), &both_black(34, 66))), [h3(0)]);
    assert_eq!(sources(&h3c(file, &both_black(66, 34))), [h3(1)]);
}

/// Rack A with a TPU285 hotend at address 7, whose slot 7 holds red and input 248 blue.
fn tpu_fixture(snow: Option<u32>, kind: &str) -> (AmsStatusReport, NozzleCollection) {
    let mut trays = vec![
        bare(0),
        bare(1),
        bare(2),
        bare(3),
        bare(4),
        bare(5),
        bare(6),
    ];
    trays.push(tray(7, "FF0000FF", 50, "GFA00"));
    trays.push(bare(8));
    let ams = report(vec![unit("32", "240002006", trays)]);
    let mut info = h3c_hotends();
    info[7] = hotend(7, snow, 1, kind);
    (ams, collection(info, Some(H3C_EXIST)))
}

#[test]
fn test_tpu285_hotend_on_rack_a_skips_the_rack_ams() {
    let blue = h3c_external(&[(248, "0000FFFF")]);
    let file = vec![fil(1, "PLA", "#FF0000")];
    // `snow` names input 248, then no `snow` at all: step 2 is skipped and step 3 finds 248.
    for snow in [Some(63_488), Some(65_535)] {
        let (ams, nozzles) = tpu_fixture(snow, "HT01");
        let refused = run(file.clone(), &ams, &blue, Some(&nozzles), H3C_DOCKS, false);
        assert_eq!(sources(&refused), [None], "{snow:?}");
        let manual = run(file.clone(), &ams, &blue, Some(&nozzles), H3C_DOCKS, true);
        assert_eq!(
            sources(&manual),
            [Some(MaterialSource::ExternalInput { ams_id: 248 })],
            "{snow:?}"
        );
    }
    // Control: a standard hotend with no `snow` reaches its rack AMS slot.
    let (ams, nozzles) = tpu_fixture(None, "HS01");
    let result = run(file, &ams, &blue, Some(&nozzles), H3C_DOCKS, false);
    assert_eq!(sources(&result), [h3(7)]);
}

/// Unit 0, an AMS, bound to `bound_addrs`, holding one tray in slot 0.
fn sub_ams_fixture(
    unit_tray: AmsTray,
    bound_addrs: &[usize],
) -> (AmsStatusReport, NozzleCollection) {
    let mut ams = h3c_ams();
    let mut units = ams.ams.take().unwrap();
    units.push(sub_ams("0", vec![unit_tray]));
    ams.ams = Some(units);
    let mut info = h3c_hotends();
    for &addr in bound_addrs {
        info[addr]["bind_ams"] = json!([0]);
    }
    (ams, collection(info, Some(H3C_EXIST)))
}

fn standard(ams_id: u8, slot_id: u8) -> Option<MaterialSource> {
    Some(MaterialSource::StandardAms { ams_id, slot_id })
}

#[test]
fn test_a_slot_outside_a_sub_ams_wins_a_tie() {
    let file = |color| vec![fil(1, "PLA", color)];
    let (ams, nozzles) = sub_ams_fixture(tray(0, "000000FF", 50, "GFA00"), &[2]);
    let pick = |color, ams: &AmsStatusReport, nozzles: &NozzleCollection| {
        sources(&run(
            file(color),
            ams,
            &h3c_external(&[]),
            Some(nozzles),
            H3C_DOCKS,
            false,
        ))
    };
    assert_eq!(pick("#000000", &ams, &nozzles), [h3(0)]);
    // A sub-AMS tray that is a closer match still wins.
    let (ams, nozzles) = sub_ams_fixture(tray(0, "101010FF", 50, "GFA00"), &[2]);
    assert_eq!(pick("#000000", &ams, &nozzles), [h3(0)]);
    assert_eq!(pick("#101010", &ams, &nozzles), [standard(0, 0)]);
}

#[test]
fn test_filament_in_a_rack_hotend_blocks_other_slots() {
    // Hotend 0 holds filament from the AMS 3H, which cannot take it back, so the sub-AMS slot
    // behind it needs a manual step.
    let (ams, nozzles) = sub_ams_fixture(tray(0, "FF0000FF", 50, "GFA00"), &[0]);
    let file = vec![fil(1, "PLA", "#FF0000")];
    let result = run(
        file.clone(),
        &ams,
        &h3c_external(&[]),
        Some(&nozzles),
        H3C_DOCKS,
        false,
    );
    assert_eq!(sources(&result), [h3(1)]);
    // White (about 114.5) is closer to red than black (about 117.3).
    let d = distance(&result, 0) - 10_000.0;
    assert!((114.0..115.0).contains(&d), "{d}");
    let manual = run(
        file.clone(),
        &ams,
        &h3c_external(&[]),
        Some(&nozzles),
        H3C_DOCKS,
        true,
    );
    assert_eq!(sources(&manual), [standard(0, 0)]);
    // Binding a second hotend to the same unit changes nothing: the first one to reach a slot
    // decides it.
    let (ams, nozzles) = sub_ams_fixture(tray(0, "FF0000FF", 50, "GFA00"), &[0, 2]);
    let again = run(
        file,
        &ams,
        &h3c_external(&[]),
        Some(&nozzles),
        H3C_DOCKS,
        false,
    );
    assert_eq!(sources(&again), [h3(1)]);
}

#[test]
fn test_snow_falls_through_when_its_unit_is_bound_without_filament() {
    // `snow` names (0, 1), unit 0 is in `bind_ams` and nothing is at the inlet: the rack AMS slot
    // binds instead. Unit 0's own trays are not ready, so only that slot is a candidate.
    let mut ams = h3c_ams();
    let mut units = ams.ams.take().unwrap();
    units.push(sub_ams("0", vec![bare(1)]));
    ams.ams = Some(units);
    let mut info = h3c_hotends();
    info[0] = hotend(0, Some(1), 1, "HS01");
    info[0]["bind_ams"] = json!([0]);
    let nozzles = collection(info, Some(H3C_EXIST));
    let result = h3c_with(vec![fil(1, "PLA", "#000000")], &ams, &nozzles);
    assert_eq!(sources(&result), [h3(0)]);
}

fn h3c_with(
    filaments: Vec<PlateFilament>,
    ams: &AmsStatusReport,
    nozzles: &NozzleCollection,
) -> AmsMappingResult {
    run(
        filaments,
        ams,
        &h3c_external(&[]),
        Some(nozzles),
        H3C_DOCKS,
        false,
    )
}

#[test]
fn test_binding_the_rack_unit_adds_nothing() {
    let mut info = h3c_hotends();
    info[0]["bind_ams"] = json!([32]);
    let nozzles = collection(info, Some(H3C_EXIST));
    let ams = h3c_ams();
    let file = vec![fil(1, "PLA", "#000000"), fil(2, "PLA", "#FFFFFF")];
    let result = h3c_with(file, &ams, &nozzles);
    assert_eq!(sources(&result), [h3(0), h3(1)]);
}

#[test]
fn test_nozzle_diameter_and_flow_must_match() {
    let black = |diameter, volume| vec![sliced_for(fil(1, "PLA", "#000000"), diameter, volume)];
    let ams = h3c_ams();
    // Hotend 0 is a 0.6.
    let mut info = h3c_hotends();
    info[0]["diameter"] = json!(0.6);
    let wide = collection(info, Some(H3C_EXIST));
    assert_eq!(
        sources(&h3c_with(black(Some(0.4), None), &ams, &wide)),
        [h3(1)]
    );
    assert_eq!(sources(&h3c_with(black(None, None), &ams, &wide)), [h3(0)]);
    assert_eq!(
        sources(&h3c_with(black(Some(0.6), None), &ams, &wide)),
        [h3(0)]
    );
    // Every hotend is a standard flow.
    let nozzles = h3c_nozzles();
    for (volume, expected) in [
        (Some("High Flow"), None),
        (Some("Hybrid"), h3(0)),
        (Some(""), h3(0)),
        (None, h3(0)),
        (Some("Standard"), h3(0)),
        // An unknown string is a flow of its own, which no standard hotend has.
        (Some("odd"), None),
    ] {
        let result = h3c_with(black(Some(0.4), volume), &ams, &nozzles);
        assert_eq!(sources(&result), [expected], "{volume:?}");
    }
}

#[test]
fn test_an_unknown_volume_type_matches_a_hotend_with_no_flow() {
    // `N/A` is a hotend with no flow, and an unknown volume type has none either.
    let mut info = h3c_hotends();
    info[0]["type"] = json!("N/A");
    let nozzles = collection(info, Some(H3C_EXIST));
    let file = vec![sliced_for(fil(1, "PLA", "#000000"), Some(0.4), Some("odd"))];
    let result = h3c_with(file, &h3c_ams(), &nozzles);
    assert_eq!(sources(&result), [h3(0)]);
}

#[test]
fn test_no_nozzle_telemetry_leaves_everything_unmatched() {
    let file = vec![fil(1, "PLA", "#000000")];
    let result = run(file, &h3c_ams(), &h3c_external(&[]), None, H3C_DOCKS, false);
    assert_eq!(sources(&result), [None]);
}

#[test]
fn test_a_hotend_whose_exist_bit_is_clear_reaches_nothing() {
    let nozzles = collection(h3c_hotends(), Some(H3C_EXIST & !(1 << 16)));
    let file = vec![fil(1, "PLA", "#000000")];
    let result = h3c_with(file, &h3c_ams(), &nozzles);
    assert_eq!(sources(&result), [h3(1)]);
}

#[test]
fn test_a_picked_up_hotend_is_found_by_its_address() {
    // Hotend 0 is in the carriage: it reports `id: 0` and keeps `addr_id` 0.
    let mut info = h3c_hotends();
    info[0]["id"] = json!(0);
    let nozzles = collection(info, None);
    let file = vec![fil(1, "PLA", "#000000")];
    assert_eq!(sources(&h3c_with(file, &h3c_ams(), &nozzles)), [h3(0)]);
}

/// The P3C's AMS 3P of the capture: trays 0 to 4 loaded, 5 and 6 not.
fn p3c_ams(colors: [&str; 5]) -> AmsStatusReport {
    let mut trays: Vec<AmsTray> = colors
        .iter()
        .enumerate()
        .map(|(slot, color)| tray(slot as u8, color, 93, "GFA00"))
        .collect();
    trays.extend([5, 6].map(|id| AmsTray {
        id: id.to_string(),
        state: Some(27),
        tray_type: Some(String::new()),
        ..AmsTray::default()
    }));
    report(vec![unit("33", "140001007", trays)])
}

const P3C_COLORS: [&str; 5] = ["00AE42FF", "5E43B7FF", "F4EE2AFF", "FFFFFFFF", "BB3D43FF"];

fn p3c_nozzles() -> NozzleCollection {
    let mut info: Vec<Value> = (0..4)
        .map(|addr| hotend(addr, Some(65_535), 1, "HS01"))
        .collect();
    // The mounted hotend: `id` 0, address 4, holding the filament of slot 4.
    let mut mounted = hotend(4, Some(8452), 160, "HS01");
    mounted["id"] = json!(0);
    info.push(mounted);
    collection(info, None)
}

fn p3c(
    filaments: Vec<PlateFilament>,
    ams: &AmsStatusReport,
    allow_manual_feed: bool,
) -> AmsMappingResult {
    let external: Vec<VirtualTray> = (249..=255).map(|id| external(id, None)).collect();
    run(
        filaments,
        ams,
        &external,
        Some(&p3c_nozzles()),
        P3C_DOCKS,
        allow_manual_feed,
    )
}

#[test]
fn test_p3c_only_the_mounted_slot_feeds_itself() {
    let file = vec![
        fil(1, "PLA", "#00AE42"),
        fil(2, "PLA", "#BB3D43"),
        fil(3, "PETG", "#FF0000"),
    ];
    let result = p3c(file, &p3c_ams(P3C_COLORS), false);
    assert_eq!(sources(&result), [p3(4), p3(4), None]);
    assert_eq!(distance(&result, 1), 10_000.0);
    assert_eq!(flat(&result), [41, 41, -1]);
}

#[test]
fn test_p3c_manual_feed_admits_the_other_slots() {
    let file = vec![fil(1, "PLA", "#00AE42"), fil(2, "PLA", "#BB3D43")];
    let result = p3c(file, &p3c_ams(P3C_COLORS), true);
    assert_eq!(sources(&result), [p3(0), p3(4)]);
    assert_eq!(distance(&result, 0), 10_000.0);
}

#[test]
fn test_p3c_a_slot_that_feeds_itself_wins_a_tie() {
    let colors = ["00AE42FF", "BB3D43FF", "F4EE2AFF", "FFFFFFFF", "BB3D43FF"];
    let result = p3c(vec![fil(1, "PLA", "#BB3D43")], &p3c_ams(colors), true);
    assert_eq!(sources(&result), [p3(4)]);
}

#[test]
fn test_mapping_nozzles_for_model() {
    let nozzles = h3c_nozzles();
    let rack = |docks| NozzleLayout::Rack {
        docks,
        fixed_hotend: false,
    };
    assert!(matches!(
        MappingNozzles::for_model(rack(9), Some(&nozzles), None),
        MappingNozzles::DirectRack(RackMapping {
            docks: 9,
            nozzles: Some(_),
            allow_manual_feed: false,
        })
    ));
    assert!(matches!(
        MappingNozzles::for_model(rack(7), None, None),
        MappingNozzles::DirectRack(RackMapping { docks: 7, .. })
    ));
    // The H2C's rack has a fixed hotend and maps as a dual-nozzle printer.
    let h2c = NozzleLayout::Rack {
        docks: 6,
        fixed_hotend: true,
    };
    assert!(matches!(
        MappingNozzles::for_model(h2c, None, Some(true)),
        MappingNozzles::Dual {
            filament_switch: Some(true)
        }
    ));
    assert!(matches!(
        MappingNozzles::for_model(NozzleLayout::Dual, None, None),
        MappingNozzles::Dual {
            filament_switch: None
        }
    ));
    assert!(matches!(
        MappingNozzles::for_model(NozzleLayout::Single, None, Some(false)),
        MappingNozzles::Single
    ));
}
