use super::*;

#[test]
fn test_ctc_state_and_target() {
    let json = r#"{
            "device": {
                "ctc": {
                    "info": { "temp": 38, "target": 45 },
                    "state": 2
                }
            }
        }"#;
    let ctc = parse_report(json).device.unwrap().ctc.unwrap();
    assert_eq!(ctc.state, Some(2));
    assert_eq!(ctc.info.as_ref().unwrap().temp, Some(38));
    assert_eq!(ctc.info.as_ref().unwrap().target, Some(45));
}
