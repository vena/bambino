//! # H3 Series (H3C) Quirks
//!
//! The H3C is a CoreXY tool changer with a nine-dock hotend rack and no fixed hotend, so every
//! hotend is a rack position (ids `16..=24`, [`ModelQuirks::rack_nozzle_ids`]). Its facts come
//! from BambuStudio's `resources/printers/N10.json` and its `Bambu Lab H3C 0.4 nozzle.json`
//! machine profile, plus ha-bambulab's `MOCK-H3C.json` capture. Bambu Lab's H3C spec sheet
//! confirms the build volume, temperature ceilings and tool count; see `MODEL_MATRIX.csv`.

use crate::ams::{AmsLiteSlot, AmsPoolComposition};
use crate::camera::CameraProtocol;
use crate::quirks::{
    BedMax, BuildVolume, DoorSensor, DryRule, FEEDRATE_30_MM_S, FEEDRATE_35_MM_S,
    FEEDRATE_1400_MM_S, ModelQuirks, NozzleLayout, SafetyLimits, SlicerModel,
};

/// H3C build volume X (mm), `printable_area` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`.
pub const H3C_X_MAX: f32 = 330.0;
/// H3C build volume Y (mm), `printable_area` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`.
pub const H3C_Y_MAX: f32 = 320.0;
/// H3C build volume Z (mm), `printable_height` of BambuStudio's `Bambu Lab H3C 0.4 nozzle.json`.
pub const H3C_Z_MAX: f32 = 325.0;
/// H3C nozzle temperature ceiling (°C), `nozzle_temp_range` in BambuStudio's `N10.json`.
pub const H3C_NOZZLE_TEMP_MAX: u16 = 350;
/// H3C bed temperature ceiling (°C), `bed_temp_range` in BambuStudio's `N10.json`.
pub const H3C_BED_TEMP_MAX: u16 = 120;
/// H3C chamber heater ceiling (°C), `support_chamber_temp_edit_range` in BambuStudio's `N10.json`.
pub const H3C_CHAMBER_TEMP_MAX: u16 = 65;
/// Rack docks on the H3C, `default_nozzle_count` in BambuStudio's `N10.json`.
pub const H3C_RACK_DOCKS: u8 = 9;

/// Minimum firmware Bambu Lab states for remote AMS drying, and drying while printing, on the H3C.
///
/// Bambu Lab's *Filament drying guide for AMS 2 Pro and AMS HT*
/// (<https://wiki.bambulab.com/en/ams-2-pro/manual/drying-function>, updated 2026-12-28) gives
/// `01.01.03.00` in both of its lists. The H3C release notes for that version
/// (<https://wiki.bambulab.com/en/h3c/manual/firmware-release-history>, undated) announce drying for
/// auxiliary AMS units on PrintTool 1. Neither says whether the built-in AMS 3H dried remotely
/// before it. A reported `fun2` bit 5 overrides this for idle drying, and `MOCK-H3C.json` has it set.
pub const H3C_MIN_REMOTE_DRY_FIRMWARE: &str = "01.01.03.00";

/// H3C: CoreXY tool changer with a nine-dock hotend rack and no fixed hotend.
///
/// - **Feedrates** are the 0.4 mm nozzle profile's `machine_max_speed_x`/`_y` 1400 (also the spec
///   sheet's toolhead maximum), `_z` 35 and `_e` 30. The 0.2 mm nozzle profile lists 1000 and 30
///   for X/Y and Z; the row is per model, so it doesn't apply that.
/// - **`door`**: the spec sheet confirms the sensor. That it reports in `Stat` is presumed from the
///   other newer models; no capture with the door open exists.
/// - **AMS pool** is 4 external AMS, AMS 2 Pro or AMS-HT units in total, all feeding PrintTool 1
///   (<https://wiki.bambulab.com/en/h3c/manual/ams-connection-guide>). The built-in AMS 3H
///   (unit 32) is outside the pool.
/// - **Drying** is gated on [`H3C_MIN_REMOTE_DRY_FIRMWARE`].
/// - **`buzzer`** is false: no source records one.
/// - **Fans** are the two auxiliary fans (port 2 right, port 10 left, `N10.json`) and the port-3
///   exhaust fan. `N10.json` doesn't name port 3, but the spec sheet lists an exhaust fan and
///   `MOCK-H3C.json` reports it (`device.airduct.parts` id `48`, controllable in mode 0 only).
///   The port-15 "Chamber" fan has no `FanTarget`.
pub(crate) const H3C: ModelQuirks = ModelQuirks {
    sliced_for: &["N10"],
    slicer_models: &[SlicerModel {
        name: "Bambu Lab H3C",
        printer_model_id: "N10",
    }],
    door: DoorSensor::Stat,
    chamber_temperature_sensor: true,
    nozzles: NozzleLayout::Rack {
        docks: H3C_RACK_DOCKS,
        fixed_hotend: false,
    },
    airduct_mode: true,
    store_sent_files: true,
    print_without_card: Some(true),
    ai_monitoring: true,
    auxiliary_fan: true,
    auxiliary2_fan: true,
    chamber_exhaust_fan: true,
    auto_flow_calibration: true,
    filament_weight_edit: true,
    filament_weight_edit_rfid: true,
    buzzer: false,
    ..ModelQuirks::new(
        SafetyLimits {
            volume: BuildVolume {
                x: H3C_X_MAX,
                y: H3C_Y_MAX,
                z: H3C_Z_MAX,
            },
            nozzle_temp_max: H3C_NOZZLE_TEMP_MAX,
            bed_temp_max: BedMax::Flat(H3C_BED_TEMP_MAX),
            chamber_heater_temp_max: Some(H3C_CHAMBER_TEMP_MAX),
            bed_on_z: true,
            max_feedrate_xy: FEEDRATE_1400_MM_S,
            max_feedrate_z: FEEDRATE_35_MM_S,
            max_feedrate_e: FEEDRATE_30_MM_S,
        },
        CameraProtocol::Rtsps,
        AmsPoolComposition::Shared {
            max_units: 4,
            ams_lite: AmsLiteSlot::NotSupported,
        },
        DryRule::Firmware {
            min: H3C_MIN_REMOTE_DRY_FIRMWARE,
            in_first_release: false,
        },
    )
};
