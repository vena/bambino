//! `print.RefillInfo`, parsed the way BambuStudio's `DevFilaAutoRefillMgr::ParseRefillInfo` does.
//!
//! **The only capture is an empty `"RefillInfo": []`** (ha-bambulab's `MOCK-H3C.json` and
//! `MOCK-P3C.json`; see `test_refill_info_non_array_is_present_and_empty`). The populated
//! fixtures are built from the parser's shape and from the example tag in
//! `DevFilaAutoRefillMgr.h` (`GFA00_2_1_C12E1FFF_H_0.4`), so they prove the decode, not the
//! printer's behaviour.

use super::*;
use crate::types::telemetry::{RefillOrigin, RefillSlot};

/// Two chains: a PLA chain of three slots on AMS 0 and AMS 1 with a manual member, and a
/// single-slot chain on the external spool, tied to a 0.4 H-flow nozzle.
const REFILL_INFO: &str = r#"{
    "print": {
        "command": "push_status",
        "RefillInfo": [
            {
                "chain_fila": "GFA00",
                "tag": "GFA00_2_1_C12E1FFF_H_0.4",
                "color": {"col": ["C12E1FFF"], "ctype": 0},
                "nozzle": {"dia": 40, "vol": "H"},
                "spool": [
                    {"pos": 0, "ext": 0},
                    {"pos": 2, "ext": 0},
                    {"pos": 259, "ext": 1}
                ]
            },
            {
                "chain_fila": "GFB00",
                "tag": "GFB00_1_1",
                "spool": [{"pos": 65280}]
            }
        ]
    }
}"#;

fn refill_info(json: &str) -> RefillInfo {
    *parse_print(json).refill_info.expect("RefillInfo present")
}

#[test]
fn test_refill_info_parses_groups_and_slots() {
    let info = refill_info(REFILL_INFO);
    assert_eq!(info.groups.len(), 2);

    let pla = &info.groups[0];
    assert_eq!(pla.chain_fila.as_deref(), Some("GFA00"));
    assert_eq!(pla.tag.as_deref(), Some("GFA00_2_1_C12E1FFF_H_0.4"));
    let color = pla.color.as_ref().expect("color");
    assert_eq!(color.col, ["C12E1FFF"]);
    assert_eq!(color.ctype, Some(0));
    let nozzle = pla.nozzle.as_ref().expect("nozzle");
    assert_eq!(nozzle.diameter_mm(), Some(0.4));
    assert_eq!(nozzle.vol.as_deref(), Some("H"));

    assert_eq!(
        pla.slots().collect::<Vec<_>>(),
        [
            RefillSlot::new(0, 0),
            RefillSlot::new(0, 2),
            RefillSlot::new(1, 3)
        ]
    );
    assert_eq!(pla.head(), Some(RefillSlot::new(0, 0)));
    assert_eq!(
        pla.members().collect::<Vec<_>>(),
        [RefillSlot::new(0, 2), RefillSlot::new(1, 3)]
    );
    assert_eq!(pla.spool[0].origin(), Some(RefillOrigin::Auto));
    assert_eq!(pla.spool[2].origin(), Some(RefillOrigin::Manual));

    // 65280 is `255 << 8`: the main external spool, slot 0.
    let external = &info.groups[1];
    assert_eq!(external.head(), Some(RefillSlot::new(255, 0)));
    assert!(external.color.is_none() && external.nozzle.is_none());
    assert_eq!(external.spool[0].origin(), None);
}

#[test]
fn test_refill_info_lookups() {
    let info = refill_info(REFILL_INFO);
    let group = info.group_of(RefillSlot::new(1, 3)).expect("group");
    assert_eq!(group.chain_fila.as_deref(), Some("GFA00"));
    assert!(info.group_of(RefillSlot::new(2, 0)).is_none());
    assert!(info.group_by_tag("GFB00_1_1").is_some());
    assert!(info.group_by_tag("nope").is_none());
}

/// The A2L-attached AMS Lite's physical `16` reads back as the crate's `6`.
#[test]
fn test_refill_spool_normalizes_the_a2l_ams_lite() {
    let spool = RefillSpool {
        pos: Some(0x1002),
        ext: None,
    };
    assert_eq!(spool.slot(), Some(RefillSlot::new(6, 2)));
}

/// A group holding an A2L-attached AMS Lite slot is found by either spelling of its unit id.
#[test]
fn test_refill_group_lookup_takes_both_a2l_ams_lite_ids() {
    // 4096 is `16 << 8`.
    let info = refill_info(r#"{"print":{"RefillInfo":[{"spool":[{"pos":4096}]}]}}"#);
    for ams_id in [6, 16] {
        assert!(
            info.group_of(RefillSlot::new(ams_id, 0)).is_some(),
            "ams_id {ams_id}"
        );
        assert!(info.group_of(RefillSlot::new(ams_id, 1)).is_none());
    }
}

#[test]
fn test_refill_info_degrades_per_element() {
    let info = refill_info(
        r#"{"print":{"RefillInfo":[
            7,
            {"tag": 5, "chain_fila": null, "spool": "x", "color": "red", "nozzle": 5},
            {"tag": "t", "spool": [{"ext": 1}, 3, {"pos": "258"}, {"pos": 2.0}]}
        ]}}"#,
    );
    // The number is dropped; both objects are kept, their wrong-typed fields absent.
    assert_eq!(info.groups.len(), 2);
    let broken = &info.groups[0];
    assert_eq!(broken.tag.as_deref(), Some("5"));
    assert!(broken.chain_fila.is_none() && broken.color.is_none() && broken.nozzle.is_none());
    assert!(broken.spool.is_empty());
    // A spool without a `pos` stays in the list but has no slot.
    let tagged = &info.groups[1];
    assert_eq!(tagged.spool.len(), 3);
    assert_eq!(
        tagged.slots().collect::<Vec<_>>(),
        [RefillSlot::new(1, 2), RefillSlot::new(0, 2)]
    );
}

/// An empty or non-array `RefillInfo` is present and empty, which replaces the cached list.
#[test]
fn test_refill_info_non_array_is_present_and_empty() {
    assert!(
        refill_info(r#"{"print":{"RefillInfo":[]}}"#)
            .groups
            .is_empty()
    );
    assert!(
        refill_info(r#"{"print":{"RefillInfo":{}}}"#)
            .groups
            .is_empty()
    );
    assert!(
        refill_info(r#"{"print":{"RefillInfo":"x"}}"#)
            .groups
            .is_empty()
    );
    assert!(
        parse_print(r#"{"print":{"command":"push_status"}}"#)
            .refill_info
            .is_none()
    );
}

#[test]
fn test_refill_info_merge_replaces_the_list() {
    let mut cached = refill_info(REFILL_INFO);
    let incoming = refill_info(r#"{"print":{"RefillInfo":[{"tag":"only","spool":[{"pos":1}]}]}}"#);
    cached.merge_from(&incoming);
    assert_eq!(cached, incoming);
    cached.merge_from(&RefillInfo::default());
    assert!(cached.groups.is_empty());
}

#[test]
fn test_refill_info_serializes_as_the_wire_array() {
    let info = refill_info(REFILL_INFO);
    let json = serde_json::to_value(&info).unwrap();
    assert!(json.is_array());
    let again: RefillInfo = serde_json::from_value(json).unwrap();
    assert_eq!(again, info);
}
