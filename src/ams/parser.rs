//! # AMS Telemetry & Bitmask Parser
//!
//! Implements low-level bitwise operations and sanitization logic for parsing
//! Bambu Lab AMS telemetry reports [REF-AMS-DECODE]. This includes checking spool
//! presence via hex bitmasks, managing power-down state anomalies, cleansing stale
//! tray data, and calculating global indexes.

#[cfg(test)]
use super::ids::AMS_LITE_ON_A2L_PHYSICAL_ID;
use super::ids::{
    AMS_3H_SLOTS, AMS_3H_TRAY_BASE, AMS_3P_SLOTS, AMS_3P_TRAY_BASE, AMS_EXTERNAL_SPOOL_DEPUTY_ID,
    AMS_EXTERNAL_SPOOL_MAIN_ID, AMS_HT_ID_MIN, AMS_LITE_ON_A2L_NORMALIZED_ID, AMS_SLOTS_PER_UNIT,
    is_ams_3h_id, is_ams_3p_id, is_ams_ht_id, is_external_spool_id, is_standard_id,
    normalize_ams_unit_id,
};
use crate::types::AmsTray;
use crate::types::telemetry::ams::AMS_TRAY_STATE_EMPTY;
#[cfg(not(feature = "std"))]
use alloc::{format, string::String};

/// Evaluates if a physical spool is present in a specific standard AMS slot.
///
/// Standard AMS units contain up to 4 slots. The physical presence is tracked via
/// a hexadecimal bitmask string (`tray_exist_bits`).
///
/// **The mask is applied unconditionally [REF-AMS-DECODE]:** a `tray_exist_bits` of `0`
/// means every slot is empty, whatever `power_on_flag` says. BambuStudio does the same and
/// reads `power_on_flag` only as the user's "read RFID on startup" option, so a shutdown
/// packet with a zero mask is not special-cased here.
///
/// **AMS-HT units (IDs 128-135) do participate in `tray_exist_bits`, at a fixed offset**
/// — BambuStudio's `DevAms::GetTrayId` (`DevFilaSystem.cpp`, `GetTrayId`'s N3S
/// branch) computes the bit index as `16 + (ams_id - 128) + slot_id`, confirmed independently
/// in OrcaSlicer with an equivalent formula. This reopens and reverses the earlier "AMS-HT
/// doesn't participate" conclusion, which was based on an incomplete read of BambuStudio's
/// source.
#[must_use]
pub fn evaluate_spool_presence(tray_exist_bits: &str, ams_id: u8, tray_id: u8) -> Option<bool> {
    // 64 bits, not 32: the AMS 3H's slots 4..=8 are bits 32..=36.
    let parsed_mask = crate::types::telemetry::bits::hex_u64(tray_exist_bits)?;

    let bit = tray_exist_bit_index(ams_id, tray_id)?;
    Some(((parsed_mask >> bit) & 1) == 1)
}

/// The `tray_exist_bits` bit index for slot `tray_id` of unit `ams_id`, or `None` if that
/// address has no bit.
///
/// Standard units (0-3) and the A2L-attached AMS Lite's normalized id 6 use
/// `ams_id * 4 + tray_id`. AMS-HT units (128-135) sit right after the standard block, at
/// `16 + (ams_id - 128)`; they are single-slot and consecutive ids occupy consecutive bits, so
/// any `tray_id` but 0 would alias onto a neighbouring unit's bit and is rejected. The AMS 3H
/// (unit 32) takes `28 + tray_id` for `tray_id` `0..=8`, so its top five slots sit above bit 31,
/// and the AMS 3P (unit 33) takes `37 + tray_id` for `tray_id` `0..=6`. Every index is below 64.
/// Accepts exactly the addresses [`resolve_global_tray_id`] accepts, minus the external spools.
///
/// BambuStudio keys the AMS 3H's `28 + slot` on the unit *type* (`DevAms::GetTrayId`,
/// `DevAmsTray::get_tray_flag_bit`); this takes only the id, so it keys on 32. The AMS 3P's
/// `37 + slot` is the same function's `ZMULTI_B` branch, keyed here on 33.
fn tray_exist_bit_index(ams_id: u8, tray_id: u8) -> Option<u32> {
    if is_ams_ht_id(ams_id) {
        return (tray_id == 0).then(|| 16 + u32::from(ams_id - AMS_HT_ID_MIN));
    }
    if is_ams_3h_id(ams_id) {
        return (tray_id < AMS_3H_SLOTS).then(|| u32::from(AMS_3H_TRAY_BASE) + u32::from(tray_id));
    }
    if is_ams_3p_id(ams_id) {
        return (tray_id < AMS_3P_SLOTS).then(|| u32::from(AMS_3P_TRAY_BASE) + u32::from(tray_id));
    }
    if (is_standard_id(ams_id) || ams_id == AMS_LITE_ON_A2L_NORMALIZED_ID)
        && tray_id < AMS_SLOTS_PER_UNIT
    {
        return Some(u32::from(ams_id) * u32::from(AMS_SLOTS_PER_UNIT) + u32::from(tray_id));
    }
    None
}

/// Explicitly sanitizes and nullifies telemetry fields when a physical slot becomes empty.
///
/// **Incremental Telemetry Update Slot Cleansing Rules [REF-AMS-DECODE]:**
/// To save network bandwidth, the printer's incremental telemetry pushes omit configuration
/// parameters (like `tray_type` or `tray_color`) when a spool is extracted. Without active
/// cleanup on the client side, standard parsers would preserve the material properties of the
/// previously loaded spool indefinitely.
///
/// This routine inspects the tray's state — 9 (`AMS_TRAY_STATE_EMPTY`) meaning Empty/Absent and
/// 10 (`AMS_TRAY_STATE_SPOOL_NOT_FED`) meaning a spool is physically present but not yet fed to
/// the extruder, both treated as absent-equivalent for stale-data cleansing (verified
/// against pybambu/Bambuddy — see `AMS_TRAY_STATE_SPOOL_NOT_FED`'s doc comment) — and clears all
/// stale config keys if either applies. Treats an explicit empty `tray_type` string as a
/// clearing signal too — but an *absent* `tray_type` (the common incremental-update case,
/// e.g. a `state: 11` update that simply doesn't repeat `tray_type`) is not, by itself, a
/// clearing signal. Confirmed against `reference/05_materials_ams.md`'s
/// Bambuddy cross-check (`on_ams_change`'s `loaded = cur_state == 11 or (cur_state not in
/// (9, 10) and cur_type.strip())`): state 11 is unconditionally treated as loaded regardless
/// of whether `tray_type` was repeated in that update, so clearing on absence alone would
/// wipe a currently-printing tray's material data.
///
/// `ams_id` gates the state heuristic: on AMS-HT units (`ams_id` 128-135), a partial
/// power-on frame reports its *loaded* tray as state 9 — the opposite of its meaning on a
/// standard 4-slot AMS — and its state field is firmware-variant, so neither state 9 nor
/// state 10 is treated as a clearing signal for HT units. Independently corroborated by
/// Bambuddy's incremental-merge handler, which skips the same heuristic for `ams_id >= 128`
/// after a live H2D Pro wiped an HT spool on every power-on (their issue #2594); the
/// exception is recorded in `reference/05_materials_ams.md`, which also explains why
/// `AMS_TRAY_STATE_POWER_OFF` (0) is deliberately *not* gated the same way.
///
/// A tray whose update carries **no `state` field at all** is treated as absent only when it
/// also carries no filament metadata. Some firmware reports a fully populated tray without a
/// `state` key, and an omitted field is not a report of emptiness — see the inline note on the
/// `has_filament_metadata` check below.
pub fn clean_stale_tray_data(tray: &mut AmsTray, ams_id: u8) {
    if !tray.is_loaded(ams_id) {
        // Whole-struct reset rather than a hand-maintained list of per-field clears: the
        // enumeration this replaces silently missed `remain_g` and `filament_setting_id`, so an
        // emptied slot kept reporting the removed spool's gram weight via
        // `remaining_weight_grams()`. Constructing from `Default` makes a future `AmsTray` field
        // cleared by construction instead of depending on someone remembering to add a line.
        // `id` identifies the physical slot and must survive; `state` is standardized to 9
        // (`AMS_TRAY_STATE_EMPTY`) when the update carried no state at all.
        let id = core::mem::take(&mut tray.id);
        let state = tray.state.or(Some(AMS_TRAY_STATE_EMPTY));
        *tray = AmsTray {
            id,
            state,
            // Empty is `-1` (firmware's "no spool" sentinel), not `None` ("not reported").
            remain: Some(-1),
            ..Default::default()
        };
    }
}

/// Computes the unique global channel identifier for a given expansion unit and local tray.
///
/// Returns `None` if `ams_id` falls outside all valid ranges (standard 0–3, the
/// A2L-attached AMS Lite's normalized 6, the AMS 3H's 32, the AMS 3P's 33, AMS-HT 128–135,
/// external 254–255) or if `tray_id` is past the unit's slots (`>= 4` on a four-slot path, `>= 9`
/// on the AMS 3H, `>= 7` on the AMS 3P).
///
/// The physical mapping aligns as:
/// * **Standard AMS Slots**: Sized in blocks of 4 per expansion unit: `(ams_id * 4) + tray_id`.
/// * **AMS Lite on an A2L**: the normalized id 6 through the same formula, giving global ids
///   24–27. Its raw wire id 16 is rejected here — run it through [`normalize_ams_unit_id`]
///   first (`.claude/rules/ams-lite-on-a2l-unit-id.md`).
/// * **AMS 3H** (unit 32): nine slots, global ids `28 + tray_id`, i.e. 28–36. BambuStudio keys
///   this on the unit type; this keys on the id.
/// * **AMS 3P** (unit 33): seven slots, global ids `37 + tray_id`, i.e. 37–43 (BambuStudio's
///   `ZMULTI_B` branch of `DevAms::GetTrayId`).
/// * **AMS-HT Units**: Single-slot systems where the channel ID equals the bus `ams_id` directly.
/// * **Virtual Spools**: Channels mapped to the external spool holder (ID 254 or 255).
///
/// AMS-HT is single-slot, so its only valid `tray_id` is `0`; a non-zero one is rejected
/// rather than silently ignored. Without that check this function and its sibling
/// [`evaluate_spool_presence`] disagreed on the same `(ams_id, tray_id)` pair — an
/// AMS-HT id paired with a bad `tray_id` (from a mis-decoded `tray_now`, say) got a
/// silently-accepted `Some(ams_id)` here but `None` there, masking the caller bug the
/// sibling catches. [`normalize_ams_unit_id`]'s doc comment requires the two to agree.
#[must_use]
pub fn resolve_global_tray_id(ams_id: u8, tray_id: u8) -> Option<u8> {
    if is_ams_ht_id(ams_id) {
        if tray_id == 0 { Some(ams_id) } else { None }
    } else if is_external_spool_id(ams_id) {
        Some(ams_id)
    } else if is_ams_3h_id(ams_id) {
        (tray_id < AMS_3H_SLOTS).then(|| AMS_3H_TRAY_BASE + tray_id)
    } else if is_ams_3p_id(ams_id) {
        (tray_id < AMS_3P_SLOTS).then(|| AMS_3P_TRAY_BASE + tray_id)
    } else if (is_standard_id(ams_id) || ams_id == AMS_LITE_ON_A2L_NORMALIZED_ID)
        && tray_id < AMS_SLOTS_PER_UNIT
    {
        Some(ams_id * AMS_SLOTS_PER_UNIT + tray_id)
    } else {
        None
    }
}

/// Resolves a global tray id as [`resolve_global_tray_id`] does, but accepts the external inputs `quirks` reports.
///
/// On a rack with no fixed hotend, `247..=253` (H3C) or `249..=253` (P3C) are external inputs
/// too, and resolve to the id itself as `254`/`255` do. Every other address resolves exactly as in
/// the model-free function.
#[must_use]
pub fn resolve_global_tray_id_for(
    quirks: &crate::quirks::ModelQuirks,
    ams_id: u8,
    tray_id: u8,
) -> Option<u8> {
    if quirks.is_external_spool_id(ams_id) {
        Some(ams_id)
    } else {
        resolve_global_tray_id(ams_id, tray_id)
    }
}

/// BambuStudio's short label for a slot or external spool, such as `"A1"`, `"HT-A"` or `"Ext-R"`.
///
/// Transcribed from BambuStudio's `GUI_App::transition_tridid` (`src/slic3r/GUI/GUI_App.cpp`),
/// applied to the global tray id [`resolve_global_tray_id`] returns:
///
/// - a standard unit's slot is the unit's letter (`A` for id 0) and the 1-based slot, `A1`…`D4`
/// - an A2L's AMS Lite is `Q1`…`Q4`; `ams_id` may be its physical 16 or its normalized 6
/// - an AMS-HT is `HT-A`…`HT-H`, lettered from id 128
/// - an AMS 3H or AMS 3P slot has no label here: `None`
/// - an external spool is `Ext`, or `Ext-R` (255) and `Ext-L` (254) when `extruder_count` is 2
///
/// These are the labels BambuStudio's print, mapping and sync dialogs show, which pass this same
/// tray id. Its device page instead passes `ams_id * 4 + slot` for every unit, which labels an
/// AMS-HT plain `A` and collides with standard unit 0; that route is deliberately not
/// reproduced. For a unit's own name see [`crate::types::AmsUnit::display_name`].
///
/// `extruder_count` is the printer's, as
/// [`ExtruderCollection::extruder_count`](crate::types::ExtruderCollection::extruder_count)
/// reports it. `None` when `(ams_id, slot_id)` addresses no slot, as for
/// [`resolve_global_tray_id`].
#[must_use]
pub fn slot_label(ams_id: u8, slot_id: u8, extruder_count: u8) -> Option<String> {
    const DUAL_EXTRUDER_COUNT: u8 = 2;
    let ams_lite_base = AMS_LITE_ON_A2L_NORMALIZED_ID * AMS_SLOTS_PER_UNIT;

    let ams_id = normalize_ams_unit_id(ams_id);
    let tray_id = resolve_global_tray_id(ams_id, slot_id)?;
    // The AMS 3H's and AMS 3P's labels are BambuStudio's rack labels (`transition_tridid_rack`),
    // which need the nozzle-rack position of the tray; the legacy formula below would print 28-36
    // as `H1`..`J1` / `Q5`... and 37-43 likewise. No label beats a wrong one.
    if is_ams_3h_id(ams_id) || is_ams_3p_id(ams_id) {
        return None;
    }
    Some(match tray_id {
        AMS_EXTERNAL_SPOOL_MAIN_ID if extruder_count == DUAL_EXTRUDER_COUNT => "Ext-R".into(),
        AMS_EXTERNAL_SPOOL_DEPUTY_ID if extruder_count == DUAL_EXTRUDER_COUNT => "Ext-L".into(),
        id if is_external_spool_id(id) => "Ext".into(),
        id if is_ams_ht_id(id) => format!("HT-{}", char::from(b'A' + (id - AMS_HT_ID_MIN))),
        id if id >= ams_lite_base => format!("Q{}", id - ams_lite_base + 1),
        id => format!(
            "{}{}",
            char::from(b'A' + id / AMS_SLOTS_PER_UNIT),
            id % AMS_SLOTS_PER_UNIT + 1
        ),
    })
}

/// Resolves the currently printing tray's global ID via `tray_now` + an `ams_extruder_map`
/// inversion, accounting for IDEX map translations.
///
/// **Multi-AMS Local Index Resolution [REF-AMS-DECODE]:**
/// Multi-extruder platforms (such as the H2D series) emit local slot indexes (0 to 3) inside
/// their `tray_now` telemetry parameter. To resolve this back to a global index, the client must
/// inspect the active extruder carriage and correlate it against the `ams_extruder_map` matrix.
///
/// This is the *fallback* path — prefer
/// [`crate::client::Telemetry::printing_tray_global_id`], which decodes
/// `ExtruderInfo::current_ams_slot()` (`snow`) directly and needs no `ams_extruder_map` at all.
/// This function remains unwired in the crate's own client code: `ams_extruder_map`'s
/// construction from real wire data is itself an unresolved, unconfirmed design question
/// (no field in this crate's telemetry types currently sources it), and the map can be
/// genuinely ambiguous (N AMS units per extruder) in ways a flat `&[u8]` array can't express —
/// a caller with its own confirmed `ams_extruder_map` source may still use this directly.
///
/// Map entries may be wire ids: each is passed through [`normalize_ams_unit_id`], so an
/// A2L-attached AMS Lite resolves under either its physical 16 or its normalized 6 (#344).
#[must_use]
pub fn resolve_printing_global_id(
    tray_now: u8,
    active_extruder: Option<u8>,
    ams_extruder_map: &[u8],
) -> Option<u8> {
    let extruder = active_extruder?;
    let ams_id = normalize_ams_unit_id(*ams_extruder_map.get(extruder as usize)?);
    resolve_global_tray_id(ams_id, tray_now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_printing_global_id_normalizes_a2l_ams_lite_wire_id() {
        // Regression (#344): a map built from wire ids carries the physical 16.
        assert_eq!(resolve_printing_global_id(1, Some(0), &[16]), Some(25));
        assert_eq!(resolve_printing_global_id(1, Some(0), &[6]), Some(25));
    }

    #[test]
    fn test_resolve_global_tray_id_for_accepts_the_models_external_inputs() {
        use crate::models::PrinterModel;
        let h3c = PrinterModel::H3C.quirks();
        for id in 247..=255 {
            assert_eq!(resolve_global_tray_id_for(h3c, id, 0), Some(id), "{id}");
        }
        assert_eq!(resolve_global_tray_id_for(h3c, 246, 0), None);
        // Other addresses resolve as the model-free function does.
        assert_eq!(resolve_global_tray_id_for(h3c, 32, 2), Some(30));
        let x1c = PrinterModel::X1C.quirks();
        assert_eq!(resolve_global_tray_id_for(x1c, 253, 0), None);
        assert_eq!(resolve_global_tray_id_for(x1c, 254, 0), Some(254));
    }

    #[test]
    fn test_ams_3h_3p_global_tray_ids_and_exist_bits() {
        // (unit, slots, global id base, all-bits mask, slots checked for no label,
        // (tray_now, printing global id))
        for (unit, slots, base, full_mask, unlabelled, (tray_now, printing)) in [
            // BambuStudio `DevAms::GetTrayId` ZMULTI_A: 28 + slot, slots 0..=8.
            // Bits 28..=36: the top five are above bit 31, so the mask is read as 64 bits.
            // No label for it: the legacy formula would mislabel 28-36.
            // `snow` carries the raw slot with unit 32; the normalizer leaves it alone.
            (32u8, 9u8, 28u8, "ffffffffff", 0..1u8, (2u8, 30u8)),
            // BambuStudio `DevAms::GetTrayId` ZMULTI_B: 37 + slot, slots 0..=6.
            (33, 7, 37, "ffffffffffff", 0..7, (4, 41)),
        ] {
            for slot in 0..slots {
                assert_eq!(
                    resolve_global_tray_id(unit, slot),
                    Some(base + slot),
                    "{unit}/{slot}"
                );
                let mask = format!("{:x}", 1u64 << (u32::from(base) + u32::from(slot)));
                assert_eq!(
                    evaluate_spool_presence(&mask, unit, slot),
                    Some(true),
                    "{unit}/{slot}"
                );
                assert_eq!(
                    evaluate_spool_presence("1", unit, slot),
                    Some(false),
                    "{unit}/{slot}"
                );
            }
            for slot in unlabelled {
                assert_eq!(slot_label(unit, slot, 2), None, "{unit}/{slot}");
            }
            assert_eq!(resolve_global_tray_id(unit, slots), None, "{unit}");
            assert_eq!(
                evaluate_spool_presence(full_mask, unit, slots),
                None,
                "{unit}"
            );
            assert_eq!(
                resolve_printing_global_id(tray_now, Some(0), &[unit]),
                Some(printing),
                "{unit}"
            );
        }
        // 28 + 8 = bit 36 only.
        assert_eq!(evaluate_spool_presence("1000000000", 32, 8), Some(true));
        // Unit 31/34 are neither rack unit.
        assert_eq!(resolve_global_tray_id(31, 0), None);
        assert_eq!(resolve_global_tray_id(34, 0), None);
    }

    #[test]
    fn test_evaluate_spool_presence_standard_units() {
        for (mask, ams_id, slot, expected) in [
            // Hex "f" is binary 1111 -> slots 0, 1, 2, 3 all present on AMS 0
            ("0xf", 0, 0, true),
            ("f", 0, 3, true),
            // Hex "2" is binary 0010 -> slot 1 present, slot 0 absent on AMS 0
            ("0x2", 0, 0, false),
            ("0x2", 0, 1, true),
            ("2", 0, 1, true),
            // Hex "ff10" = binary ...1111_1111_0001_0000
            // AMS 0 slots: bits 0-3 = 0000 (none present)
            // AMS 1 slots: bits 4-7 = 0001 (slot 0 present)
            // AMS 2 slots: bits 8-11 = 1111 (all present)
            // AMS 3 slots: bits 12-15 = 1111 (all present)
            ("ff10", 0, 0, false),
            ("ff10", 1, 0, true),
            ("ff10", 1, 1, false),
            ("ff10", 2, 0, true),
            ("ff10", 2, 3, true),
        ] {
            assert_eq!(
                evaluate_spool_presence(mask, ams_id, slot),
                Some(expected),
                "{mask} {ams_id}/{slot}"
            );
        }
        // A zero mask means every slot is empty, on every unit kind.
        for ams_id in [0, 1, 3, 6, 32, 33, 128, 135] {
            let slots = if ams_id == 32 {
                9
            } else if ams_id == 33 {
                7
            } else if ams_id >= 128 {
                1
            } else {
                4
            };
            for slot in 0..slots {
                assert_eq!(
                    evaluate_spool_presence("0", ams_id, slot),
                    Some(false),
                    "{ams_id}/{slot}"
                );
            }
        }
    }

    #[test]
    fn test_evaluate_spool_presence_ams_ht() {
        // AMS-HT units (128-135) do participate in
        // tray_exist_bits, at bit index 16 + (ams_id - 128) + slot_id, per BambuStudio's
        // DevAms::GetTrayId N3S branch.
        // bit 16 set (0x10000) -> ams_id 128 (offset 0) present
        assert_eq!(evaluate_spool_presence("10000", 128, 0), Some(true));
        // bit 16 clear, other bits set -> ams_id 128 absent
        assert_eq!(evaluate_spool_presence("f", 128, 0), Some(false));
        // bit 23 set (16 + (135-128)) -> ams_id 135 (offset 7) present
        assert_eq!(evaluate_spool_presence("800000", 135, 0), Some(true));
        // bit 18 set (16 + (130-128)) -> ams_id 130 present
        assert_eq!(evaluate_spool_presence("40000", 130, 0), Some(true));
        assert_eq!(evaluate_spool_presence("0", 130, 0), Some(false));
        // AMS-HT is single-slot: a non-zero slot would alias a neighbouring unit's bit.
        assert_eq!(evaluate_spool_presence("f", 135, 9), None);
        assert_eq!(evaluate_spool_presence("20000", 128, 1), None);
    }

    /// A tray that isn't loaded is reset to its id, its state (9 when none was reported) and
    /// `remain: Some(-1)`; a loaded tray is left as it was.
    #[test]
    fn test_clean_stale_tray_data() {
        // (label, tray, ams_id, Some(state after the reset) if cleared, None if kept)
        let rows: [(&str, AmsTray, u8, Option<Option<u32>>); 11] = [
            (
                "state 9",
                AmsTray {
                    id: "0".into(),
                    state: Some(9),
                    tray_type: Some("PLA".into()),
                    tray_color: Some("FFFFFFFF".into()),
                    tray_info_idx: Some("GFA01".into()),
                    tag_uid: Some("ABCDEF1234567890".into()),
                    tray_uuid: Some("UUID_SOME_MOCK_VAL".into()),
                    remain: Some(85),
                    tray_temp: Some("50".into()),
                    tray_time: Some("240".into()),
                    drying_temp: Some("55".into()),
                    drying_time: Some("480".into()),
                    ..Default::default()
                },
                0,
                Some(Some(9)),
            ),
            (
                "state 10, empty tray_type",
                AmsTray {
                    id: "1".into(),
                    state: Some(10),            // Supposedly present but retracted
                    tray_type: Some("".into()), // Empty type constitutes a clearing signal
                    tray_color: Some("FFFFFFFF".into()),
                    remain: Some(100),
                    ..Default::default()
                },
                0,
                Some(Some(10)),
            ),
            // State 10 (spool present but not yet fed to the extruder) with a populated
            // tray_type used to be treated as "keep" — this locked in the wrong behavior. Verified
            // against pybambu/Bambuddy's independent reverse-engineering (see
            // AMS_TRAY_STATE_SPOOL_NOT_FED's doc comment): state 10 is one of the firmware's two
            // explicit "not loaded" signals (alongside state 9) regardless of what stale metadata
            // is still attached, so it must clear here too.
            (
                "state 10 with type",
                AmsTray {
                    id: "0".into(),
                    state: Some(10),
                    tray_type: Some("PLA".into()),
                    tray_color: Some("FF0000FF".into()),
                    tray_info_idx: Some("GFA01".into()),
                    remain: Some(85),
                    ..Default::default()
                },
                0,
                Some(Some(10)),
            ),
            // State 10 with absent tray_type — H2D incremental case, should clear
            (
                "state 10 without type",
                AmsTray {
                    id: "0".into(),
                    state: Some(10),
                    tray_color: Some("FF0000FF".into()),
                    remain: Some(85),
                    ..Default::default()
                },
                0,
                Some(Some(10)),
            ),
            (
                "no state, no metadata defaults to 9",
                AmsTray {
                    id: "2".into(),
                    ..Default::default()
                },
                0,
                Some(Some(AMS_TRAY_STATE_EMPTY)),
            ),
            // Some firmware sends a complete tray payload with no `state` key at all. An omitted
            // field is not a report of emptiness — falling back to the filament metadata is what
            // pybambu's `_has_filament_metadata` does when `state` was never reported.
            (
                "absent state with metadata",
                AmsTray {
                    id: "1".into(),
                    tray_type: Some("PLA".into()),
                    tray_color: Some("09FF00FF".into()),
                    tray_info_idx: Some("GFA01".into()),
                    remain: Some(72),
                    ..Default::default()
                },
                0,
                None,
            ),
            // `tray_info_idx` alone is sufficient metadata — pybambu accepts it without a
            // `tray_type`.
            (
                "absent state, tray_info_idx alone",
                AmsTray {
                    id: "1".into(),
                    tray_info_idx: Some("GFA01".into()),
                    ..Default::default()
                },
                0,
                None,
            ),
            // A literal "Empty" tray_type is not filament metadata, so the absent state still
            // clears — and `is_type_cleared` would fire on it regardless.
            (
                "absent state, \"Empty\" tray_type",
                AmsTray {
                    id: "1".into(),
                    tray_type: Some("Empty".into()),
                    tray_color: Some("FF0000FF".into()),
                    ..Default::default()
                },
                0,
                Some(Some(AMS_TRAY_STATE_EMPTY)),
            ),
            // State 11 (Loaded) with an omitted tray_type (common in incremental
            // updates) must NOT be treated as a clearing signal — confirmed against
            // reference/05_materials_ams.md's Bambuddy cross-check (state 11 is
            // unconditionally "loaded" regardless of tray_type).
            (
                "state 11 with absent type",
                AmsTray {
                    id: "0".into(),
                    state: Some(11),
                    tray_color: Some("FF0000FF".into()),
                    remain: Some(85),
                    ..Default::default()
                },
                0,
                None,
            ),
            // On AMS-HT units (ams_id 128-135), state 9 on a partial power-on frame means
            // loaded, not empty — the opposite of a standard AMS. Must not wipe live spool data.
            (
                "AMS-HT state 9",
                AmsTray {
                    id: "0".into(),
                    state: Some(9),
                    tray_type: Some("PLA".into()),
                    tray_color: Some("FF0000FF".into()),
                    remain: Some(85),
                    ..Default::default()
                },
                128,
                None,
            ),
            // State 10 on an AMS-HT (ams_id 128) is a spool-present-but-retracted signal, not a
            // "not loaded" one — like state 9, an HT tray must not have its live spool data wiped.
            // Bambuddy skips the state heuristic for HT units entirely (issue #181).
            (
                "AMS-HT state 10",
                AmsTray {
                    id: "0".into(),
                    state: Some(10),
                    tray_type: Some("PLA".into()),
                    tray_color: Some("FF0000FF".into()),
                    remain: Some(85),
                    ..Default::default()
                },
                128,
                None,
            ),
        ];
        for (label, mut tray, ams_id, cleared) in rows {
            let before = tray.clone();
            clean_stale_tray_data(&mut tray, ams_id);
            assert_eq!(tray.id, before.id, "{label}");
            let fields = |t: &AmsTray| {
                [
                    ("tray_type", t.tray_type.clone()),
                    ("tray_color", t.tray_color.clone()),
                    ("tray_info_idx", t.tray_info_idx.clone()),
                    ("tag_uid", t.tag_uid.clone()),
                    ("tray_uuid", t.tray_uuid.clone()),
                    ("tray_temp", t.tray_temp.clone()),
                    ("tray_time", t.tray_time.clone()),
                    ("drying_temp", t.drying_temp.clone()),
                    ("drying_time", t.drying_time.clone()),
                ]
            };
            match cleared {
                Some(state) => {
                    assert_eq!(tray.state, state, "{label}");
                    assert_eq!(tray.remain, Some(-1), "{label}");
                    for (field, value) in fields(&tray) {
                        assert_eq!(value, None, "{label}: {field}");
                    }
                }
                None => {
                    assert_eq!(tray.state, before.state, "{label}");
                    assert_eq!(tray.remain, before.remain, "{label}");
                    for ((field, after), (_, was)) in fields(&tray).into_iter().zip(fields(&before))
                    {
                        assert_eq!(after, was, "{label}: {field}");
                    }
                }
            }
        }
    }

    #[test]
    fn test_clean_stale_tray_data_clears_weight_and_setting_id() {
        // Regression: the old per-field enumeration cleared 25 fields but not `remain_g` or
        // `filament_setting_id`, so `remaining_weight_grams()` kept reporting the removed
        // spool's grams for a slot the firmware had just declared empty.
        let mut tray = AmsTray {
            id: "2".into(),
            state: Some(9),
            tray_type: Some("PLA".into()),
            remain_g: Some(742),
            filament_setting_id: Some("GFSA00".into()),
            ..Default::default()
        };

        clean_stale_tray_data(&mut tray, 0);

        assert_eq!(tray.remain_g, None);
        assert_eq!(tray.remaining_weight_grams(), None);
        assert_eq!(tray.filament_setting_id, None);
        // The slot identity and standardized empty state still survive the reset.
        assert_eq!(tray.id, "2");
        assert_eq!(tray.state, Some(9));
    }

    #[test]
    fn test_resolve_global_tray_id() {
        for (ams_id, tray_id, expected) in [
            // Standard units.
            (0, 0, Some(0)),
            (0, 3, Some(3)),
            (1, 2, Some(6)),
            (2, 0, Some(8)),
            (3, 3, Some(15)),
            // AMS-HT.
            (128, 0, Some(128)),
            (135, 0, Some(135)),
            // AMS-HT is single-slot: a non-zero tray_id is rejected, matching
            // evaluate_spool_presence's own `tray_id != 0` guard on the same id range, so the two
            // functions cannot disagree about the same (ams_id, tray_id) pair.
            (128, 1, None),
            (135, 3, None),
            (130, 255, None),
            // IDEX left external spool (ams_id 254, slot 0)
            (254, 0, Some(254)),
            // IDEX right / single-nozzle external spool (ams_id 255, slot 0)
            (255, 0, Some(255)),
            // Single-nozzle telemetry reports tray_now=254
            (254, 254, Some(254)),
            // ams_id outside valid ranges
            (8, 0, None),
            (64, 0, None),
            (127, 0, None),
            (136, 0, None),
            // tray_id out of range on standard path
            (0, 4, None),
            (3, 255, None),
            // An A2L-attached AMS Lite is addressed by its *normalized* id 6; the raw physical 16 must
            // still be rejected, so a caller that skipped normalization fails loudly.
            (AMS_LITE_ON_A2L_PHYSICAL_ID, 0, None),
        ] {
            assert_eq!(
                resolve_global_tray_id(ams_id, tray_id),
                expected,
                "({ams_id}, {tray_id})"
            );
        }
        // The AMS-HT single-slot guard, on the evaluate_spool_presence side.
        assert_eq!(evaluate_spool_presence("0xffffffff", 128, 1), None);
        // External spools have no tray_exist_bits bit: presence is unknown, not a bad shift.
        assert_eq!(evaluate_spool_presence("f", 254, 0), None);
        assert_eq!(evaluate_spool_presence("f", 255, 0), None);
    }

    #[test]
    fn test_slot_label() {
        // BambuStudio `GUI_App::transition_tridid` (`GUI_App.cpp`).
        assert_eq!(slot_label(0, 0, 1).as_deref(), Some("A1"));
        assert_eq!(slot_label(3, 3, 1).as_deref(), Some("D4"));
        // The A2L's AMS Lite under either spelling.
        assert_eq!(
            slot_label(AMS_LITE_ON_A2L_PHYSICAL_ID, 0, 1).as_deref(),
            Some("Q1")
        );
        assert_eq!(
            slot_label(AMS_LITE_ON_A2L_NORMALIZED_ID, 3, 1).as_deref(),
            Some("Q4")
        );
        assert_eq!(slot_label(128, 0, 2).as_deref(), Some("HT-A"));
        assert_eq!(slot_label(135, 0, 2).as_deref(), Some("HT-H"));
        // External spools: one label on a single extruder, right/left on two.
        assert_eq!(
            slot_label(AMS_EXTERNAL_SPOOL_MAIN_ID, 0, 1).as_deref(),
            Some("Ext")
        );
        assert_eq!(
            slot_label(AMS_EXTERNAL_SPOOL_DEPUTY_ID, 0, 1).as_deref(),
            Some("Ext")
        );
        assert_eq!(
            slot_label(AMS_EXTERNAL_SPOOL_MAIN_ID, 0, 2).as_deref(),
            Some("Ext-R")
        );
        assert_eq!(
            slot_label(AMS_EXTERNAL_SPOOL_DEPUTY_ID, 0, 2).as_deref(),
            Some("Ext-L")
        );
        // No slot there.
        assert_eq!(slot_label(0, 4, 1), None);
        assert_eq!(slot_label(128, 1, 1), None);
        assert_eq!(slot_label(8, 0, 1), None);
    }

    /// Only an A2L-attached AMS Lite's physical id 16 is remapped; the mapping is self-scoping because
    /// no other Bambu unit reports id 16.
    #[test]
    fn test_normalize_ams_unit_id_only_touches_the_a2l_attached_ams_lite() {
        assert_eq!(
            normalize_ams_unit_id(AMS_LITE_ON_A2L_PHYSICAL_ID),
            AMS_LITE_ON_A2L_NORMALIZED_ID
        );
        for id in [0u8, 1, 2, 3, 6, 15, 17, 128, 135, 254, 255] {
            assert_eq!(normalize_ams_unit_id(id), id, "id {id} must pass through");
        }
    }

    /// With the unit normalized to 6, the standard `ams_id * 4 + tray_id` formula lands the
    /// AMS Lite's global tray ids on 24-27 — BambuStudio's own `AMS_LITE_MIXED_TRAY_INDEX_OFFSET`
    /// of 24 (`24 + slot_id` in `DevAms::GetTrayId`), and the bit base the firmware already
    /// uses for this unit in `tray_exist_bits`.
    #[test]
    fn test_a2l_attached_ams_lite_resolves_to_global_tray_ids_24_through_27() {
        for slot in 0..4u8 {
            assert_eq!(
                resolve_global_tray_id(AMS_LITE_ON_A2L_NORMALIZED_ID, slot),
                Some(24 + slot)
            );
        }
        assert_eq!(
            resolve_global_tray_id(AMS_LITE_ON_A2L_NORMALIZED_ID, 4),
            None,
            "the AMS Lite is still a 4-slot unit"
        );
    }

    /// `tray_exist_bits` uses bit base 24 for this unit, which the normalized id 6 reaches
    /// through the ordinary standard-unit shift. Bits 16-23 belong to the AMS-HT range, so
    /// there is no collision.
    #[test]
    fn test_a2l_attached_ams_lite_spool_presence_reads_bits_24_through_27() {
        // Bit 25 set (slot 1 occupied), nothing else.
        let mask = format!("{:x}", 1u32 << 25);
        assert_eq!(
            evaluate_spool_presence(&mask, AMS_LITE_ON_A2L_NORMALIZED_ID, 1),
            Some(true)
        );
        assert_eq!(
            evaluate_spool_presence(&mask, AMS_LITE_ON_A2L_NORMALIZED_ID, 0),
            Some(false)
        );
        // A bit in the AMS-HT range must not read as an AMS Lite slot.
        let ht_mask = format!("{:x}", 1u32 << 16);
        assert_eq!(
            evaluate_spool_presence(&ht_mask, AMS_LITE_ON_A2L_NORMALIZED_ID, 0),
            Some(false)
        );
    }

    #[test]
    fn test_resolve_printing_global_id() {
        for (tray_now, extruder, ams_extruder_map, expected) in [
            // IDEX, standard AMS on both extruders.
            (2, Some(1), &[0u8, 1u8][..], Some(6)),
            (0, Some(0), &[0, 1][..], Some(0)),
            // Extruder 0 → AMS 0 (standard), Extruder 1 → external spool right (255)
            (0, Some(1), &[0, 255][..], Some(255)),
            // No active extruder.
            (0, None, &[0, 1][..], None),
            // Active extruder past the end of the map.
            (0, Some(5), &[0][..], None),
        ] {
            assert_eq!(
                resolve_printing_global_id(tray_now, extruder, ams_extruder_map),
                expected,
                "{tray_now} {extruder:?} {ams_extruder_map:?}"
            );
        }
    }

    #[test]
    fn test_is_loaded_agrees_with_clean_stale_tray_data() {
        // #411: a full tray with no `state` key is loaded, though `state()` reads it as 9.
        let no_state = AmsTray {
            id: "0".into(),
            tray_type: Some("PLA".into()),
            tray_info_idx: Some("GFA00".into()),
            ..Default::default()
        };
        assert_eq!(no_state.state(), AMS_TRAY_STATE_EMPTY);
        assert!(no_state.is_loaded(0));

        let cases = [
            (no_state.clone(), 0),
            (
                AmsTray {
                    state: Some(9),
                    ..no_state.clone()
                },
                0,
            ),
            (
                AmsTray {
                    state: Some(9),
                    ..no_state.clone()
                },
                128,
            ),
            (
                AmsTray {
                    state: Some(11),
                    tray_type: Some("".into()),
                    ..no_state.clone()
                },
                0,
            ),
            (
                AmsTray {
                    id: "1".into(),
                    ..Default::default()
                },
                0,
            ),
        ];
        for (tray, ams_id) in cases {
            let mut cleaned = tray.clone();
            clean_stale_tray_data(&mut cleaned, ams_id);
            // A cleared tray always comes back with the `remain: -1` empty sentinel.
            let kept = cleaned.remain == tray.remain;
            assert_eq!(tray.is_loaded(ams_id), kept, "{tray:?} on unit {ams_id}");
        }
    }

    #[test]
    fn test_tray_exist_bit_index_agrees_with_resolve_global_tray_id() {
        // The two validate the same (ams_id, tray_id) space and once disagreed (#117, #224).
        for ams_id in 0..=u8::MAX {
            if ams_id == AMS_EXTERNAL_SPOOL_MAIN_ID || ams_id == AMS_EXTERNAL_SPOOL_DEPUTY_ID {
                continue;
            }
            // Past the AMS 3H's nine slots, so its out-of-range `tray_id`s are covered.
            for tray_id in 0..12 {
                let bit = tray_exist_bit_index(ams_id, tray_id);
                assert_eq!(
                    bit.is_some(),
                    resolve_global_tray_id(ams_id, tray_id).is_some(),
                    "({ams_id}, {tray_id})"
                );
                // 64-bit mask: the AMS 3H's slots 4..=8 are bits 32..=36, the AMS 3P's 37..=43.
                assert!(
                    bit.is_none_or(|b| b < 64),
                    "({ams_id}, {tray_id}) -> {bit:?}"
                );
                if bit.is_some_and(|b| b >= 32) {
                    assert!(
                        is_ams_3h_id(ams_id) || is_ams_3p_id(ams_id),
                        "only the AMS 3H and AMS 3P reach past bit 31"
                    );
                }
            }
        }
    }
}
