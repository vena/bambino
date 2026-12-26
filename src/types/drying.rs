//! # Filament Drying Presets
//!
//! Static per-material drying parameters, as the printer's own drying screen uses them.
//!
//! A drying cycle takes a free-form `filament` string and a `temp`, leaving a consumer to
//! source both. This module is the vendor's own answer: one entry
//! per naked material type, each carrying the temperature, duration and cooling temperature
//! BambuStudio fills in when that material is picked.
//!
//! **This is not the filament-*preset* list.** `tray_info_idx`/`setting_id` name brands and
//! variants (`"Bambu PLA Basic"`); these are the base material types behind them, one per
//! `fdm_filament_<type>.json` profile in BambuStudio's own resource tree.
//!
//! All values transcribed from `resources/profiles/BBL/filament/fdm_filament_*.json` at
//! BambuStudio, read directly rather than from a secondary account of them. bambuddy
//! corroborates the idle column independently (`DEFAULT_DRYING_PRESETS`,
//! `print_scheduler.py`) and selects the per-unit column the same way
//! (`temp_key = module_type if module_type in ("n3f", "n3s") else "n3f"`).

use crate::mqtt::commands::FilamentSpec;
use crate::types::telemetry::AmsUnitModel;

/// A base filament material with vendor-published drying parameters.
///
/// Each material's profile stores temperature and time as an 8-element array: AMS 2 Pro and
/// AMS-HT idle, then the same two printing, then AMS 3H idle and printing, then AMS 3P idle and
/// printing (`AMS_DRY_IDX_*` in BambuStudio's `DevUtilBackend.cpp`). Softening and
/// heat-distortion temperatures are one value per unit. Lookups take an [`AmsUnitModel`], plus a
/// `printing` flag where the value differs.
///
/// **A convenience layer, not a replacement for the `&str` parameter.** The wire `dry_filament`
/// field is free-form — BambuStudio sends the tray's own `filament_type` string — so
/// [`DryingCycle::filament`](crate::client::DryingCycle::filament) keeps taking an arbitrary
/// `&str` and this enum stays open at the edges via
/// [`from_filament_type`](Self::from_filament_type) returning `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DryingMaterial {
    /// Polylactic acid.
    Pla,
    /// Polyethylene terephthalate glycol. Profile `fdm_filament_pet.json`.
    Petg,
    /// Copolyester (PCTG).
    Pctg,
    /// Acrylonitrile butadiene styrene.
    Abs,
    /// Acrylonitrile styrene acrylate.
    Asa,
    /// High-impact polystyrene.
    Hips,
    /// Polycarbonate.
    Pc,
    /// Polyamide (nylon).
    Pa,
    /// Polyvinyl alcohol (support material).
    Pva,
    /// Butenediol vinyl alcohol copolymer (support material).
    Bvoh,
    /// Thermoplastic polyurethane.
    Tpu,
    /// Polypropylene.
    Pp,
    /// Polyethylene.
    Pe,
    /// Polyhydroxyalkanoate.
    Pha,
    /// Ethylene-vinyl acetate.
    Eva,
    /// Polyphthalamide. Profile `fdm_filament_ppa.json`; sold as PPA-CF.
    Ppa,
    /// Polyphenylene sulfide.
    Pps,
}

/// Which drying units can dry a material *completely* (`filament_dev_ams_drying_ams_limitations`),
/// indexed by [`ProfileColumns::unit`].
const ANY_DRYER: [bool; 4] = [true, true, true, true];
/// The list a profile without the key inherits from `fdm_filament_common.json`.
const ALL_BUT_AMS_2_PRO: [bool; 4] = [false, true, true, true];
const AMS_HT_AND_AMS_3H: [bool; 4] = [false, true, true, false];
/// `["-1"]`.
const NEITHER: [bool; 4] = [false, false, false, false];

/// Where one unit's values sit in a profile's arrays (BambuStudio `DevUtilBackend.cpp`,
/// `AMS_DRY_IDX_*` and `PER_TYPE_ORDER`).
struct ProfileColumns {
    /// Index into the temperature and time arrays while idle.
    idle: usize,
    /// Index into the temperature and time arrays while printing.
    printing: usize,
    /// Index into the per-unit arrays: softening, heat distortion and limitations.
    unit: usize,
}

impl ProfileColumns {
    /// `None` for a unit the profiles have no values for.
    fn of(unit: AmsUnitModel) -> Option<Self> {
        let (idle, printing, unit) = match unit {
            AmsUnitModel::Ams2Pro => (0, 2, 0),
            AmsUnitModel::AmsHt => (1, 3, 1),
            AmsUnitModel::Ams3H => (4, 5, 2),
            AmsUnitModel::Ams3P => (6, 7, 3),
            AmsUnitModel::ExternalSpool
            | AmsUnitModel::Ams
            | AmsUnitModel::AmsLite
            | AmsUnitModel::AmsLiteMixed => return None,
        };
        Some(Self {
            idle,
            printing,
            unit,
        })
    }

    /// The temperature and time index for an idle or printing cycle.
    fn cycle(&self, printing: bool) -> usize {
        if printing { self.printing } else { self.idle }
    }
}

/// One material's row: everything this module knows about it, transcribed from its
/// `fdm_filament_<type>.json` profile.
struct Spec {
    material: DryingMaterial,
    wire_name: &'static str,
    /// Drying temperatures in °C, in the profile's own order: AMS 2 Pro idle, AMS-HT idle,
    /// AMS 2 Pro printing, AMS-HT printing, AMS 3H idle and printing, AMS 3P idle and printing.
    temp: [u32; 8],
    /// Same layout, drying durations in whole hours. The profiles store decimal strings
    /// (`"8.0"`); every published value is integral, matching the whole-hour wire field.
    hours: [u32; 8],
    /// `filament_dev_drying_softening_temperature`, for the AMS 2 Pro, AMS-HT, AMS 3H, AMS 3P.
    softening: [u32; 4],
    /// `filament_dev_ams_drying_heat_distortion_temperature`, in the same order.
    heat_distortion: [u32; 4],
    fully_dryable_by: [bool; 4],
}

/// The material table, in profile order and in [`DryingMaterial`] declaration order, so a
/// material's row is `SPECS[material as usize]` (pinned by a test).
///
/// Seventeen rows — one per non-template, non-common `fdm_filament_*.json` profile.
const SPECS: [Spec; 17] = {
    use DryingMaterial::*;
    const fn row(
        material: DryingMaterial,
        wire_name: &'static str,
        temp: [u32; 8],
        hours: [u32; 8],
        softening: [u32; 4],
        heat_distortion: [u32; 4],
        fully_dryable_by: [bool; 4],
    ) -> Spec {
        Spec {
            material,
            wire_name,
            temp,
            hours,
            softening,
            heat_distortion,
            fully_dryable_by,
        }
    }
    [
        row(
            Pla,
            "PLA",
            [45, 45, 45, 45, 55, 55, 55, 55],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [50, 50, 65, 65],
            [45, 45, 60, 60],
            ANY_DRYER,
        ),
        row(
            Petg,
            "PETG",
            [65, 65, 55, 55, 65, 65, 65, 65],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [60, 60, 75, 75],
            [75, 75, 70, 70],
            ANY_DRYER,
        ),
        row(
            Pctg,
            "PCTG",
            [65, 65, 55, 55, 65, 65, 65, 65],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [60, 60, 75, 75],
            [75, 75, 70, 70],
            ANY_DRYER,
        ),
        row(
            Abs,
            "ABS",
            [65, 80, 65, 75, 80, 80, 75, 75],
            [12, 8, 12, 8, 8, 8, 12, 12],
            [80, 80, 95, 95],
            [90, 90, 90, 90],
            ALL_BUT_AMS_2_PRO,
        ),
        row(
            Asa,
            "ASA",
            [65, 80, 65, 80, 80, 80, 75, 75],
            [12, 8, 12, 8, 8, 8, 12, 12],
            [85, 85, 95, 95],
            [100, 100, 100, 100],
            ALL_BUT_AMS_2_PRO,
        ),
        row(
            Hips,
            "HIPS",
            [65, 80, 65, 75, 80, 75, 75, 75],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [80, 80, 95, 95],
            [90, 90, 90, 90],
            ALL_BUT_AMS_2_PRO,
        ),
        row(
            Pc,
            "PC",
            [65, 80, 65, 80, 80, 80, 75, 75],
            [12, 8, 12, 8, 8, 8, 12, 12],
            [90, 90, 90, 90],
            [105, 105, 105, 105],
            ALL_BUT_AMS_2_PRO,
        ),
        row(
            Pa,
            "PA",
            [65, 85, 65, 85, 85, 85, 75, 75],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [150, 150, 150, 150],
            [165, 165, 165, 165],
            AMS_HT_AND_AMS_3H,
        ),
        row(
            Pva,
            "PVA",
            [65, 85, 65, 70, 85, 70, 75, 70],
            [12, 18, 12, 18, 18, 18, 18, 18],
            [75, 75, 75, 75],
            [75, 75, 75, 75],
            AMS_HT_AND_AMS_3H,
        ),
        row(
            Bvoh,
            "BVOH",
            [60, 60, 45, 45, 60, 45, 60, 45],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [50, 50, 50, 50],
            [65, 65, 65, 65],
            ANY_DRYER,
        ),
        row(
            Tpu,
            "TPU",
            [65, 75, 45, 45, 75, 65, 75, 65],
            [12, 18, 12, 18, 18, 18, 18, 18],
            [50, 50, 70, 70],
            [45, 45, 70, 70],
            ALL_BUT_AMS_2_PRO,
        ),
        row(
            Pp,
            "PP",
            [60, 60, 50, 50, 60, 50, 60, 50],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [55, 55, 55, 55],
            [60, 60, 60, 60],
            ANY_DRYER,
        ),
        row(
            Pe,
            "PE",
            [45, 45, 45, 45, 45, 45, 45, 45],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [50, 50, 50, 50],
            [45, 45, 45, 45],
            ANY_DRYER,
        ),
        row(
            Pha,
            "PHA",
            [45, 45, 45, 45, 45, 45, 45, 45],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [50, 50, 50, 50],
            [45, 45, 45, 45],
            ANY_DRYER,
        ),
        row(
            Eva,
            "EVA",
            [45, 45, 45, 45, 45, 45, 45, 45],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [50, 50, 50, 50],
            [45, 45, 45, 45],
            ANY_DRYER,
        ),
        row(
            Ppa,
            "PPA",
            [65, 85, 65, 85, 85, 85, 75, 75],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [150, 150, 150, 150],
            [165, 165, 165, 165],
            NEITHER,
        ),
        row(
            Pps,
            "PPS",
            [65, 85, 65, 85, 85, 85, 65, 65],
            [12, 12, 12, 12, 12, 12, 12, 12],
            [150, 150, 150, 150],
            [165, 165, 165, 165],
            NEITHER,
        ),
    ]
};

/// Every material, derived from [`SPECS`] so the two can't diverge.
const ALL: [DryingMaterial; SPECS.len()] = {
    let mut all = [DryingMaterial::Pla; SPECS.len()];
    let mut i = 0;
    while i < SPECS.len() {
        all[i] = SPECS[i].material;
        i += 1;
    }
    all
};

/// Fallback `cooling_temp` BambuStudio sends when a tray's filament has no drying preset
/// (`AMSDryControl.cpp`, `int cooling_temp = 50;`).
pub const DEFAULT_COMMAND_COOLING_TEMP: u32 = 50;

impl DryingMaterial {
    /// This material's [`SPECS`] row.
    fn spec(self) -> &'static Spec {
        &SPECS[self as usize]
    }

    /// Every material in this table.
    #[must_use]
    pub fn all() -> &'static [DryingMaterial] {
        &ALL
    }

    /// Matches a wire `filament_type` string to a material, case-insensitively.
    ///
    /// The base material is the leading run of ASCII letters, so composite and variant
    /// spellings resolve to the profile they inherit from: `"PA-CF"`, `"PAHT-CF"` and `"PA6-GF"`
    /// to [`Pa`](Self::Pa) (BambuStudio's composite presets inherit the base
    /// `fdm_filament_pa.json`), `"PLA+"` and `"PLA Silk"` to [`Pla`](Self::Pla), `"PETG HF"` to
    /// [`Petg`](Self::Petg). `None` for anything unrecognized, which is the case the free-form
    /// `&str` parameter on `DryingCycle::filament` exists to serve.
    #[must_use]
    pub fn from_filament_type(filament_type: &str) -> Option<Self> {
        let trimmed = filament_type.trim_start();
        let letters = trimmed
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(trimmed.len());
        let base = &trimmed[..letters];
        let matches = |name: &str| base.eq_ignore_ascii_case(name);

        // Nylon grades: `PA6`/`PA12` reduce to `PA` here, and `PAHT` is the one lettered grade.
        if matches("PAHT") {
            return Some(Self::Pa);
        }
        ALL.iter()
            .copied()
            .find(|m| matches(m.wire_name()))
            // `PET` appears on the wire for what the profile calls PETG.
            .or_else(|| matches("PET").then_some(Self::Petg))
    }

    /// The canonical material name, as it appears in a wire `filament_type` field.
    #[must_use]
    pub fn wire_name(self) -> &'static str {
        self.spec().wire_name
    }

    /// Vendor default drying temperature in °C for this material on this unit.
    ///
    /// `printing` selects the while-printing column, which exists because the AMS sits in the
    /// print's thermal envelope. `None` for a unit BambuStudio publishes no values for.
    /// [`Ams3H`](AmsUnitModel::Ams3H) reads the AMS 3H columns, and
    /// [`Ams3P`](AmsUnitModel::Ams3P) those of the optional `ht` module that dries an AMS 3P's
    /// spools. Values here don't mean a unit can dry: see
    /// [`AmsUnit::supports_drying`](crate::types::telemetry::AmsUnit::supports_drying).
    ///
    /// **This is a starting value, not a bound.** It falls inside
    /// [`AmsUnitModel::dry_temp_range`] wherever the unit has one, but the range is the hardware
    /// limit and this is the vendor's recommendation within it. The AMS 3P has no range of its
    /// own; its values fall inside the `ht` module's 45 to 75 °C.
    ///
    /// **Capped at [`heat_distortion_temp`](Self::heat_distortion_temp) in both columns.**
    /// BambuStudio disables Start whenever the temperature exceeds the heat-distortion
    /// temperature and a tray is loaded, idle or printing (`AMSDryControl.cpp`), yet some raw
    /// profile values break that rule (TPU idle on every unit, PVA idle on the AMS-HT and
    /// AMS 3H). The value returned is the one BambuStudio would let a loaded tray start with. It
    /// also caps the printing column at the softening temperature
    /// (`min(printing_temp, softening_temp, heat_distortion_temp)`, `AMSDryControl.cpp`);
    /// no published printing value exceeds [`softening_temp`](Self::softening_temp), so that
    /// cap changes nothing today. The idle column is not capped at softening: PETG's idle 65 °C
    /// on the AMS 2 Pro exceeds its 60 °C softening temperature.
    #[must_use]
    pub fn default_temp(self, unit: AmsUnitModel, printing: bool) -> Option<u32> {
        let columns = ProfileColumns::of(unit)?;
        let spec = self.spec();
        let temp = spec.temp[columns.cycle(printing)].min(spec.heat_distortion[columns.unit]);
        Some(if printing {
            temp.min(spec.softening[columns.unit])
        } else {
            temp
        })
    }

    /// Vendor default drying duration in whole hours for this material on this unit.
    ///
    /// `None` for a unit BambuStudio publishes no values for, as
    /// [`default_temp`](Self::default_temp) does.
    #[must_use]
    pub fn default_duration_hours(self, unit: AmsUnitModel, printing: bool) -> Option<u32> {
        ProfileColumns::of(unit).map(|columns| self.spec().hours[columns.cycle(printing)])
    }

    /// Temperature (°C) at which this material begins to soften, as published for this unit
    /// (`filament_dev_drying_softening_temperature`).
    ///
    /// Several materials publish a higher value for the AMS 3H and AMS 3P than for the AMS 2 Pro
    /// and AMS-HT. `None` for a unit BambuStudio publishes no values for.
    ///
    /// **Also what a drying cycle sends as its wire `cooling_temp`** — not the profile's
    /// similarly named `filament_dev_drying_cooling_temperature`. BambuStudio parses that second
    /// field (`DevUtilBackend.cpp`) but never sends it: the drying command is built from
    /// the softening temperature (`AMSDryControl.cpp`). See [`DEFAULT_COMMAND_COOLING_TEMP`]
    /// for what BambuStudio sends when a tray's filament resolves to no preset at all.
    #[must_use]
    pub fn softening_temp(self, unit: AmsUnitModel) -> Option<u32> {
        ProfileColumns::of(unit).map(|columns| self.spec().softening[columns.unit])
    }

    /// Heat-distortion temperature (°C) as published for this unit
    /// (`filament_dev_ams_drying_heat_distortion_temperature`).
    ///
    /// `None` for a unit BambuStudio publishes no values for.
    /// [`Pe`](Self::Pe) and [`Pha`](Self::Pha) publish no value of their own and inherit 45 °C
    /// from `fdm_filament_common.json`; BambuStudio reads the merged parent+child config
    /// (`PresetBundle.cpp`). BambuStudio refuses to start a cycle above this on a
    /// loaded tray (`AMSDryControl.cpp`), and it is one of the three inputs to the
    /// cap [`default_temp`](Self::default_temp) applies
    /// (`min(printing_temp, softening_temp, heat_distortion_temp)`, `AMSDryControl.cpp`).
    #[must_use]
    pub fn heat_distortion_temp(self, unit: AmsUnitModel) -> Option<u32> {
        ProfileColumns::of(unit).map(|columns| self.spec().heat_distortion[columns.unit])
    }

    /// Returns true if this unit can dry this material *completely*.
    ///
    /// A `false` here does not mean "don't dry it" — BambuStudio still permits the cycle and
    /// shows "This filament may not be completely dried" (`AMSDryControl.cpp`). It means
    /// the cycle will not fully remove the moisture. `false` too for a unit BambuStudio
    /// publishes no values for.
    ///
    /// [`Ams3H`](AmsUnitModel::Ams3H) answers for the unit's drying zones, and
    /// [`Ams3P`](AmsUnitModel::Ams3P) for the optional `ht` module that dries an AMS 3P's
    /// spools; neither says a particular unit or zone can dry, which
    /// [`AmsUnit::supports_drying`](crate::types::telemetry::AmsUnit::supports_drying) does.
    ///
    /// Read from `filament_dev_ams_drying_ams_limitations`, whose values do **not** use the
    /// `DevAmsType` numbering the rest of this module does: in that field `"0"` is the AMS 2 Pro,
    /// `"1"` the AMS-HT, `"2"` the AMS 3H and `"3"` the AMS 3P (`s_ams_type_map`,
    /// `DevUtilBackend.cpp`), where `DevAmsType` makes them `3`, `4`, `6` and `7`. `["-1"]` means
    /// no unit qualifies.
    ///
    /// **A profile that omits the key inherits `["1", "2", "3"]` (all but the AMS 2 Pro)** from
    /// `fdm_filament_common.json`, which every material preset inherits; BambuStudio reads the
    /// merged parent+child config (`PresetBundle.cpp`, `DevUtilBackend.cpp`). That covers ABS,
    /// ASA, HIPS, PC and TPU. PA and PVA name `["1", "2"]`, so not the AMS 3P either. PPA and
    /// PPS name `["-1"]`.
    #[must_use]
    pub fn fully_dryable_by(self, unit: AmsUnitModel) -> bool {
        ProfileColumns::of(unit).is_some_and(|columns| self.spec().fully_dryable_by[columns.unit])
    }
}

/// The generic filament preset BambuStudio writes to a tray for a material.
///
/// Returned by [`DryingMaterial::generic_filament`]. It carries what `ams_filament_setting`
/// needs to describe a tray whose filament is a plain material rather than a branded one.
///
/// **No `setting_id`, deliberately.** BambuStudio's "Generic X @BBL ..." profiles carry a
/// model- and nozzle-specific `setting_id` (Generic PLA is `GFSL99_04` for "@BBL A1",
/// `GFSL99_10` for "@BBL P1P" and `GFSL99_05` for "@BBL A1 0.2 nozzle"), which would need a
/// per-model, per-nozzle table that changes every Studio release. The firmware accepts the key's
/// absence (see [`TrayFilamentDetails::setting_id`](crate::mqtt::commands::TrayFilamentDetails::setting_id)),
/// so [`spec`](Self::spec) plus default details omits it.
///
/// The preset code and nozzle window do **not** vary by model or nozzle: the machine-specific
/// profiles inherit them unchanged from the `Generic X @base` profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenericFilament {
    /// Short-format preset code (`tray_info_idx`), e.g. `"GFL99"`.
    pub preset: &'static str,
    /// Material string (`tray_type`), e.g. `"PLA"`.
    pub material: &'static str,
    /// Minimum nozzle temperature, °C.
    pub nozzle_temp_min: u32,
    /// Maximum nozzle temperature, °C.
    pub nozzle_temp_max: u32,
}

impl GenericFilament {
    /// The [`FilamentSpec`] that `PrinterClient::set_tray_filament` takes for this preset.
    #[must_use]
    pub const fn spec(&self) -> FilamentSpec<'static> {
        FilamentSpec {
            preset: self.preset,
            material: self.material,
            nozzle_temp_min: self.nozzle_temp_min,
            nozzle_temp_max: self.nozzle_temp_max,
        }
    }
}

impl From<GenericFilament> for FilamentSpec<'static> {
    fn from(generic: GenericFilament) -> Self {
        generic.spec()
    }
}

/// The generic presets, in [`DryingMaterial`] declaration order, so a material's row is
/// `GENERIC[material as usize]` (pinned by a test).
///
/// Transcribed from BambuStudio `resources/profiles/BBL/filament/Generic <X> @base.json`
/// (`filament_id`), with `filament_type` and `nozzle_temperature_range_low`/`_high` resolved
/// through `inherits` to `fdm_filament_<type>.json`.
const GENERIC: [GenericFilament; 17] = {
    const fn row(
        preset: &'static str,
        material: &'static str,
        nozzle_temp_min: u32,
        nozzle_temp_max: u32,
    ) -> GenericFilament {
        GenericFilament {
            preset,
            material,
            nozzle_temp_min,
            nozzle_temp_max,
        }
    }
    [
        row("GFL99", "PLA", 190, 240),
        row("GFG99", "PETG", 220, 270),
        row("GFG97", "PCTG", 240, 270),
        row("GFB99", "ABS", 240, 280),
        row("GFB98", "ASA", 240, 280),
        row("GFS98", "HIPS", 220, 270),
        row("GFC99", "PC", 260, 290),
        row("GFN99", "PA", 240, 280),
        row("GFS99", "PVA", 190, 240),
        row("GFS97", "BVOH", 190, 240),
        row("GFU99", "TPU", 200, 250),
        row("GFP97", "PP", 220, 250),
        row("GFP99", "PE", 175, 220),
        row("GFR98", "PHA", 190, 240),
        row("GFR99", "EVA", 175, 220),
        // Studio has no plain "Generic PPA"; this is "Generic PPA-CF" (PPA-GF is GFN96).
        row("GFN97", "PPA-CF", 280, 320),
        row("GFT97", "PPS", 300, 340),
    ]
};

impl DryingMaterial {
    /// The generic filament preset BambuStudio writes to a tray of this material.
    ///
    /// Use `generic_filament().spec()` as the [`FilamentSpec`] for `PrinterClient::set_tray_filament`
    /// instead of guessing a preset code. See [`GenericFilament`] for why there is no `setting_id`.
    ///
    /// [`Ppa`](Self::Ppa) resolves to "Generic PPA-CF" (`GFN97`, material `"PPA-CF"`), the only
    /// generic PPA profile BambuStudio ships.
    #[must_use]
    pub const fn generic_filament(self) -> GenericFilament {
        GENERIC[self as usize]
    }
}

impl core::fmt::Display for DryingMaterial {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.wire_name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The column layout of a row is the whole contract of this module — a transposed
    /// idle/printing pair or a swapped 2Pro/HT column would publish a plausible wrong
    /// temperature. Pinned against materials whose columns all differ.
    #[test]
    fn test_row_indexing_matches_upstream_layout() {
        // ABS: [N3F idle 65, N3S idle 80, N3F print 65, N3S print 75].
        let abs = DryingMaterial::Abs;
        assert_eq!(abs.default_temp(AmsUnitModel::Ams2Pro, false), Some(65));
        assert_eq!(abs.default_temp(AmsUnitModel::AmsHt, false), Some(80));
        assert_eq!(abs.default_temp(AmsUnitModel::Ams2Pro, true), Some(65));
        assert_eq!(abs.default_temp(AmsUnitModel::AmsHt, true), Some(75));
        // ABS hours: 12 on the 2 Pro, 8 on the HT.
        assert_eq!(
            abs.default_duration_hours(AmsUnitModel::Ams2Pro, false),
            Some(12)
        );
        assert_eq!(
            abs.default_duration_hours(AmsUnitModel::AmsHt, false),
            Some(8)
        );

        // PVA is the row where the HT printing column drops below its idle column (85, capped
        // at the 75 heat-distortion temp -> 70) and hours go up rather than down.
        let pva = DryingMaterial::Pva;
        assert_eq!(pva.default_temp(AmsUnitModel::AmsHt, false), Some(75));
        assert_eq!(pva.default_temp(AmsUnitModel::AmsHt, true), Some(70));
        assert_eq!(
            pva.default_duration_hours(AmsUnitModel::AmsHt, false),
            Some(18)
        );
    }

    /// Every unit the profiles publish values for.
    const PROFILE_UNITS: [AmsUnitModel; 4] = [
        AmsUnitModel::Ams2Pro,
        AmsUnitModel::AmsHt,
        AmsUnitModel::Ams3H,
        AmsUnitModel::Ams3P,
    ];

    /// Every published default must sit inside the hardware range the client enforces,
    /// otherwise picking a vendor default would produce a command `DryingCycle::send` rejects.
    #[test]
    fn test_every_default_temp_is_inside_the_unit_range() {
        for material in DryingMaterial::all() {
            for unit in PROFILE_UNITS {
                // The AMS 3P has no range of its own: its values drive the `ht` module, whose
                // profile in BambuStudio's `DevDryer.cpp` allows 45 to 75.
                let (min, max) = unit.dry_temp_range().unwrap_or((45, 75));
                for printing in [false, true] {
                    let temp = material
                        .default_temp(unit, printing)
                        .expect("drying unit has a default");
                    assert!(
                        temp >= min && temp <= max,
                        "{material:?} on {unit:?} (printing={printing}) is {temp}, outside {min}-{max}"
                    );
                }
            }
        }
    }

    /// The same for the durations, whose range is one for every unit (#899).
    #[test]
    fn test_every_default_duration_is_inside_the_range() {
        let (min, max) = AmsUnitModel::DRY_DURATION_HOURS_RANGE;
        for material in DryingMaterial::all() {
            for unit in PROFILE_UNITS {
                for printing in [false, true] {
                    let hours = material
                        .default_duration_hours(unit, printing)
                        .expect("drying unit has a default");
                    assert!(
                        hours >= min && hours <= max,
                        "{material:?} on {unit:?} (printing={printing}) is {hours} h, outside {min}-{max}"
                    );
                }
            }
        }
    }

    /// A unit with no drying chamber has no column in the table at all.
    #[test]
    fn test_heaterless_units_have_no_defaults() {
        for unit in [
            AmsUnitModel::ExternalSpool,
            AmsUnitModel::Ams,
            AmsUnitModel::AmsLite,
            AmsUnitModel::AmsLiteMixed,
        ] {
            for printing in [false, true] {
                assert_eq!(DryingMaterial::Pla.default_temp(unit, printing), None);
                assert_eq!(
                    DryingMaterial::Pla.default_duration_hours(unit, printing),
                    None
                );
            }
            assert!(!DryingMaterial::Pla.fully_dryable_by(unit));
        }
    }

    #[test]
    fn test_printing_default_temp_never_exceeds_softening_temp() {
        for &material in DryingMaterial::all() {
            for unit in PROFILE_UNITS {
                let temp = material.default_temp(unit, true).unwrap();
                assert!(
                    temp <= material.softening_temp(unit).unwrap(),
                    "{material:?} on {unit:?} (printing) defaults to {temp}"
                );
            }
        }
    }

    #[test]
    fn test_default_temp_never_exceeds_heat_distortion_temp() {
        // Regression (#334): TPU idle (65 on the 2 Pro, 75 on the HT) and PVA idle on the HT (85)
        // sat above the HDT BambuStudio refuses to start a loaded tray past.
        assert_eq!(
            DryingMaterial::Tpu.default_temp(AmsUnitModel::Ams2Pro, false),
            Some(45)
        );
        assert_eq!(
            DryingMaterial::Tpu.default_temp(AmsUnitModel::AmsHt, false),
            Some(45)
        );
        for &material in DryingMaterial::all() {
            for unit in PROFILE_UNITS {
                for printing in [false, true] {
                    let temp = material.default_temp(unit, printing).unwrap();
                    assert!(
                        temp <= material.heat_distortion_temp(unit).unwrap(),
                        "{material:?} on {unit:?} (printing: {printing}) defaults to {temp}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_from_filament_type_non_ascii_does_not_panic() {
        // Regression (#337): byte index 2 falls inside a multi-byte char in both.
        assert_eq!(DryingMaterial::from_filament_type("中"), None);
        assert_eq!(DryingMaterial::from_filament_type("Pé"), None);
    }

    #[test]
    fn test_from_filament_type_wire_spellings() {
        for (wire, expected) in [
            // Bare names, case-insensitively.
            ("PLA", Some(DryingMaterial::Pla)),
            ("abs", Some(DryingMaterial::Abs)),
            // Trailing qualifiers after the leading letters are ignored.
            ("PLA+", Some(DryingMaterial::Pla)),
            ("PLA Silk", Some(DryingMaterial::Pla)),
            ("PETG HF", Some(DryingMaterial::Petg)),
            // Composite grades inherit the base material's profile.
            ("PA-CF", Some(DryingMaterial::Pa)),
            ("PAHT-CF", Some(DryingMaterial::Pa)),
            ("PA6-GF", Some(DryingMaterial::Pa)),
            ("PA", Some(DryingMaterial::Pa)),
            ("PA12", Some(DryingMaterial::Pa)),
            // PPA starts with "PP" and must not be swallowed by either the PA prefix rule or PP.
            ("PPA-CF", Some(DryingMaterial::Ppa)),
            ("PP", Some(DryingMaterial::Pp)),
            // The profile is named `pet`; the wire and the UI both say PETG.
            ("PETG", Some(DryingMaterial::Petg)),
            ("PET", Some(DryingMaterial::Petg)),
            // Unrecognized input stays None — that is what the free-form `.filament(..)` escape
            // hatch is for, rather than guessing a material and its temperature.
            ("Unobtainium", None),
            ("PAPER", None),
            ("", None),
        ] {
            assert_eq!(
                DryingMaterial::from_filament_type(wire),
                expected,
                "{wire:?}"
            );
        }
    }

    /// A round trip through the canonical name must land back on the same material, or
    /// `wire_name` and `from_filament_type` disagree about spelling.
    #[test]
    fn test_wire_name_round_trips() {
        for material in DryingMaterial::all() {
            assert_eq!(
                DryingMaterial::from_filament_type(material.wire_name()),
                Some(*material),
                "{material:?}"
            );
        }
    }

    /// Softening temperatures where they differ from the profile's similarly named
    /// `filament_dev_drying_cooling_temperature`, which is the value a cycle must *not* send.
    #[test]
    fn test_softening_temp_is_not_the_profile_cooling_temperature() {
        let softening = |m: DryingMaterial| m.softening_temp(AmsUnitModel::Ams2Pro);
        // PLA: softening 50, profile cooling 45.
        assert_eq!(softening(DryingMaterial::Pla), Some(50));
        // TPU: softening 50, profile cooling 40.
        assert_eq!(softening(DryingMaterial::Tpu), Some(50));
        // ASA: softening 85, profile cooling 85 — equal, so it can't pin the distinction.
        assert_eq!(softening(DryingMaterial::Asa), Some(85));
    }

    #[test]
    fn test_fully_dryable_follows_upstream_including_absent_key() {
        // Explicit `["1", "0", "2", "3"]`: every unit qualifies, the AMS 2 Pro and AMS-HT included.
        for material in [
            DryingMaterial::Pla,
            DryingMaterial::Petg,
            DryingMaterial::Pctg,
            DryingMaterial::Bvoh,
            DryingMaterial::Pp,
            DryingMaterial::Pe,
            DryingMaterial::Pha,
            DryingMaterial::Eva,
        ] {
            assert!(
                material.fully_dryable_by(AmsUnitModel::Ams2Pro),
                "{material:?}"
            );
            assert!(
                material.fully_dryable_by(AmsUnitModel::AmsHt),
                "{material:?}"
            );
        }

        // Explicit `["-1"]` — neither qualifies.
        for material in [DryingMaterial::Ppa, DryingMaterial::Pps] {
            assert!(
                !material.fully_dryable_by(AmsUnitModel::Ams2Pro),
                "{material:?}"
            );
            assert!(
                !material.fully_dryable_by(AmsUnitModel::AmsHt),
                "{material:?}"
            );
        }

        // The AMS-HT qualifies and the AMS 2 Pro does not: by the list inherited from
        // `fdm_filament_common` where the key is absent, or by PA's and PVA's own (#335).
        for material in [
            DryingMaterial::Abs,
            DryingMaterial::Asa,
            DryingMaterial::Hips,
            DryingMaterial::Pc,
            DryingMaterial::Pa,
            DryingMaterial::Pva,
            DryingMaterial::Tpu,
        ] {
            assert!(
                !material.fully_dryable_by(AmsUnitModel::Ams2Pro),
                "{material:?}"
            );
            assert!(
                material.fully_dryable_by(AmsUnitModel::AmsHt),
                "{material:?}"
            );
        }
    }

    #[test]
    fn test_heat_distortion_temp_inherited_where_profile_omits_it() {
        // `fdm_filament_pe.json` and `fdm_filament_pha.json` publish no HDT value and inherit
        // `fdm_filament_common`'s 45 (#336).
        for unit in [AmsUnitModel::Ams2Pro, AmsUnitModel::Ams3H] {
            assert_eq!(DryingMaterial::Pe.heat_distortion_temp(unit), Some(45));
            assert_eq!(DryingMaterial::Pha.heat_distortion_temp(unit), Some(45));
        }
    }

    #[test]
    fn test_specs_are_indexed_by_declaration_order_and_cover_every_variant() {
        // Exhaustive, so a new variant fails to compile here until it gets a SPECS row.
        fn declared_index(m: DryingMaterial) -> usize {
            use DryingMaterial::*;
            match m {
                Pla => 0,
                Petg => 1,
                Pctg => 2,
                Abs => 3,
                Asa => 4,
                Hips => 5,
                Pc => 6,
                Pa => 7,
                Pva => 8,
                Bvoh => 9,
                Tpu => 10,
                Pp => 11,
                Pe => 12,
                Pha => 13,
                Eva => 14,
                Ppa => 15,
                Pps => 16,
            }
        }
        assert_eq!(SPECS.len(), 17);
        for (i, spec) in SPECS.iter().enumerate() {
            assert_eq!(declared_index(spec.material), i, "{:?}", spec.material);
            assert_eq!(spec.material as usize, i);
            assert_eq!(ALL[i], spec.material);
        }
    }

    #[test]
    fn test_drying_units_match_dry_temp_range() {
        use crate::types::telemetry::AmsUnitModel::*;
        for unit in [ExternalSpool, Ams, AmsLite, Ams2Pro, AmsHt, AmsLiteMixed] {
            assert_eq!(
                unit.supports_drying(),
                unit.dry_temp_range().is_some(),
                "{unit:?}"
            );
        }
    }

    /// The AMS 3H and AMS 3P columns, which differ from the AMS 2 Pro's and AMS-HT's.
    #[test]
    fn test_ams_3h_and_3p_columns() {
        use AmsUnitModel::{Ams3H, Ams3P};
        let values = |material: DryingMaterial, unit| {
            [false, true].map(|printing| {
                (
                    material.default_temp(unit, printing).unwrap(),
                    material.default_duration_hours(unit, printing).unwrap(),
                )
            })
        };
        assert_eq!(values(DryingMaterial::Pla, Ams3H), [(55, 12), (55, 12)]);
        assert_eq!(values(DryingMaterial::Abs, Ams3H), [(80, 8), (80, 8)]);
        assert_eq!(values(DryingMaterial::Abs, Ams3P), [(75, 12), (75, 12)]);
        // Idle 75 is capped at the 70 heat-distortion temperature of the rack units.
        assert_eq!(values(DryingMaterial::Tpu, Ams3H), [(70, 18), (65, 18)]);
        assert_eq!(values(DryingMaterial::Tpu, Ams3P), [(70, 18), (65, 18)]);
        assert_eq!(DryingMaterial::Pla.softening_temp(Ams3H), Some(65));
        assert_eq!(DryingMaterial::Pla.heat_distortion_temp(Ams3P), Some(60));
        assert!(DryingMaterial::Abs.fully_dryable_by(Ams3H));
        assert!(DryingMaterial::Abs.fully_dryable_by(Ams3P));
        assert!(DryingMaterial::Pa.fully_dryable_by(Ams3H));
        assert!(!DryingMaterial::Pa.fully_dryable_by(Ams3P));
        assert!(!DryingMaterial::Ppa.fully_dryable_by(Ams3H));
    }

    #[test]
    fn test_asa_durations() {
        // Regression (#831): the AMS-HT took the AMS 2 Pro's 12 h.
        for printing in [false, true] {
            let hours = |unit| DryingMaterial::Asa.default_duration_hours(unit, printing);
            assert_eq!(hours(AmsUnitModel::Ams2Pro), Some(12));
            assert_eq!(hours(AmsUnitModel::AmsHt), Some(8));
        }
    }

    /// `GENERIC` is indexed by `material as usize`: every material resolves to a distinct row,
    /// and no row has an inverted or empty nozzle window.
    #[test]
    fn test_generic_table_covers_every_material() {
        assert_eq!(GENERIC.len(), DryingMaterial::all().len());
        for (i, material) in DryingMaterial::all().iter().enumerate() {
            assert_eq!(*material as usize, i);
            let generic = material.generic_filament();
            assert!(generic.preset.starts_with("GF") && generic.preset.len() == 5);
            assert!(
                generic.nozzle_temp_min > 0 && generic.nozzle_temp_min < generic.nozzle_temp_max
            );
            // The material string is the wire name, except PPA, which Studio ships as PPA-CF.
            if *material != DryingMaterial::Ppa {
                assert_eq!(generic.material, material.wire_name(), "{material:?}");
            }
            for other in &DryingMaterial::all()[i + 1..] {
                assert_ne!(generic.preset, other.generic_filament().preset);
            }
        }
    }

    /// Spot rows from BambuStudio's `Generic <X> @base.json` profiles.
    #[test]
    fn test_generic_filament_values() {
        let pla = DryingMaterial::Pla.generic_filament();
        assert_eq!(
            (
                pla.preset,
                pla.material,
                pla.nozzle_temp_min,
                pla.nozzle_temp_max
            ),
            ("GFL99", "PLA", 190, 240)
        );
        let petg = DryingMaterial::Petg.generic_filament();
        assert_eq!(
            (petg.preset, petg.nozzle_temp_min, petg.nozzle_temp_max),
            ("GFG99", 220, 270)
        );
        let ppa = DryingMaterial::Ppa.generic_filament();
        assert_eq!(
            (
                ppa.preset,
                ppa.material,
                ppa.nozzle_temp_min,
                ppa.nozzle_temp_max
            ),
            ("GFN97", "PPA-CF", 280, 320)
        );
        let pps = DryingMaterial::Pps.generic_filament();
        assert_eq!((pps.preset, pps.nozzle_temp_max), ("GFT97", 340));
    }
}
