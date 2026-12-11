//! # Checking a mapping against the plate's materials
//!
//! A mapping that feeds a filament from a tray of another material makes the printer run G-code
//! sliced for one material with another. [`PrinterClient::check_ams_mapping`] compares a job's
//! mapping with the plate's filaments and the cached AMS report and returns a [`MappingFinding`]
//! per problem; [`PrintJobConfig::require_matching_materials`] makes `start_print` refuse on the
//! blocking ones.
//!
//! The rules follow BambuStudio:
//!
//! - **An AMS tray** must hold the file's material. `AmsMapingPopup::on_left_down` and
//!   `is_match_material` (`AmsMappingPopup.cpp`) refuse to pick a tray whose `filament_type`
//!   isn't the file filament's (an exact string compare), and always refuse an empty one. A
//!   mismatch, an empty tray, a tray the report doesn't have and an unmapped filament are
//!   *blocking*.
//! - **An external spool** is checked as `SelectMachineDialog`'s confirm step does
//!   (`SelectMachine.cpp`): a spool whose type differs from the file's, and a spool that
//!   several `tray_info_idx` classes were mapped to, are confirmations in Studio and *warnings*
//!   here. A spool reporting no type gives no finding.
//! - **A flat `ams_mapping` channel** is resolved to a tray where it names one; see
//!   [`resolve_flat_channel`].
//!
//! The file's type is compared with the tray's folded by `tray_filament_type`
//! (`Sup.PLA` is `PLA-S`), as [`derive_ams_mapping`](super::derive_ams_mapping) does.
//!
//! [`PrinterClient::check_ams_mapping`]: crate::client::PrinterClient::check_ams_mapping
//! [`PrintJobConfig::require_matching_materials`]: crate::mqtt::PrintJobConfig::require_matching_materials

#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::auto_map::tray_filament_type;
use super::ids::{
    AMS_3H_SLOTS, AMS_3H_TRAY_BASE, AMS_3H_UNIT_ID, AMS_3P_SLOTS, AMS_3P_TRAY_BASE, AMS_3P_UNIT_ID,
    AMS_EXTERNAL_INPUT_ID_MIN, AMS_EXTERNAL_SPOOL_DEPUTY_ID, AMS_EXTERNAL_SPOOL_MAIN_ID,
    AMS_HT_ID_MAX, AMS_HT_ID_MIN, AMS_LITE_ON_A2L_NORMALIZED_ID, AMS_LITE_ON_A2L_PHYSICAL_ID,
    AMS_MAX_STANDARD_ID, AMS_SLOTS_PER_UNIT, is_ams_lite_on_a2l_id, is_external_entry_id,
    normalize_ams_unit_id,
};
use super::mapping::AmsMapping2Entry;
use crate::ftps::project::{PlateFilament, PlateFilaments};
use crate::mqtt::AmsSource;
use crate::quirks::ModelQuirks;
use crate::types::telemetry::{AmsStatusReport, AmsTray};

/// How many flat channels the standard units take: `0..=15`.
const STANDARD_CHANNELS: u8 = (AMS_MAX_STANDARD_ID + 1) * AMS_SLOTS_PER_UNIT;

/// One problem a mapping has with one filament of the plate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingFinding {
    /// The filament, 1-based, as [`PlateFilament::id`] numbers it.
    pub filament_id: u32,
    /// What is wrong with its mapping.
    pub issue: MappingIssue,
}

/// What is wrong with a filament's mapping.
///
/// [`is_blocking`](Self::is_blocking) separates what BambuStudio refuses from what it asks the
/// user to confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MappingIssue {
    /// The filament is mapped to nothing. Blocking.
    Unmapped,
    /// The mapping names a unit and slot (or external spool) the last report doesn't have. Blocking.
    TrayNotReported {
        /// The mapped location.
        entry: AmsMapping2Entry,
    },
    /// The mapped AMS tray holds no filament. Blocking.
    EmptyTray {
        /// The mapped location.
        entry: AmsMapping2Entry,
    },
    /// The mapped AMS tray holds another material than the file's. Blocking.
    MaterialDiffers {
        /// The mapped location.
        entry: AmsMapping2Entry,
        /// The file's material.
        file: String,
        /// The tray's material, folded as `derive_ams_mapping` folds it.
        tray: String,
    },
    /// The mapped external spool's type differs from the file's. A warning.
    ExternalSpoolMaterialDiffers {
        /// The mapped external spool.
        entry: AmsMapping2Entry,
        /// The file's material.
        file: String,
        /// The spool's material, folded as `derive_ams_mapping` folds it.
        spool: String,
    },
    /// Filaments of more than one `tray_info_idx` are mapped to this external spool. A warning.
    ExternalSpoolShared {
        /// The shared external spool.
        entry: AmsMapping2Entry,
    },
    /// A flat `ams_mapping` channel that can't be resolved to one tray, so it wasn't checked. A warning.
    FlatChannelUnresolved {
        /// The channel.
        channel: i32,
    },
}

impl MappingIssue {
    /// Returns true when BambuStudio would refuse the send over this, false when it only asks the user to confirm or the check couldn't tell.
    #[must_use]
    pub fn is_blocking(&self) -> bool {
        match self {
            MappingIssue::Unmapped
            | MappingIssue::TrayNotReported { .. }
            | MappingIssue::EmptyTray { .. }
            | MappingIssue::MaterialDiffers { .. } => true,
            MappingIssue::ExternalSpoolMaterialDiffers { .. }
            | MappingIssue::ExternalSpoolShared { .. }
            | MappingIssue::FlatChannelUnresolved { .. } => false,
        }
    }
}

/// Writes where an entry points, such as `AMS 0 slot 1` or `external spool 255`.
fn write_location(f: &mut core::fmt::Formatter<'_>, entry: &AmsMapping2Entry) -> core::fmt::Result {
    if is_external_entry_id(entry.ams_id) {
        write!(f, "external spool {}", entry.ams_id)
    } else if is_ams_lite_on_a2l_id(entry.ams_id) {
        write!(f, "AMS Lite on an A2L slot {}", entry.slot_id)
    } else {
        write!(f, "AMS {} slot {}", entry.ams_id, entry.slot_id)
    }
}

impl core::fmt::Display for MappingFinding {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "filament {}: ", self.filament_id)?;
        match &self.issue {
            MappingIssue::Unmapped => f.write_str("mapped to no tray"),
            MappingIssue::TrayNotReported { entry } => {
                f.write_str("mapped to ")?;
                write_location(f, entry)?;
                f.write_str(", which the printer hasn't reported")
            }
            MappingIssue::EmptyTray { entry } => {
                f.write_str("mapped to ")?;
                write_location(f, entry)?;
                f.write_str(", which is empty")
            }
            MappingIssue::MaterialDiffers { entry, file, tray } => {
                write!(f, "{file} mapped to ")?;
                write_location(f, entry)?;
                write!(f, ", which holds {tray}")
            }
            MappingIssue::ExternalSpoolMaterialDiffers { entry, file, spool } => {
                write!(f, "{file} mapped to ")?;
                write_location(f, entry)?;
                write!(f, ", which is set to {spool}")
            }
            MappingIssue::ExternalSpoolShared { entry } => {
                f.write_str("mapped to ")?;
                write_location(f, entry)?;
                f.write_str(", which filaments of other kinds are mapped to as well")
            }
            MappingIssue::FlatChannelUnresolved { channel } => {
                write!(f, "flat channel {channel} can't be matched to one tray")
            }
        }
    }
}

/// The external spools a check can look up: the single-nozzle printer's `vt_tray`, or an IDEX or rack printer's `vir_slot` list.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ExternalSpools<'a> {
    /// A single-nozzle printer's one spool (`vt_tray`), whichever external id is mapped.
    Single(Option<&'a AmsTray>),
    /// The `vir_slot` trays, each found by its `id`.
    PerId(&'a [AmsTray]),
}

impl<'a> ExternalSpools<'a> {
    /// The spool for external id `id`, or `None` when the printer hasn't reported it.
    fn spool(&self, id: u8) -> Option<&'a AmsTray> {
        match self {
            ExternalSpools::Single(tray) => *tray,
            ExternalSpools::PerId(trays) => trays
                .iter()
                .find(|tray| tray.id.trim().parse::<u8>().ok() == Some(id)),
        }
    }
}

/// Resolves a flat `ams_mapping` channel (not `-1`) to the location it encodes, or `None` where it names no single tray.
///
/// The inverse of [`flat_channel_id_for_entry`](super::mapping::flat_channel_id_for_entry) for
/// every unit kind, which it round-trips with:
///
/// - `0..=15` is standard unit `c / 4`, slot `c % 4`, except `0..=3` when the report holds an
///   AMS Lite on an A2L (`has_ams_lite`): that is then the AMS Lite's local slot `c`, unless
///   standard unit 0 is reported too (`has_standard_unit_0`), when the channel is ambiguous and
///   `None`;
/// - `28..=36` is the AMS 3H's slot `c - 28`, `37..=43` the AMS 3P's slot `c - 37`;
/// - `128..=135` is the AMS-HT unit `c`;
/// - `247..=253` is the rack external input `c`.
///
/// The AMS Lite comes back under its wire id `16`, as `to_mapping2_entry` writes it. Anything
/// else, including `254`/`255`, is `None`.
pub(crate) fn resolve_flat_channel(
    channel: i32,
    has_ams_lite: bool,
    has_standard_unit_0: bool,
) -> Option<AmsMapping2Entry> {
    let c = u8::try_from(channel).ok()?;
    let entry = |ams_id: u8, slot_id: u8| Some(AmsMapping2Entry { ams_id, slot_id });
    if c < AMS_SLOTS_PER_UNIT && has_ams_lite {
        return if has_standard_unit_0 {
            None
        } else {
            entry(AMS_LITE_ON_A2L_PHYSICAL_ID, c)
        };
    }
    if c < STANDARD_CHANNELS {
        entry(c / AMS_SLOTS_PER_UNIT, c % AMS_SLOTS_PER_UNIT)
    } else if (AMS_3H_TRAY_BASE..AMS_3H_TRAY_BASE + AMS_3H_SLOTS).contains(&c) {
        entry(AMS_3H_UNIT_ID, c - AMS_3H_TRAY_BASE)
    } else if (AMS_3P_TRAY_BASE..AMS_3P_TRAY_BASE + AMS_3P_SLOTS).contains(&c) {
        entry(AMS_3P_UNIT_ID, c - AMS_3P_TRAY_BASE)
    } else if (AMS_HT_ID_MIN..=AMS_HT_ID_MAX).contains(&c)
        || (AMS_EXTERNAL_INPUT_ID_MIN..AMS_EXTERNAL_SPOOL_DEPUTY_ID).contains(&c)
    {
        // An AMS-HT unit or a rack external input: the channel is the unit's own id, slot 0.
        entry(c, 0)
    } else {
        None
    }
}

/// Where a filament's mapping index points.
enum Resolved {
    /// Mapped to nothing.
    Unmapped,
    /// Mapped to a location.
    Entry(AmsMapping2Entry),
    /// A flat channel that names no single tray.
    Unresolved(i32),
}

/// Reads filament `index`'s (0-based) routing out of `source`.
fn resolve(
    index: usize,
    source: Option<&AmsSource>,
    external_chosen: bool,
    single_nozzle: bool,
    ams: &AmsStatusReport,
    quirks: &ModelQuirks,
) -> Resolved {
    match source {
        None if external_chosen && single_nozzle => Resolved::Entry(AmsMapping2Entry {
            ams_id: AMS_EXTERNAL_SPOOL_MAIN_ID,
            slot_id: 0,
        }),
        None => Resolved::Unmapped,
        Some(AmsSource::Structured(entries)) => match entries.get(index) {
            Some(entry) if *entry != AmsMapping2Entry::UNMAPPED => Resolved::Entry(entry.clone()),
            _ => Resolved::Unmapped,
        },
        Some(AmsSource::Flat(channels)) => match channels.get(index) {
            None | Some(-1) => Resolved::Unmapped,
            Some(&channel) => match resolve_flat_channel(
                channel,
                ams.unit(AMS_LITE_ON_A2L_NORMALIZED_ID).is_some(),
                ams.unit(0).is_some(),
            ) {
                // A rack input this model doesn't have goes out as `-1`
                // (`ProjectFileRequest::from_config`), so the filament is unmapped on the wire.
                Some(entry)
                    if is_external_entry_id(entry.ams_id)
                        && !quirks.is_external_spool_id(entry.ams_id) =>
                {
                    Resolved::Unmapped
                }
                Some(entry) => Resolved::Entry(entry),
                None => Resolved::Unresolved(channel),
            },
        },
    }
}

/// The type of an external spool or AMS tray as the check compares it, `None` for a tray with no material.
fn folded_type(tray: &AmsTray) -> Option<String> {
    let material = tray.material()?;
    Some(tray_filament_type(
        material,
        tray.tray_info_idx.as_deref().unwrap_or(""),
    ))
}

/// Compares a mapping with the plate's filaments and the cached trays, returning every finding.
///
/// `source` is the job's `config.ams`; `external_chosen` is whether `external_spool()` was
/// chosen, which matters only while `source` is `None`. Filament `N` (1-based) uses mapping
/// index `N - 1`, and only the filaments in `filaments.filaments` are checked.
///
/// **A job with no mapping that chose the external spool** is every filament on the single
/// nozzle's `vt_tray`. On a printer with more than one nozzle no spool is named, so it returns
/// no findings. With no mapping and no choice every filament is [`MappingIssue::Unmapped`].
pub(crate) fn check_filament_mapping(
    filaments: &PlateFilaments,
    source: Option<&AmsSource>,
    external_chosen: bool,
    ams: &AmsStatusReport,
    external: &ExternalSpools<'_>,
    quirks: &ModelQuirks,
) -> Vec<MappingFinding> {
    let single_nozzle = quirks.physical_nozzle_count() == 1;
    if source.is_none() && external_chosen && !single_nozzle {
        return Vec::new();
    }
    let routed: Vec<(&PlateFilament, Resolved)> = filaments
        .filaments
        .iter()
        .map(|filament| {
            // Id 0 is no project filament: an index past any mapping reads as unmapped.
            let index = filament
                .id
                .checked_sub(1)
                .and_then(|i| usize::try_from(i).ok())
                .unwrap_or(usize::MAX);
            (
                filament,
                resolve(index, source, external_chosen, single_nozzle, ams, quirks),
            )
        })
        .collect();

    let mut findings = Vec::new();
    for (filament, resolved) in &routed {
        let mut found = |issue| {
            findings.push(MappingFinding {
                filament_id: filament.id,
                issue,
            });
        };
        let entry = match resolved {
            Resolved::Unmapped => {
                found(MappingIssue::Unmapped);
                continue;
            }
            Resolved::Unresolved(channel) => {
                found(MappingIssue::FlatChannelUnresolved { channel: *channel });
                continue;
            }
            Resolved::Entry(entry) => entry,
        };
        if quirks.is_external_spool_id(entry.ams_id) {
            let Some(spool) = external.spool(entry.ams_id) else {
                found(MappingIssue::TrayNotReported {
                    entry: entry.clone(),
                });
                continue;
            };
            let shared = routed.iter().any(|(other, other_resolved)| {
                matches!(other_resolved, Resolved::Entry(other_entry)
                    if other_entry.ams_id == entry.ams_id
                        && other.tray_info_idx != filament.tray_info_idx)
            });
            if shared {
                found(MappingIssue::ExternalSpoolShared {
                    entry: entry.clone(),
                });
            } else if let Some(spool_type) = folded_type(spool)
                && spool_type != filament.filament_type
            {
                found(MappingIssue::ExternalSpoolMaterialDiffers {
                    entry: entry.clone(),
                    file: filament.filament_type.clone(),
                    spool: spool_type,
                });
            }
            continue;
        }
        let unit_id = normalize_ams_unit_id(entry.ams_id);
        let Some(tray) = ams.tray(unit_id, entry.slot_id) else {
            found(MappingIssue::TrayNotReported {
                entry: entry.clone(),
            });
            continue;
        };
        let tray_type = if tray.is_loaded(unit_id) {
            folded_type(tray)
        } else {
            None
        };
        match tray_type {
            None => found(MappingIssue::EmptyTray {
                entry: entry.clone(),
            }),
            Some(tray_type) if tray_type != filament.filament_type => {
                found(MappingIssue::MaterialDiffers {
                    entry: entry.clone(),
                    file: filament.filament_type.clone(),
                    tray: tray_type,
                });
            }
            Some(_) => {}
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "std"))]
    use alloc::string::ToString;
    #[cfg(not(feature = "std"))]
    use alloc::vec;
    #[cfg(not(feature = "std"))]
    use alloc::vec::Vec;

    use super::*;
    use crate::ams::ids::{AMS_3H_UNIT_ID, AMS_3P_UNIT_ID};
    use crate::ams::mapping::{MaterialSource, flat_channel_id_for_entry};
    use crate::models::PrinterModel;
    use crate::types::telemetry::AmsUnit;

    fn tray(slot: u8, tray_type: &str, info_idx: &str) -> AmsTray {
        AmsTray {
            id: slot.to_string(),
            tray_type: Some(tray_type.into()),
            tray_info_idx: Some(info_idx.into()),
            ..AmsTray::default()
        }
    }

    fn empty_tray(slot: u8) -> AmsTray {
        AmsTray {
            id: slot.to_string(),
            tray_type: Some(String::new()),
            ..AmsTray::default()
        }
    }

    fn unit(id: u8, trays: Vec<AmsTray>) -> AmsUnit {
        AmsUnit {
            id: id.to_string(),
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

    fn filament(id: u32, filament_type: &str, idx: &str) -> PlateFilament {
        PlateFilament {
            id,
            filament_type: filament_type.into(),
            color: "#FFFFFF".into(),
            tray_info_idx: idx.into(),
            nozzle_diameter: None,
            nozzle_volume_type: None,
            nozzle_groups: Vec::new(),
        }
    }

    fn plate(filaments: Vec<PlateFilament>) -> PlateFilaments {
        PlateFilaments {
            plate: 1,
            filaments,
            filament_maps: None,
            printer_model_id: None,
            dynamic_nozzle_map: false,
            nozzles: Vec::new(),
        }
    }

    fn entry(ams_id: u8, slot_id: u8) -> AmsMapping2Entry {
        AmsMapping2Entry { ams_id, slot_id }
    }

    fn structured(entries: Vec<AmsMapping2Entry>) -> AmsSource {
        AmsSource::Structured(entries)
    }

    /// Runs the check on a P1S, a single-nozzle printer, with no external spool reported.
    fn check(
        filaments: &PlateFilaments,
        source: Option<&AmsSource>,
        ams: &AmsStatusReport,
    ) -> Vec<MappingFinding> {
        check_filament_mapping(
            filaments,
            source,
            false,
            ams,
            &ExternalSpools::Single(None),
            PrinterModel::P1S.quirks(),
        )
    }

    fn issues(findings: &[MappingFinding]) -> Vec<(u32, &MappingIssue)> {
        findings.iter().map(|f| (f.filament_id, &f.issue)).collect()
    }

    #[test]
    fn test_matching_material_has_no_finding() {
        let ams = report(vec![unit(0, vec![tray(0, "PLA", "GFA00")])]);
        let plate = plate(vec![filament(1, "PLA", "GFA00")]);
        let source = structured(vec![entry(0, 0)]);
        assert!(check(&plate, Some(&source), &ams).is_empty());
    }

    #[test]
    fn test_ams_material_mismatch_is_blocking() {
        let ams = report(vec![unit(
            0,
            vec![tray(0, "PLA", "GFA00"), tray(1, "PLA", "GFA00")],
        )]);
        let plate = plate(vec![
            filament(1, "PLA", "GFA00"),
            filament(2, "PETG", "GFG00"),
        ]);
        let source = structured(vec![entry(0, 0), entry(0, 1)]);
        let findings = check(&plate, Some(&source), &ams);
        assert_eq!(
            findings,
            [MappingFinding {
                filament_id: 2,
                issue: MappingIssue::MaterialDiffers {
                    entry: entry(0, 1),
                    file: "PETG".into(),
                    tray: "PLA".into(),
                },
            }]
        );
        assert!(findings[0].issue.is_blocking());
        assert_eq!(
            findings[0].to_string(),
            "filament 2: PETG mapped to AMS 0 slot 1, which holds PLA"
        );
    }

    #[test]
    fn test_empty_tray_is_blocking() {
        let ams = report(vec![unit(0, vec![empty_tray(0)])]);
        let plate = plate(vec![filament(1, "PLA", "GFA00")]);
        let source = structured(vec![entry(0, 0)]);
        let findings = check(&plate, Some(&source), &ams);
        assert_eq!(
            issues(&findings),
            [(1, &MappingIssue::EmptyTray { entry: entry(0, 0) })]
        );
        assert!(findings[0].issue.is_blocking());
    }

    #[test]
    fn test_unreported_tray_is_blocking() {
        let ams = report(vec![unit(0, vec![tray(0, "PLA", "GFA00")])]);
        let plate = plate(vec![filament(1, "PLA", "GFA00")]);
        for missing in [entry(0, 3), entry(1, 0)] {
            let source = structured(vec![missing.clone()]);
            let findings = check(&plate, Some(&source), &ams);
            assert_eq!(
                issues(&findings),
                [(1, &MappingIssue::TrayNotReported { entry: missing })]
            );
            assert!(findings[0].issue.is_blocking());
        }
    }

    #[test]
    fn test_unmapped_used_filament_is_blocking_and_unused_index_is_ignored() {
        let ams = report(vec![unit(0, vec![tray(0, "PLA", "GFA00")])]);
        // The plate uses filament 1 and 3; index 1 (filament 2) is unused and unmapped.
        let plate = plate(vec![
            filament(1, "PLA", "GFA00"),
            filament(3, "PLA", "GFA00"),
        ]);
        let source = structured(vec![
            entry(0, 0),
            AmsMapping2Entry::UNMAPPED,
            AmsMapping2Entry::UNMAPPED,
        ]);
        let findings = check(&plate, Some(&source), &ams);
        assert_eq!(issues(&findings), [(3, &MappingIssue::Unmapped)]);
        assert!(findings[0].issue.is_blocking());

        // A mapping shorter than the filament id is unmapped too.
        let short = structured(vec![entry(0, 0)]);
        assert_eq!(
            issues(&check(&plate, Some(&short), &ams)),
            [(3, &MappingIssue::Unmapped)]
        );
    }

    #[test]
    fn test_support_material_folds_before_comparing() {
        let ams = report(vec![unit(0, vec![tray(0, "Sup.PLA", "GFS00")])]);
        let source = structured(vec![entry(0, 0)]);
        assert!(check(&plate(vec![filament(1, "PLA-S", "")]), Some(&source), &ams).is_empty());
        let findings = check(&plate(vec![filament(1, "PLA", "")]), Some(&source), &ams);
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn test_ams_lite_on_a2l_is_found_under_both_spellings() {
        let ams = report(vec![unit(
            AMS_LITE_ON_A2L_NORMALIZED_ID,
            vec![tray(2, "PETG", "GFG00")],
        )]);
        let plate = plate(vec![filament(1, "PETG", "GFG00")]);
        for id in [AMS_LITE_ON_A2L_PHYSICAL_ID, AMS_LITE_ON_A2L_NORMALIZED_ID] {
            let source = structured(vec![entry(id, 2)]);
            assert!(check(&plate, Some(&source), &ams).is_empty(), "{id}");
            let wrong = structured(vec![entry(id, 1)]);
            assert_eq!(
                issues(&check(&plate, Some(&wrong), &ams)),
                [(
                    1,
                    &MappingIssue::TrayNotReported {
                        entry: entry(id, 1)
                    }
                )],
                "{id}"
            );
        }
    }

    fn spool(id: &str, tray_type: &str, info_idx: &str) -> AmsTray {
        AmsTray {
            id: id.into(),
            tray_type: Some(tray_type.into()),
            tray_info_idx: Some(info_idx.into()),
            ..AmsTray::default()
        }
    }

    fn check_external(
        filaments: &PlateFilaments,
        entries: Vec<AmsMapping2Entry>,
        external: &ExternalSpools<'_>,
    ) -> Vec<MappingFinding> {
        check_filament_mapping(
            filaments,
            Some(&structured(entries)),
            false,
            &report(Vec::new()),
            external,
            PrinterModel::P1S.quirks(),
        )
    }

    #[test]
    fn test_external_spool_type_differs_is_a_warning() {
        let vt = spool("254", "PLA", "GFA00");
        let plate = plate(vec![filament(1, "PETG", "GFG00")]);
        let main = entry(AMS_EXTERNAL_SPOOL_MAIN_ID, 0);
        let findings = check_external(
            &plate,
            vec![main.clone()],
            &ExternalSpools::Single(Some(&vt)),
        );
        assert_eq!(
            issues(&findings),
            [(
                1,
                &MappingIssue::ExternalSpoolMaterialDiffers {
                    entry: main,
                    file: "PETG".into(),
                    spool: "PLA".into(),
                }
            )]
        );
        assert!(!findings[0].issue.is_blocking());
    }

    #[test]
    fn test_external_spool_with_no_type_gives_no_finding() {
        let plate = plate(vec![filament(1, "PETG", "GFG00")]);
        let main = entry(AMS_EXTERNAL_SPOOL_MAIN_ID, 0);
        for vt in [spool("254", "", ""), AmsTray::default()] {
            let findings = check_external(
                &plate,
                vec![main.clone()],
                &ExternalSpools::Single(Some(&vt)),
            );
            assert!(findings.is_empty());
        }
    }

    #[test]
    fn test_external_spool_not_reported_is_blocking() {
        let plate = plate(vec![filament(1, "PETG", "GFG00")]);
        let main = entry(AMS_EXTERNAL_SPOOL_MAIN_ID, 0);
        let findings = check_external(&plate, vec![main.clone()], &ExternalSpools::Single(None));
        assert_eq!(
            issues(&findings),
            [(1, &MappingIssue::TrayNotReported { entry: main })]
        );
        assert!(findings[0].issue.is_blocking());
    }

    #[test]
    fn test_two_classes_on_one_external_spool_warn_without_a_type_check() {
        // The spool holds PLA, which the first filament differs from; sharing reports instead.
        let vt = spool("254", "PLA", "GFA00");
        let plate = plate(vec![
            filament(1, "PETG", "GFG00"),
            filament(2, "PLA", "GFA00"),
        ]);
        let main = entry(AMS_EXTERNAL_SPOOL_MAIN_ID, 0);
        let findings = check_external(
            &plate,
            vec![main.clone(), main.clone()],
            &ExternalSpools::Single(Some(&vt)),
        );
        assert_eq!(
            issues(&findings),
            [
                (
                    1,
                    &MappingIssue::ExternalSpoolShared {
                        entry: main.clone()
                    }
                ),
                (
                    2,
                    &MappingIssue::ExternalSpoolShared {
                        entry: main.clone()
                    }
                ),
            ]
        );
        assert!(findings.iter().all(|f| !f.issue.is_blocking()));

        // The same class twice is one spool use, and its type is checked.
        let plate = plate_with_same_class();
        let findings = check_external(
            &plate,
            vec![main.clone(), main],
            &ExternalSpools::Single(Some(&vt)),
        );
        assert_eq!(findings.len(), 2);
        assert!(matches!(
            findings[0].issue,
            MappingIssue::ExternalSpoolMaterialDiffers { .. }
        ));
    }

    fn plate_with_same_class() -> PlateFilaments {
        plate(vec![
            filament(1, "PETG", "GFG00"),
            filament(2, "PETG", "GFG00"),
        ])
    }

    #[test]
    fn test_external_spools_are_found_by_id_on_a_multi_nozzle_printer() {
        let spools = [spool("254", "PLA", "GFA00"), spool("255", "PETG", "GFG00")];
        let plate = plate(vec![filament(1, "PETG", "GFG00")]);
        let right = entry(AMS_EXTERNAL_SPOOL_MAIN_ID, 0);
        let findings = check_filament_mapping(
            &plate,
            Some(&structured(vec![right])),
            false,
            &report(Vec::new()),
            &ExternalSpools::PerId(&spools),
            PrinterModel::H2D.quirks(),
        );
        assert!(findings.is_empty());
        let left = entry(AMS_EXTERNAL_SPOOL_DEPUTY_ID, 0);
        let findings = check_filament_mapping(
            &plate,
            Some(&structured(vec![left])),
            false,
            &report(Vec::new()),
            &ExternalSpools::PerId(&spools[1..]),
            PrinterModel::H2D.quirks(),
        );
        assert!(matches!(
            findings[0].issue,
            MappingIssue::TrayNotReported { .. }
        ));
    }

    #[test]
    fn test_chosen_external_spool_without_a_mapping() {
        let vt = spool("254", "PLA", "GFA00");
        let plate = plate(vec![filament(1, "PETG", "GFG00")]);
        let ams = report(Vec::new());
        let single = check_filament_mapping(
            &plate,
            None,
            true,
            &ams,
            &ExternalSpools::Single(Some(&vt)),
            PrinterModel::P1S.quirks(),
        );
        assert!(matches!(
            single[0].issue,
            MappingIssue::ExternalSpoolMaterialDiffers { .. }
        ));
        // No spool is named on a printer with more than one nozzle.
        let dual = check_filament_mapping(
            &plate,
            None,
            true,
            &ams,
            &ExternalSpools::PerId(&[]),
            PrinterModel::H2D.quirks(),
        );
        assert!(dual.is_empty());
        // No mapping and no choice leaves every filament unmapped.
        let none = check_filament_mapping(
            &plate,
            None,
            false,
            &ams,
            &ExternalSpools::Single(None),
            PrinterModel::P1S.quirks(),
        );
        assert_eq!(issues(&none), [(1, &MappingIssue::Unmapped)]);
    }

    #[test]
    fn test_flat_mapping_is_resolved_to_trays() {
        let ams = report(vec![unit(
            1,
            vec![tray(0, "PLA", "GFA00"), tray(1, "PLA", "GFA00")],
        )]);
        let plate = plate(vec![
            filament(1, "PLA", "GFA00"),
            filament(2, "PETG", "GFG00"),
        ]);
        // Channel 4 is unit 1 slot 0, channel 5 unit 1 slot 1.
        let source = AmsSource::Flat(vec![4, 5]);
        let findings = check(&plate, Some(&source), &ams);
        assert_eq!(
            issues(&findings),
            [(
                2,
                &MappingIssue::MaterialDiffers {
                    entry: entry(1, 1),
                    file: "PETG".into(),
                    tray: "PLA".into(),
                }
            )]
        );
        let unmapped = AmsSource::Flat(vec![-1, 5]);
        assert_eq!(
            issues(&check(&plate, Some(&unmapped), &ams))[0],
            (1, &MappingIssue::Unmapped)
        );
        // A rack input on a model without one is sent as -1, so it is unmapped.
        let rack_input = AmsSource::Flat(vec![4, 247]);
        assert_eq!(
            issues(&check(&plate, Some(&rack_input), &ams)),
            [(2, &MappingIssue::Unmapped)]
        );
        // On the H3C it is that input, found among the vir_slot spools.
        let h3c_input = [spool("247", "PETG", "GFG00")];
        let findings = check_filament_mapping(
            &plate,
            Some(&AmsSource::Flat(vec![-1, 247])),
            false,
            &ams,
            &ExternalSpools::PerId(&h3c_input),
            PrinterModel::H3C.quirks(),
        );
        assert_eq!(issues(&findings), [(1, &MappingIssue::Unmapped)]);
        let odd = AmsSource::Flat(vec![4, 100]);
        let findings = check(&plate, Some(&odd), &ams);
        assert_eq!(
            issues(&findings),
            [(2, &MappingIssue::FlatChannelUnresolved { channel: 100 })]
        );
        assert!(!findings[0].issue.is_blocking());
    }

    #[test]
    fn test_flat_channels_0_to_3_with_an_ams_lite_on_an_a2l() {
        let lite = unit(
            AMS_LITE_ON_A2L_NORMALIZED_ID,
            vec![tray(1, "PETG", "GFG00")],
        );
        let standard = unit(0, vec![tray(1, "PLA", "GFA00")]);
        let plate = plate(vec![filament(1, "PETG", "GFG00")]);
        let source = AmsSource::Flat(vec![1]);

        // Only the AMS Lite: channel 1 is its local slot 1.
        let only_lite = report(vec![lite.clone()]);
        assert!(check(&plate, Some(&source), &only_lite).is_empty());

        // Both: channel 1 could be either, so nothing is checked.
        let both = report(vec![lite, standard.clone()]);
        assert_eq!(
            issues(&check(&plate, Some(&source), &both)),
            [(1, &MappingIssue::FlatChannelUnresolved { channel: 1 })]
        );

        // Only a standard unit: channel 1 is its slot 1.
        let only_standard = report(vec![standard]);
        assert_eq!(
            issues(&check(&plate, Some(&source), &only_standard)),
            [(
                1,
                &MappingIssue::MaterialDiffers {
                    entry: entry(0, 1),
                    file: "PETG".into(),
                    tray: "PLA".into(),
                }
            )]
        );
        // Channels above 3 are standard whatever else is reported.
        assert_eq!(resolve_flat_channel(4, true, true), Some(entry(1, 0)));
    }

    #[test]
    fn test_flat_channel_round_trips_with_flat_channel_id_for_entry() {
        let sources = [
            MaterialSource::StandardAms {
                ams_id: 0,
                slot_id: 0,
            },
            MaterialSource::StandardAms {
                ams_id: 0,
                slot_id: 3,
            },
            MaterialSource::StandardAms {
                ams_id: 3,
                slot_id: 2,
            },
            MaterialSource::AmsLite { slot_id: 0 },
            MaterialSource::AmsLite { slot_id: 3 },
            MaterialSource::Ams3H { slot_id: 0 },
            MaterialSource::Ams3H { slot_id: 8 },
            MaterialSource::Ams3P { slot_id: 0 },
            MaterialSource::Ams3P { slot_id: 6 },
            MaterialSource::AmsHt { ams_id: 128 },
            MaterialSource::AmsHt { ams_id: 135 },
        ];
        for source in sources {
            let e = source.to_mapping2_entry();
            let channel = flat_channel_id_for_entry(&e);
            // The AMS Lite is the one kind whose channel collides with the standard block, so
            // it is resolved against a report that holds it and not standard unit 0.
            let has_lite = matches!(source, MaterialSource::AmsLite { .. });
            assert_eq!(
                resolve_flat_channel(channel, has_lite, false),
                Some(e),
                "{source:?}"
            );
        }
        // Every channel the encoder can emit resolves; the units are the encoder's own.
        for (ams_id, slots) in [
            (AMS_3H_UNIT_ID, AMS_3H_SLOTS),
            (AMS_3P_UNIT_ID, AMS_3P_SLOTS),
        ] {
            for slot_id in 0..slots {
                let e = entry(ams_id, slot_id);
                assert_eq!(
                    resolve_flat_channel(flat_channel_id_for_entry(&e), false, false),
                    Some(e)
                );
            }
        }
        // The rack external inputs resolve although the encoder writes -1 for them.
        assert_eq!(resolve_flat_channel(247, false, false), Some(entry(247, 0)));
        assert_eq!(resolve_flat_channel(253, false, false), Some(entry(253, 0)));
        for none in [16, 27, 44, 127, 136, 246, 254, 255, 256, -2] {
            assert_eq!(resolve_flat_channel(none, false, false), None, "{none}");
        }
    }

    #[test]
    fn test_mismatch_error_lists_every_finding() {
        let findings = alloc_findings();
        let error = crate::error::Error::MappingMismatch(findings);
        assert_eq!(
            error.to_string(),
            "AMS mapping refused: filament 1: mapped to no tray; \
             filament 2: mapped to AMS 0 slot 1, which is empty"
        );
    }

    fn alloc_findings() -> Vec<MappingFinding> {
        vec![
            MappingFinding {
                filament_id: 1,
                issue: MappingIssue::Unmapped,
            },
            MappingFinding {
                filament_id: 2,
                issue: MappingIssue::EmptyTray { entry: entry(0, 1) },
            },
        ]
    }
}
