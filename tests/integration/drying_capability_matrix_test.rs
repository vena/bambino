//! Full truth table for `supports_ams_remote_drying`, asserted against every model.
//!
//! The capability model was rewritten three times (#238, #240, #241) and the intermediate
//! shapes each left doc comments describing behavior the code no longer had. This pins the
//! resolved answer for every `(model, fun2, firmware)` combination that matters, so the
//! description and the behavior cannot drift apart again without a test failing.

use bambino::models::PrinterModel;
use bambino::quirks::QuirkContext;

/// Every model, with nothing reported — the path that actually runs on real hardware, since
/// `fun2` is BambuStudio-only and P1/A1 send no capability bitfields at all.
#[test]
fn test_nothing_reported() {
    let ctx = QuirkContext::empty();
    let cases = [
        // Never: no remote-dry command path (A1), screen-only (P1), named unsupported (X1C, and
        // the X1 on the same firmware line).
        (PrinterModel::A1, false),
        (PrinterModel::A1Mini, false),
        (PrinterModel::P1P, false),
        (PrinterModel::P1S, false),
        (PrinterModel::X1C, false),
        (PrinterModel::X1, false),
        // Firmware-gated, but an unread version falls back to the model answer rather than
        // denying — "nobody asked" is not "too old".
        (PrinterModel::P2S, true),
        (PrinterModel::H2D, true),
        (PrinterModel::H2DPro, true),
        (PrinterModel::H2S, true),
        (PrinterModel::H2C, true),
        (PrinterModel::X2D, true),
        // Every published release has it.
        (PrinterModel::A2L, true),
        // `DryRule::Unstated`: no vendor source states the release, so an unread version assumes it.
        (PrinterModel::H3C, true),
        (PrinterModel::P3C, true),
        // No source either way.
        (PrinterModel::X1E, true),
        (PrinterModel::Unknown, true),
    ];
    for (model, expected) in cases {
        assert_eq!(
            model
                .quirks()
                .ams_remote_drying_support(&ctx)
                .is_supported(),
            expected,
            "{model:?} with nothing reported"
        );
    }
}

/// A version below each gated model's threshold is the only thing that turns it off.
#[test]
fn test_firmware_below_threshold_denies_only_gated_models() {
    let cases = [
        (PrinterModel::P2S, "01.01.99.99", false),
        (PrinterModel::H2D, "01.02.99.99", false),
        (PrinterModel::H2DPro, "01.01.99.99", false),
        (PrinterModel::H2S, "01.01.99.99", false),
        (PrinterModel::H2C, "01.01.99.99", false),
        (PrinterModel::X2D, "01.00.99.99", false),
        // Ungated models ignore the version entirely.
        (PrinterModel::X1E, "00.00.00.01", true),
        (PrinterModel::A2L, "00.00.00.01", true),
        // Never-supported models stay false on any version.
        (PrinterModel::A1, "99.99.99.99", false),
        (PrinterModel::P1S, "99.99.99.99", false),
        (PrinterModel::X1C, "99.99.99.99", false),
        (PrinterModel::X1, "99.99.99.99", false),
    ];
    for (model, firmware, expected) in cases {
        let ctx = QuirkContext::empty().with_firmware(Some(firmware));
        assert_eq!(
            model
                .quirks()
                .ams_remote_drying_support(&ctx)
                .is_supported(),
            expected,
            "{model:?} at firmware {firmware}"
        );
    }
}

/// Each gated model allows exactly at its documented minimum.
#[test]
fn test_firmware_at_threshold_allows() {
    for (model, min) in [
        (PrinterModel::P2S, "01.02.00.00"),
        (PrinterModel::H2D, "01.03.00.00"),
        (PrinterModel::H2DPro, "01.02.00.00"),
        (PrinterModel::H2S, "01.02.00.00"),
        (PrinterModel::H2C, "01.02.00.00"),
        (PrinterModel::X2D, "01.01.00.00"),
    ] {
        let ctx = QuirkContext::empty().with_firmware(Some(min));
        assert!(
            model
                .quirks()
                .ams_remote_drying_support(&ctx)
                .is_supported(),
            "{model:?} at its minimum {min}"
        );
    }
}

/// A reported `fun2` bit 5 outranks every model rule in both directions — including the
/// never-supported tier, which is the case most worth pinning since it is the one place a
/// reported bit could contradict a model rule.
#[test]
fn test_reported_bit_outranks_every_model_rule() {
    let set = QuirkContext::empty().with_fun2(Some("20"));
    let clear = QuirkContext::empty().with_fun2(Some("00"));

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
        // The A1 family sends no `fun2` today, but a reported bit would still win there too.
        assert!(
            model
                .quirks()
                .ams_remote_drying_support(&set)
                .is_supported(),
            "{model:?} with fun2 bit 5 set"
        );
        assert!(
            !model
                .quirks()
                .ams_remote_drying_support(&clear)
                .is_supported(),
            "{model:?} with fun2 bit 5 clear must refuse"
        );
    }
}

/// A reported bit beats firmware in both directions, so the two inputs cannot deadlock.
#[test]
fn test_reported_bit_beats_firmware() {
    let h2s = PrinterModel::H2S.quirks();

    // Bit set, firmware far too old: allowed.
    let old_but_reported = QuirkContext::empty()
        .with_fun2(Some("20"))
        .with_firmware(Some("01.00.00.00"));
    assert!(
        h2s.ams_remote_drying_support(&old_but_reported)
            .is_supported()
    );

    // Bit clear, firmware new enough: refused.
    let new_but_denied = QuirkContext::empty()
        .with_fun2(Some("00"))
        .with_firmware(Some("99.99.99.99"));
    assert!(
        !h2s.ams_remote_drying_support(&new_but_denied)
            .is_supported()
    );
}

/// A `fun2` string carrying no hex digits is "didn't say", not a reported zero, so the model
/// rules still decide. Distinguishing these two is what keeps an empty string from silently
/// disabling drying everywhere.
#[test]
fn test_empty_fun2_is_not_a_reported_zero() {
    let empty = QuirkContext::empty().with_fun2(Some(""));
    assert!(
        PrinterModel::H2S
            .quirks()
            .ams_remote_drying_support(&empty)
            .is_supported()
    );
    assert!(
        !PrinterModel::P1S
            .quirks()
            .ams_remote_drying_support(&empty)
            .is_supported()
    );

    let junk = QuirkContext::empty().with_fun2(Some("zz"));
    assert!(
        PrinterModel::H2S
            .quirks()
            .ams_remote_drying_support(&junk)
            .is_supported()
    );
}
