//! # P3 Series (P3C) Quirks
//!
//! The P3C is a tool changer with a seven-dock hotend rack and no fixed hotend, so every hotend
//! is a rack position (ids `16..=22`, [`ModelQuirks::rack_nozzle_ids`]). Its facts come from
//! BambuStudio's `resources/printers/N11.json` (a copy of the H3C's `N10.json` with the
//! differences listed on `P3C`) and its `Bambu Lab P3C 0.4 nozzle.json` machine profile; see
//! `MODEL_MATRIX.csv`. bambuddy records the model from a P3C support-package capture (firmware
//! 01.01.00.00), and ha-bambulab has synthetic support. Bambu Lab's P3C spec sheet confirms the
//! build volume, temperature ceilings, tool count and the lack of a chamber heater.

use crate::ams::{AmsLiteSlot, AmsPoolComposition};
use crate::camera::CameraProtocol;
use crate::quirks::{
    BedMax, BuildVolume, DoorSensor, DryRule, FEEDRATE_30_MM_S, FEEDRATE_35_MM_S,
    FEEDRATE_1400_MM_S, ModelQuirks, NozzleLayout, SafetyLimits, SlicerModel,
};

/// P3C build volume X (mm), `printable_area` that `Bambu Lab P3C 0.4 nozzle.json` inherits from `fdm_bbl_3dp_001_common.json`.
pub const P3C_X_MAX: f32 = 256.0;
/// P3C build volume Y (mm), `printable_area` that `Bambu Lab P3C 0.4 nozzle.json` inherits from `fdm_bbl_3dp_001_common.json`.
pub const P3C_Y_MAX: f32 = 256.0;
/// P3C build volume Z (mm), `printable_height` of BambuStudio's `Bambu Lab P3C 0.4 nozzle.json`.
pub const P3C_Z_MAX: f32 = 260.0;
/// P3C nozzle temperature ceiling (°C), `nozzle_temp_range` in BambuStudio's `N11.json`.
pub const P3C_NOZZLE_TEMP_MAX: u16 = 300;
/// P3C bed temperature ceiling (°C), `bed_temp_range` in BambuStudio's `N11.json`.
pub const P3C_BED_TEMP_MAX: u16 = 110;
/// Rack docks on the P3C, `default_nozzle_count` in BambuStudio's `N11.json`.
pub const P3C_RACK_DOCKS: u8 = 7;

/// Minimum firmware Bambu Lab states for remote AMS drying, and drying while printing, on the P3C.
///
/// P3C `01.01.00.00` (2026-11-24, <https://wiki.bambulab.com/en/p3c/manual/firmware-release-history>)
/// adds the optional dryer module and drying in auxiliary AMS units. Bambu Lab's *Filament drying
/// guide for AMS 2 Pro and AMS HT*
/// (<https://wiki.bambulab.com/en/ams-2-pro/manual/drying-function>, updated 2026-12-28) gives the
/// same minimum in both of its lists. It is the oldest release listed but not the first firmware:
/// its notes describe upgrading from the factory version.
pub const P3C_MIN_REMOTE_DRY_FIRMWARE: &str = "01.01.00.00";

/// P3C: tool changer with a seven-dock hotend rack and no fixed hotend.
///
/// Differs from the H3C (`N10.json`) in `N11.json` as follows:
///
/// - **Rack** has 7 docks (`default_nozzle_count`), not 9. The nozzle ids `16..=22` and the
///   external input ids `249..=255` are derived from [`NozzleLayout::Rack`] with
///   `fixed_hotend: false`, not stated by BambuStudio's profiles. They are seen in the bambuddy
///   capture (`vt_tray` `249..=255`, rack PrintTools `16..=20`) and agree with BambuStudio
///   `DevNozzle::GetRelatedExtSlot` (`255 - addr_id`).
/// - **Temperatures** top out at 300 °C nozzle and 110 °C bed (`nozzle_temp_range`,
///   `bed_temp_range`).
/// - **Chamber temperature** is not editable (`support_chamber_temp_edit: false`, no edit
///   range), so `chamber_heater_temp_max` is `None`. The chamber temperature sensor stays.
/// - **Fans** are port 2 right auxiliary, port 10 left auxiliary and port 3 exhaust (`Exhaust`
///   in fan mode 0, `Filter` in mode 1), so `chamber_exhaust_fan` is true. There is no port-15
///   "Chamber" fan. The left auxiliary fan is an optional purchase (Bambu Lab's P3C FAQ,
///   <https://wiki.bambulab.com/en/p3c/manual/faq>), so `auxiliary2_fan` means the printer has
///   the port, not that a fan is fitted.
///
/// Decisions shared with the H3C:
///
/// - **Feedrates** are the 0.4 mm nozzle profile's `machine_max_speed_x`/`_y` 1400 (also the spec
///   sheet's toolhead maximum), `_z` 35 and `_e` 30.
/// - **`door`**: the spec sheet confirms the sensor. That it reports in `Stat` is presumed from the
///   other newer models; no capture with the door open exists.
/// - **Camera** is `Rtsps`, inferred: the `ipcam` block of `N11.json` is identical to the
///   H3C's, and no capture exists.
/// - **AMS pool** is 4 external AMS, AMS 2 Pro or AMS-HT units in total, all feeding PrintTool 1
///   (<https://wiki.bambulab.com/en/p3c/manual/ams-connection-guide>). The built-in AMS 3P
///   (unit `33`) is outside the pool.
/// - **Drying** is gated on [`P3C_MIN_REMOTE_DRY_FIRMWARE`].
/// - **`buzzer`** is false: no source records one.
pub(crate) const P3C: ModelQuirks = ModelQuirks {
    sliced_for: &["N11"],
    slicer_models: &[SlicerModel {
        name: "Bambu Lab P3C",
        printer_model_id: "N11",
    }],
    door: DoorSensor::Stat,
    chamber_temperature_sensor: true,
    nozzles: NozzleLayout::Rack {
        docks: P3C_RACK_DOCKS,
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
                x: P3C_X_MAX,
                y: P3C_Y_MAX,
                z: P3C_Z_MAX,
            },
            nozzle_temp_max: P3C_NOZZLE_TEMP_MAX,
            bed_temp_max: BedMax::Flat(P3C_BED_TEMP_MAX),
            chamber_heater_temp_max: None,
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
            min: P3C_MIN_REMOTE_DRY_FIRMWARE,
            in_first_release: false,
        },
    )
};
