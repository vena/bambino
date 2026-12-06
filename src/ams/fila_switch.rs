//! Whether a filament load must name its hotend, decided from the Filament Track Switch.
//!
//! Follows BambuStudio's load path (`StatusPanel::on_ams_load_curr`, and `command_load` in
//! `DeviceWeb/.../AmsControlWeb/ViewModelActions.cpp`). With a switch installed, every load
//! asks which hotend to feed, external spools included. If the switch is not ready
//! (`DevFilaSwitch::IsReady`, `DevFilaSwitch.cpp`), the load is refused. Unloads never carry
//! `extruder_id`. bambuddy's `ams_load_filament` and `ams_unload_filament` (`bambu_mqtt.py`)
//! do the same, tested on an H2C with the switch fitted.

use crate::types::telemetry::{AmsStatusReport, AmsUnit};

/// What a filament load needs as its `extruder_id`, from the Filament Track Switch's state.
///
/// Returned by
/// [`PrinterClient::load_extruder_requirement`](crate::client::PrinterClient::load_extruder_requirement).
/// It applies to every load address, external spools included, and never to an unload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadExtruderRequirement {
    /// No Filament Track Switch is installed. The firmware derives the hotend from the AMS's
    /// own extruder binding, so pass `extruder_id: None`.
    Derived,
    /// A switch is installed and set up, and any AMS can reach either hotend through it.
    /// The firmware discards a load that does not name the hotend, so pass `Some(0)`
    /// (right/main) or `Some(1)` (left/deputy).
    Required,
    /// A switch is installed, but at least one AMS is not bound to one of its inlets.
    ///
    /// The firmware cannot route a load until the switch is set up on the printer, so every
    /// load is refused. This mirrors BambuStudio, which refuses with "The Filament Track
    /// Switch has not been setup. Please setup on printer."
    SwitchNotSetUp,
    /// Not known yet. No `print.aux` has been seen, or a switch is reported but no AMS
    /// report has arrived. Poll telemetry and ask again.
    Unknown,
}

/// Decides the requirement from the switch's installed state and the cached AMS report.
///
/// `switch_installed` is `print.aux` bit 29, `None` before any `aux`. "Ready" is BambuStudio's
/// `DevFilaSwitch::IsReady`: every unit must have a switcher position, which `ParseAmsInfo`
/// (`DevFilaSystem.cpp`) sets only for a unit reporting extruder `0xE` with a `bind_switch_in`
/// of `0` or `1`. A unit without `info` has none. An empty unit list is ready, as in
/// BambuStudio.
pub(crate) fn load_extruder_requirement(
    switch_installed: Option<bool>,
    ams: Option<&AmsStatusReport>,
) -> LoadExtruderRequirement {
    match switch_installed {
        None => LoadExtruderRequirement::Unknown,
        Some(false) => LoadExtruderRequirement::Derived,
        Some(true) => match ams {
            None => LoadExtruderRequirement::Unknown,
            Some(report) if report.units().iter().all(is_bound_to_switch_inlet) => {
                LoadExtruderRequirement::Required
            }
            Some(_) => LoadExtruderRequirement::SwitchNotSetUp,
        },
    }
}

/// Whether `unit` reaches the hotends through a switch inlet: extruder `0xE` with a valid inlet.
fn is_bound_to_switch_inlet(unit: &AmsUnit) -> bool {
    unit.has_unfixed_extruder() && unit.filament_switch_inlet().is_some()
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "std"))]
    use alloc::format;

    use super::*;

    fn report(json: &str) -> AmsStatusReport {
        serde_json::from_str(json).expect("AMS report parses")
    }

    /// Extruder `0xE`, `bind_switch_in` `1` (In-A).
    const BOUND_IN_A: &str = r#"{"id":"0","info":"1000E01"}"#;
    /// Extruder `0xE`, `bind_switch_in` `0` (In-B).
    const BOUND_IN_B: &str = r#"{"id":"1","info":"E01"}"#;
    /// Extruder `0xE`, `bind_switch_in` `0xF`: not bound to an inlet.
    const UNBOUND: &str = r#"{"id":"1","info":"F000E01"}"#;
    /// Wired to extruder `0`: no switcher position.
    const FIXED: &str = r#"{"id":"1","info":"001"}"#;
    /// No `info` at all.
    const NO_INFO: &str = r#"{"id":"1"}"#;

    fn units(units: &[&str]) -> AmsStatusReport {
        report(&format!(r#"{{"ams":[{}]}}"#, units.join(",")))
    }

    #[test]
    fn test_no_aux_is_unknown() {
        let ams = units(&[BOUND_IN_A]);
        assert_eq!(
            load_extruder_requirement(None, Some(&ams)),
            LoadExtruderRequirement::Unknown
        );
    }

    #[test]
    fn test_no_switch_is_derived_whatever_the_units_report() {
        let ams = units(&[UNBOUND, FIXED]);
        assert_eq!(
            load_extruder_requirement(Some(false), Some(&ams)),
            LoadExtruderRequirement::Derived
        );
        assert_eq!(
            load_extruder_requirement(Some(false), None),
            LoadExtruderRequirement::Derived
        );
    }

    #[test]
    fn test_switch_without_an_ams_report_is_unknown() {
        assert_eq!(
            load_extruder_requirement(Some(true), None),
            LoadExtruderRequirement::Unknown
        );
    }

    #[test]
    fn test_switch_with_every_unit_on_an_inlet_is_required() {
        let ams = units(&[BOUND_IN_A, BOUND_IN_B]);
        assert_eq!(
            load_extruder_requirement(Some(true), Some(&ams)),
            LoadExtruderRequirement::Required
        );
    }

    #[test]
    fn test_switch_with_no_units_is_required() {
        assert_eq!(
            load_extruder_requirement(Some(true), Some(&units(&[]))),
            LoadExtruderRequirement::Required
        );
    }

    #[test]
    fn test_switch_with_any_unit_off_an_inlet_is_not_set_up() {
        for other in [UNBOUND, FIXED, NO_INFO] {
            let ams = units(&[BOUND_IN_A, other]);
            assert_eq!(
                load_extruder_requirement(Some(true), Some(&ams)),
                LoadExtruderRequirement::SwitchNotSetUp,
                "{other}"
            );
        }
    }
}
