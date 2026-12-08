//! # What a slot's K-profile queries are scoped to
//!
//! A port of how BambuStudio's AMS material dialog (`AMSMaterialsSetting.cpp`) decides which nozzle
//! a slot feeds before it lists that slot's PA history: `get_slot_nozzle`,
//! `slot_nozzle_diameter_str` and the filter in `update_pa_profile_items`, with the device-side
//! helpers they call (`DevFilaSystem::GetExtruderIdByAmsId` and `ParseAmsInfo`,
//! `MachineObject::get_nozzle_by_id_code`, `DevNozzleSystem::GetNozzleOptByAddrId`,
//! `DevAmsTray::get_nozzle_addr_id`). [`PrinterClient::k_profile_scope`](crate::client::PrinterClient::k_profile_scope)
//! feeds it the cached telemetry and does no I/O of its own.
//!
//! # Where it refuses, as BambuStudio does
//!
//! Studio asks the user, or shows nothing, where it cannot name one nozzle for the slot. This
//! module returns an error there instead of guessing:
//!
//! - **A hotend rack that is not directly connected** (`print.fun` bit 60 set, rack type AB, so the
//!   H2C): `get_slot_nozzle` returns none for every slot, and for the AB rack's combo-selector
//!   slots the dialog makes the user pick a nozzle.
//! - **A unit reachable from both extruders**, which is a unit on a Filament Track Switch inlet.
//!   `GetExtruderIdByAmsId` answers `-1` unless exactly one extruder is bound.
//! - **A unit bound to no extruder**, and a unit the report doesn't hold.
//!
//! # Printers with a directly connected rack (H3C, P3C)
//!
//! Studio's `get_nozzle_addr_id` names the hotend: an AMS 3H or 3P slot by its slot number, an
//! external input by `255 - id`, any other unit by the rack hotend that lists it in `bind_ams`.
//! **This path is single-source (BambuStudio only) and unverified on hardware**, like the rack
//! path of [`derive_ams_mapping`](crate::ams::derive_ams_mapping).

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};

use crate::ams::ids::{AMS_EXTERNAL_SPOOL_DEPUTY_ID, AMS_EXTERNAL_SPOOL_MAIN_ID};
use crate::error::Error;
use crate::quirks::NozzleLayout;
use crate::types::telemetry::{
    AmsStatusReport, AmsTray, AmsUnit, AmsUnitModel, DeviceTelemetry, NozzleFlow, NozzleInfo,
};

/// The right (main) extruder, index 0, as `info` bits 8-11 and BambuStudio's `MAIN_EXTRUDER_ID` name it.
const EXTRUDER_MAIN: u8 = 0;
/// The left (deputy) extruder, as `info` bits 8-11 and BambuStudio's `DEPUTY_EXTRUDER_ID` name it.
const EXTRUDER_DEPUTY: u8 = 1;
/// `print.fun` highest address an external input's id is counted down from on a rack (`255 - id`).
const EXTERNAL_INPUT_ADDR_BASE: u8 = 255;
/// A nozzle `id`'s low nibble is its toolhead position; the high nibble flags a rack-stored one.
const NOZZLE_ID_POSITION_MASK: u8 = 0x0F;

/// What a slot's K-profile list and selection are scoped to, as BambuStudio fills them for its AMS material dialog.
///
/// Returned by [`PrinterClient::k_profile_scope`](crate::client::PrinterClient::k_profile_scope).
/// Pass [`filament_id`](Self::filament_id) and [`nozzle_diameter`](Self::nozzle_diameter) to
/// [`get_k_profiles`](crate::client::PrinterClient::get_k_profiles) and
/// [`select_k_profile`](crate::client::PrinterClient::select_k_profile). To pick a slot's
/// profiles out of a reply the way Studio's `update_pa_profile_items` does, keep an entry whose
/// [`filament_id`](crate::diagnostics::KProfileEntry::filament_id) and
/// [`nozzle_diameter`](crate::diagnostics::KProfileEntry::nozzle_diameter) equal these, whose
/// [`extruder_id`](crate::diagnostics::KProfileEntry::extruder_id) equals
/// [`extruder_id`](Self::extruder_id) when that is `Some`, and whose flow code (the first two
/// characters of [`nozzle_id`](crate::diagnostics::KProfileEntry::nozzle_id)) agrees with
/// [`nozzle_flow`](Self::nozzle_flow) when that is `Some`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct KProfileScope {
    /// The slot's filament preset id, its tray's `tray_info_idx` (for example `"GFA01"`).
    pub filament_id: String,
    /// The diameter of the nozzle the slot feeds, as the wire string: one decimal place, for example `"0.4"`.
    ///
    /// BambuStudio's `slot_nozzle_diameter_str` is `setprecision(1)` of the nozzle's diameter.
    pub nozzle_diameter: String,
    /// The extruder the slot feeds (`0` right/main, `1` left/deputy), or `None` on a printer with one extruder.
    ///
    /// BambuStudio's PA history filter applies the extruder only when
    /// `MachineObject::is_multi_extruders()`.
    pub extruder_id: Option<u8>,
    /// The nozzle's flow type, or `None` when the printer reports none.
    ///
    /// A nozzle reported only through the legacy `nozzle_diameter` field has none: BambuStudio
    /// defaults it to standard there, or to E3D high flow from a flag bambino does not read.
    pub nozzle_flow: Option<NozzleFlow>,
}

/// The cached telemetry the scope is resolved from.
pub(crate) struct ScopeInputs<'a> {
    /// The unit id, as telemetry spells it (an A2L-attached AMS Lite is `6`).
    pub ams_id: u8,
    /// Whether `ams_id` names an external spool holder on this model.
    pub external: bool,
    /// The cached tray at the address, if any.
    pub tray: Option<&'a AmsTray>,
    /// Whether any tray report (`ams`, `vt_tray` or `vir_slot`) has been seen.
    pub any_tray_report: bool,
    /// The cached AMS report.
    pub ams: Option<&'a AmsStatusReport>,
    /// The cached `device` telemetry.
    pub device: Option<&'a DeviceTelemetry>,
    /// The legacy `nozzle_diameter` string (`print.nozzle_diameter`).
    pub legacy_diameter: Option<&'a str>,
    /// The model's hotend layout.
    pub layout: NozzleLayout,
    /// Whether the printer reports a supported hotend rack (`print.fun` bit 60), `None` before any `fun`.
    pub rack_supported: Option<bool>,
    /// Whether a Filament Track Switch is installed (`print.aux` bit 29), `None` before any `aux`.
    pub filament_switch: Option<bool>,
}

fn state(message: String) -> Error {
    Error::InvalidState(message.into())
}

/// Resolves the scope, or says why it cannot be known.
pub(crate) fn resolve(inputs: &ScopeInputs<'_>) -> Result<KProfileScope, Error> {
    let ams_id = inputs.ams_id;
    let tray = match inputs.tray {
        Some(tray) => tray,
        None if !inputs.any_tray_report => {
            return Err(state(
                "k_profile_scope: no AMS or external-spool report has arrived yet; poll telemetry \
                 first"
                    .to_string(),
            ));
        }
        None => {
            return Err(state(format!(
                "k_profile_scope: no tray reported at ams_id {ams_id}; an empty slot has no \
                 filament to list profiles for"
            )));
        }
    };
    // BambuStudio's `update_pa_profile_items` offers nothing for an empty tray's filament id.
    let filament_id = match tray.tray_info_idx.as_deref() {
        Some(id) if !id.is_empty() && tray.is_loaded(ams_id) => id,
        _ => {
            return Err(state(format!(
                "k_profile_scope: ams_id {ams_id} holds no filament with a filament id; an empty \
                 slot has no profiles to list"
            )));
        }
    };

    let rack_supported = match inputs.rack_supported {
        Some(supported) => supported,
        None if matches!(inputs.layout, NozzleLayout::Rack { .. }) => {
            return Err(state(
                "k_profile_scope: the printer has not reported `fun` (bit 60 says whether its \
                 hotend rack is supported); poll telemetry first"
                    .to_string(),
            ));
        }
        None => false,
    };

    // `MachineObject::is_multi_extruders`. `DevExtderSystemParser` also forces one extruder when
    // the printer reports more than two external inputs, which is the H3C, a rack with no fixed
    // hotend.
    let multi_extruder = match inputs.layout {
        NozzleLayout::Rack {
            fixed_hotend: false,
            ..
        } => false,
        layout => inputs
            .device
            .and_then(|device| device.extruder.as_ref())
            .and_then(|extruders| extruders.state.map(|_| extruders.extruder_count() > 1))
            .unwrap_or(layout == NozzleLayout::Dual),
    };

    let nozzles = inputs
        .device
        .and_then(|device| device.nozzle.as_ref())
        .and_then(|collection| collection.info.as_deref())
        .unwrap_or_default();

    let (extruder_id, nozzle_diameter, nozzle_flow) = if rack_supported {
        let rack = match inputs.device.and_then(|device| device.holder.as_deref()) {
            Some(holder) => holder,
            None => {
                return Err(state(
                    "k_profile_scope: the printer reports a hotend rack but no `device.holder` \
                     has arrived yet; poll telemetry first"
                        .to_string(),
                ));
            }
        };
        if !rack.is_direct_connected() {
            return Err(state(
                "k_profile_scope: this printer's hotend rack is not directly connected, and \
                 BambuStudio does not derive the nozzle a slot feeds there (it makes the user pick \
                 one), so the nozzle cannot be determined from the slot"
                    .to_string(),
            ));
        }
        let nozzle = direct_rack_nozzle(inputs, nozzles)?;
        (None, diameter_of(nozzle)?, nozzle.flow())
    } else {
        let extruder = extruder_of(inputs)?;
        let nozzle_id = match inputs
            .device
            .and_then(|device| device.extruder.as_ref())
            .and_then(|extruders| extruders.info.as_deref())
            .and_then(|info| info.get(usize::from(extruder)))
        {
            Some(entry) => entry.hnow.unwrap_or(0),
            // BambuStudio's `get_nozzle_by_id_code` falls back to the main extruder's nozzle for
            // an extruder it has no entry for. A printer with one extruder relies on it: its
            // external spool is addressed as 254 by `extrusion_cali_sel`.
            None if !multi_extruder => EXTRUDER_MAIN,
            None => {
                return Err(state(
                    "k_profile_scope: the printer has not reported `device.extruder` yet; poll \
                     telemetry first"
                        .to_string(),
                ));
            }
        };
        let per_nozzle = nozzles.iter().find(|nozzle| {
            !nozzle.is_rack_stored() && nozzle.id & NOZZLE_ID_POSITION_MASK == nozzle_id
        });
        let (diameter, flow) = match per_nozzle {
            Some(nozzle) => {
                require_present(inputs, nozzle)?;
                (diameter_of(nozzle)?, nozzle.flow())
            }
            // The legacy single-nozzle fields are nozzle 0 (`DevNozzleSystemParser::ParseV1_0`).
            None if nozzle_id == EXTRUDER_MAIN && inputs.legacy_diameter.is_some() => {
                (legacy_diameter(inputs.legacy_diameter)?, None)
            }
            None => {
                return Err(state(format!(
                    "k_profile_scope: the printer has reported no nozzle {nozzle_id} yet; poll \
                     telemetry first"
                )));
            }
        };
        (multi_extruder.then_some(extruder), diameter, flow)
    };

    Ok(KProfileScope {
        filament_id: filament_id.to_string(),
        nozzle_diameter,
        extruder_id,
        nozzle_flow,
    })
}

/// The extruder `ams_id` feeds: BambuStudio's `DevFilaSystem::GetExtruderIdByAmsId`, which answers only when exactly one is bound.
fn extruder_of(inputs: &ScopeInputs<'_>) -> Result<u8, Error> {
    let ams_id = inputs.ams_id;
    if inputs.external {
        return match ams_id {
            AMS_EXTERNAL_SPOOL_MAIN_ID => Ok(EXTRUDER_MAIN),
            AMS_EXTERNAL_SPOOL_DEPUTY_ID => Ok(EXTRUDER_DEPUTY),
            _ => Err(state(format!(
                "k_profile_scope: external input {ams_id} feeds no extruder BambuStudio can name \
                 without a directly connected hotend rack"
            ))),
        };
    }
    let unit = inputs
        .ams
        .and_then(|report| report.unit(ams_id))
        .ok_or_else(|| {
            state(format!(
                "k_profile_scope: the AMS report holds no unit {ams_id}, so the extruder it feeds \
                 is not known; poll telemetry first"
            ))
        })?;
    let bound = bound_extruders(unit, inputs.filament_switch)?;
    if bound.count_ones() > 1 {
        return Err(state(format!(
            "k_profile_scope: unit {ams_id} reaches both extruders through the Filament Track \
             Switch, so the nozzle cannot be determined from the slot (BambuStudio asks the user)"
        )));
    }
    match u8::try_from(bound.trailing_zeros()) {
        Ok(extruder @ (EXTRUDER_MAIN | EXTRUDER_DEPUTY)) if bound != 0 => Ok(extruder),
        _ => Err(state(format!(
            "k_profile_scope: unit {ams_id} is bound to no extruder (info bits 8-11), so the \
             nozzle cannot be determined from the slot"
        ))),
    }
}

/// The extruders `unit` is bound to, one bit per extruder index: BambuStudio's `ParseAmsInfo` (`DevFilaSystem.cpp`).
fn bound_extruders(unit: &AmsUnit, filament_switch: Option<bool>) -> Result<u16, Error> {
    if let Some(extruder) = unit.extruder_assignment() {
        return Ok(1u16.checked_shl(u32::from(extruder)).unwrap_or(0));
    }
    if !unit.has_unfixed_extruder() {
        // No `info`: BambuStudio defaults to the main extruder.
        return Ok(1 << EXTRUDER_MAIN);
    }
    match filament_switch {
        None => Err(state(
            "k_profile_scope: the unit reports extruder 0xE, which means something different with \
             and without a Filament Track Switch, and no `aux` has been seen yet; poll telemetry \
             first"
                .to_string(),
        )),
        Some(true) if unit.filament_switch_inlet().is_some() => {
            Ok(1 << EXTRUDER_MAIN | 1 << EXTRUDER_DEPUTY)
        }
        Some(true) => Ok(0),
        Some(false)
            if matches!(
                unit.unit_model(),
                Some(AmsUnitModel::Ams3H | AmsUnitModel::Ams3P)
            ) =>
        {
            Ok(1 << EXTRUDER_MAIN)
        }
        Some(false) => Ok(0),
    }
}

/// The hotend of a directly connected rack that `ams_id`'s slot feeds: `DevAmsTray::get_nozzle_addr_id`, then `GetNozzleOptByAddrId`.
fn direct_rack_nozzle<'a>(
    inputs: &ScopeInputs<'_>,
    nozzles: &'a [NozzleInfo],
) -> Result<&'a NozzleInfo, Error> {
    let ams_id = inputs.ams_id;
    let unit = inputs.ams.and_then(|report| report.unit(ams_id));
    let addr = if inputs.external {
        EXTERNAL_INPUT_ADDR_BASE.checked_sub(ams_id).map(u32::from)
    } else if matches!(
        unit.and_then(AmsUnit::unit_model),
        Some(AmsUnitModel::Ams3H | AmsUnitModel::Ams3P)
    ) {
        inputs.tray.and_then(AmsTray::slot).map(u32::from)
    } else {
        nozzles
            .iter()
            .filter(|nozzle| nozzle.is_rack_stored())
            .find(|nozzle| {
                nozzle
                    .bind_ams
                    .as_deref()
                    .is_some_and(|bound| bound.contains(&u32::from(ams_id)))
            })
            .and_then(|nozzle| nozzle.addr_id)
    };
    let nozzle = addr
        .and_then(|addr| nozzles.iter().find(|nozzle| nozzle.addr_id == Some(addr)))
        .ok_or_else(|| {
            state(format!(
                "k_profile_scope: no hotend of the rack is known to feed ams_id {ams_id}, so the \
                 nozzle cannot be determined from the slot"
            ))
        })?;
    require_present(inputs, nozzle)?;
    Ok(nozzle)
}

/// Refuses a hotend `exist` reports absent, as BambuStudio's `DevNozzle::IsEmpty` does.
fn require_present(inputs: &ScopeInputs<'_>, nozzle: &NozzleInfo) -> Result<(), Error> {
    let present = inputs
        .device
        .and_then(|device| device.nozzle.as_ref())
        .and_then(|collection| collection.is_present(nozzle))
        // `DevNozzle::m_is_exist` defaults to present when the push omits `exist`.
        .unwrap_or(true);
    if present {
        Ok(())
    } else {
        Err(state(format!(
            "k_profile_scope: the hotend at nozzle id {} is reported absent, so the slot feeds no \
             nozzle",
            nozzle.id
        )))
    }
}

/// The wire string for a nozzle's diameter, `setprecision(1)`, or an error for an unknown one.
fn diameter_of(nozzle: &NozzleInfo) -> Result<String, Error> {
    format_diameter(nozzle.diameter)
}

fn legacy_diameter(text: Option<&str>) -> Result<String, Error> {
    format_diameter(text.and_then(|text| text.trim().parse::<f32>().ok()))
}

/// Formats `diameter` as BambuStudio's `slot_nozzle_diameter_str` does, refusing a missing or non-positive one.
fn format_diameter(diameter: Option<f32>) -> Result<String, Error> {
    match diameter {
        Some(diameter) if diameter.is_finite() && diameter > 0.0 => Ok(format!("{diameter:.1}")),
        _ => Err(state(
            "k_profile_scope: the nozzle's diameter is unknown or zero; poll telemetry first"
                .to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ams(json: &str) -> AmsStatusReport {
        serde_json::from_str(json).expect("ams report parses")
    }

    fn device(json: &str) -> DeviceTelemetry {
        serde_json::from_str(json).expect("device parses")
    }

    const LOADED_TRAY: &str = r#"{"id":"1","tray_info_idx":"GFA01","tray_type":"PLA","state":11}"#;

    fn unit(info: Option<&str>) -> AmsStatusReport {
        let info = info.map_or_else(String::new, |info| format!(r#""info":"{info}","#));
        ams(&format!(
            r#"{{"ams":[{{"id":"0",{info}"tray":[{LOADED_TRAY}]}}]}}"#
        ))
    }

    fn inputs<'a>(report: &'a AmsStatusReport, layout: NozzleLayout) -> ScopeInputs<'a> {
        ScopeInputs {
            ams_id: 0,
            external: false,
            tray: report.tray(0, 1),
            any_tray_report: true,
            ams: Some(report),
            device: None,
            legacy_diameter: None,
            layout,
            rack_supported: Some(false),
            filament_switch: Some(false),
        }
    }

    const H2D_DEVICE: &str = r#"{
        "extruder":{"state":530,"info":[{"id":0,"hnow":0},{"id":1,"hnow":1}]},
        "nozzle":{"exist":3,"info":[
            {"id":0,"diameter":0.4,"type":"HS00"},
            {"id":1,"diameter":0.6,"type":"HH01"}]}}"#;

    #[test]
    fn test_dual_nozzle_slot_resolves_per_extruder() {
        let dev = device(H2D_DEVICE);
        // info 0x...001: extruder 1 (deputy).
        let left = unit(Some("101"));
        let mut i = inputs(&left, NozzleLayout::Dual);
        i.device = Some(&dev);
        let scope = resolve(&i).unwrap();
        assert_eq!(scope.filament_id, "GFA01");
        assert_eq!(scope.nozzle_diameter, "0.6");
        assert_eq!(scope.extruder_id, Some(1));
        assert_eq!(scope.nozzle_flow, Some(NozzleFlow::HighFlow));

        let right = unit(Some("001"));
        let mut i = inputs(&right, NozzleLayout::Dual);
        i.device = Some(&dev);
        let scope = resolve(&i).unwrap();
        assert_eq!(scope.nozzle_diameter, "0.4");
        assert_eq!(scope.extruder_id, Some(0));
        assert_eq!(scope.nozzle_flow, Some(NozzleFlow::Standard));
    }

    #[test]
    fn test_single_nozzle_legacy_field() {
        let report = unit(None);
        let mut i = inputs(&report, NozzleLayout::Single);
        i.legacy_diameter = Some("0.4");
        let scope = resolve(&i).unwrap();
        assert_eq!(scope.nozzle_diameter, "0.4");
        assert_eq!(scope.extruder_id, None);
        assert_eq!(scope.nozzle_flow, None);
    }

    #[test]
    fn test_single_nozzle_per_nozzle_entries_only() {
        let dev = device(r#"{"nozzle":{"info":[{"id":0,"diameter":0.2,"type":"HS00"}]}}"#);
        let report = unit(None);
        let mut i = inputs(&report, NozzleLayout::Single);
        i.device = Some(&dev);
        let scope = resolve(&i).unwrap();
        assert_eq!(scope.nozzle_diameter, "0.2");
        assert_eq!(scope.extruder_id, None);
    }

    #[test]
    fn test_unknown_or_zero_diameter_is_an_error() {
        let report = unit(None);
        for legacy in ["0", "0.0", "n/a"] {
            let mut i = inputs(&report, NozzleLayout::Single);
            i.legacy_diameter = Some(legacy);
            assert!(
                matches!(resolve(&i), Err(Error::InvalidState(_))),
                "{legacy}"
            );
        }
        let i = inputs(&report, NozzleLayout::Single);
        assert!(matches!(resolve(&i), Err(Error::InvalidState(_))));
    }

    #[test]
    fn test_switch_routed_unit_is_an_error() {
        let dev = device(H2D_DEVICE);
        // Extruder 0xE, bind_switch_in 1 (In-A), switch installed: both extruders.
        let report = unit(Some("1000E01"));
        let mut i = inputs(&report, NozzleLayout::Dual);
        i.device = Some(&dev);
        i.filament_switch = Some(true);
        let err = resolve(&i).unwrap_err();
        assert!(format!("{err:?}").contains("Filament Track"), "{err:?}");

        // Without a switch the same `0xE` binds nothing: also an error.
        i.filament_switch = Some(false);
        assert!(resolve(&i).is_err());
        // Before any `aux` it cannot be told apart.
        i.filament_switch = None;
        assert!(resolve(&i).is_err());
    }

    #[test]
    fn test_external_spool_main_and_deputy() {
        let dev = device(H2D_DEVICE);
        let vt: AmsTray =
            serde_json::from_str(r#"{"id":"254","tray_info_idx":"GFB00","tray_type":"PETG"}"#)
                .unwrap();
        let report = unit(None);
        let mut i = inputs(&report, NozzleLayout::Dual);
        i.ams_id = 254;
        i.external = true;
        i.tray = Some(&vt);
        i.device = Some(&dev);
        let scope = resolve(&i).unwrap();
        assert_eq!(scope.nozzle_diameter, "0.6");
        assert_eq!(scope.extruder_id, Some(1));
        i.ams_id = 255;
        let scope = resolve(&i).unwrap();
        assert_eq!(scope.nozzle_diameter, "0.4");
        assert_eq!(scope.extruder_id, Some(0));
    }

    #[test]
    fn test_empty_slot_and_no_report() {
        let report = unit(None);
        let mut i = inputs(&report, NozzleLayout::Single);
        i.legacy_diameter = Some("0.4");
        i.tray = None;
        assert!(matches!(resolve(&i), Err(Error::InvalidState(m)) if m.contains("empty slot")));
        i.any_tray_report = false;
        assert!(matches!(resolve(&i), Err(Error::InvalidState(m)) if m.contains("poll")));

        let blank = ams(r#"{"ams":[{"id":"0","tray":[{"id":"1","tray_info_idx":""}]}]}"#);
        let mut i = inputs(&blank, NozzleLayout::Single);
        i.legacy_diameter = Some("0.4");
        assert!(resolve(&i).is_err());
    }

    #[test]
    fn test_hotend_rack_that_is_not_direct_is_an_error() {
        let dev = device(
            r#"{"holder":{"info":0,"stat":0},
                "nozzle":{"info":[{"id":0,"diameter":0.4,"type":"HS00"}]}}"#,
        );
        let report = unit(Some("001"));
        let layout = NozzleLayout::Rack {
            docks: 6,
            fixed_hotend: true,
        };
        let mut i = inputs(&report, layout);
        i.device = Some(&dev);
        i.rack_supported = Some(true);
        assert!(matches!(resolve(&i), Err(Error::InvalidState(m)) if m.contains("not directly")));
        // `fun` unseen on a rack model.
        i.rack_supported = None;
        assert!(resolve(&i).is_err());
    }

    #[test]
    fn test_directly_connected_rack_names_the_hotend() {
        let dev = device(
            r#"{"holder":{"info2":2},
                "nozzle":{"exist":196608,"info":[
                    {"id":16,"addr_id":0,"diameter":0.4,"type":"HS00","bind_ams":[0]},
                    {"id":17,"addr_id":1,"diameter":0.6,"type":"HH01","bind_ams":[]}]}}"#,
        );
        let report = unit(Some("00E"));
        let layout = NozzleLayout::Rack {
            docks: 9,
            fixed_hotend: false,
        };
        let mut i = inputs(&report, layout);
        i.device = Some(&dev);
        i.rack_supported = Some(true);
        let scope = resolve(&i).unwrap();
        assert_eq!(scope.nozzle_diameter, "0.4");
        assert_eq!(scope.extruder_id, None);

        // An external input is `255 - id`: input 254 is dock 1.
        let vt: AmsTray =
            serde_json::from_str(r#"{"id":"254","tray_info_idx":"GFB00","tray_type":"PETG"}"#)
                .unwrap();
        i.ams_id = 254;
        i.external = true;
        i.tray = Some(&vt);
        assert_eq!(resolve(&i).unwrap().nozzle_diameter, "0.6");
    }
}
