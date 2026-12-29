//! Full truth table for `supports_ams_remote_drying`, asserted against every model.
//!
//! The capability model was rewritten three times (#238, #240, #241) and the intermediate
//! shapes each left doc comments describing behavior the code no longer had. This pins the
//! resolved answer for every `(model, fun2, firmware)` combination that matters, so the
//! description and the behavior cannot drift apart again without a test failing.

use bambino::models::PrinterModel;
use bambino::quirks::QuirkContext;

/// `(model, fun2, firmware, supported?)`.
type Row = (
    PrinterModel,
    Option<&'static str>,
    Option<&'static str>,
    bool,
);

/// The `(model, fun2, firmware)` truth table for `ams_remote_drying_support`.
///
/// - With nothing reported, the model rules decide. That is the path that actually runs on
///   real hardware, since `fun2` is BambuStudio-only and P1/A1 send no capability bitfields
///   at all.
/// - A version below each gated model's threshold is the only thing that turns it off.
/// - A reported `fun2` bit 5 outranks every model rule in both directions. That includes the
///   never-supported tier, the case most worth pinning, since it is the one place a reported
///   bit could contradict a model rule.
/// - A reported bit beats firmware in both directions, so the two inputs cannot deadlock.
/// - A `fun2` string carrying no hex digits is "didn't say", not a reported zero, so the
///   model rules still decide. Distinguishing these two is what keeps an empty string from
///   silently disabling drying everywhere.
#[test]
fn test_remote_drying_truth_table() {
    let mut rows: Vec<Row> = vec![
        // Nothing reported.
        // Never: no remote-dry command path (A1), screen-only (P1), named unsupported (X1C,
        // and the X1 on the same firmware line).
        (PrinterModel::A1, None, None, false),
        (PrinterModel::A1Mini, None, None, false),
        (PrinterModel::P1P, None, None, false),
        (PrinterModel::P1S, None, None, false),
        (PrinterModel::X1C, None, None, false),
        (PrinterModel::X1, None, None, false),
        // Firmware-gated, but an unread version falls back to the model answer rather than
        // denying — "nobody asked" is not "too old".
        (PrinterModel::P2S, None, None, true),
        (PrinterModel::H2D, None, None, true),
        (PrinterModel::H2DPro, None, None, true),
        (PrinterModel::H2S, None, None, true),
        (PrinterModel::H2C, None, None, true),
        (PrinterModel::X2D, None, None, true),
        (PrinterModel::H3C, None, None, true),
        (PrinterModel::P3C, None, None, true),
        // Every published release has it.
        (PrinterModel::A2L, None, None, true),
        // No source either way.
        (PrinterModel::X1E, None, None, true),
        (PrinterModel::Unknown, None, None, true),
        // Firmware below each gated model's threshold.
        (PrinterModel::P2S, None, Some("01.01.99.99"), false),
        (PrinterModel::H2D, None, Some("01.02.99.99"), false),
        (PrinterModel::H2DPro, None, Some("01.01.99.99"), false),
        (PrinterModel::H2S, None, Some("01.01.99.99"), false),
        (PrinterModel::H2C, None, Some("01.01.99.99"), false),
        (PrinterModel::X2D, None, Some("01.00.99.99"), false),
        (PrinterModel::H3C, None, Some("01.01.02.99"), false),
        (PrinterModel::P3C, None, Some("01.00.99.99"), false),
        // The H3C capture's `fun2` has bit 5 set, which outranks an older version.
        (
            PrinterModel::H3C,
            Some("19F833B7F"),
            Some("01.01.02.99"),
            true,
        ),
        // Ungated models ignore the version entirely.
        (PrinterModel::X1E, None, Some("00.00.00.01"), true),
        (PrinterModel::A2L, None, Some("00.00.00.01"), true),
        // Never-supported models stay false on any version.
        (PrinterModel::A1, None, Some("99.99.99.99"), false),
        (PrinterModel::P1S, None, Some("99.99.99.99"), false),
        (PrinterModel::X1C, None, Some("99.99.99.99"), false),
        (PrinterModel::X1, None, Some("99.99.99.99"), false),
        // A reported bit beats firmware. Bit set, firmware far too old: allowed.
        (PrinterModel::H2S, Some("20"), Some("01.00.00.00"), true),
        // Bit clear, firmware new enough: refused.
        (PrinterModel::H2S, Some("00"), Some("99.99.99.99"), false),
        // An empty `fun2` is not a reported zero.
        (PrinterModel::H2S, Some(""), None, true),
        (PrinterModel::P1S, Some(""), None, false),
        (PrinterModel::H2S, Some("zz"), None, true),
    ];
    // A reported `fun2` bit 5 outranks every model rule. The A1 family sends no `fun2` today,
    // but a reported bit would still win there too.
    for model in [
        PrinterModel::A1,
        PrinterModel::A1Mini,
        PrinterModel::P1P,
        PrinterModel::P1S,
        PrinterModel::X1C,
        PrinterModel::X1,
        PrinterModel::X1E,
        PrinterModel::H2D,
        PrinterModel::H2DPro,
        PrinterModel::H2S,
        PrinterModel::H2C,
        PrinterModel::P2S,
        PrinterModel::X2D,
        PrinterModel::A2L,
        PrinterModel::H3C,
        PrinterModel::P3C,
    ] {
        rows.push((model, Some("20"), None, true));
        // With bit 5 clear the model must refuse.
        rows.push((model, Some("00"), None, false));
    }

    for (model, fun2, firmware, expected) in rows {
        let ctx = QuirkContext::empty()
            .with_fun2(fun2)
            .with_firmware(firmware);
        assert_eq!(
            model
                .quirks()
                .ams_remote_drying_support(&ctx)
                .is_supported(),
            expected,
            "{model:?} with fun2 {fun2:?}, firmware {firmware:?}"
        );
    }
}
