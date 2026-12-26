//! # Types & Telemetry Schemas
//!
//! Shared data types used across the crate — most importantly [`PrinterTelemetry`],
//! the deserialized form of the JSON state reports the printer pushes over MQTT.
//! Also includes [`VersionInfo`] for firmware version queries and AMS/device
//! sub-structures like [`AmsTray`], [`DeviceTelemetry`], and [`ExtruderInfo`].

pub mod control;
pub mod drying;
pub mod telemetry;
pub mod version;

pub use drying::{DEFAULT_COMMAND_COOLING_TEMP, DryingMaterial, GenericFilament};

pub use control::{
    BuzzerMode, CalibrationOption, FanTarget, LedNode, LightMode, PrintSpeed, PrintStatus,
};
pub use telemetry::{
    AirPurifierTelemetry, AirductCollection, AirductFanControl, AirductModeListEntry, AirductPart,
    AmsDryFanStatus, AmsDrySetting, AmsDryStatus, AmsDrySubStatus, AmsFilamentStep,
    AmsStatusReport, AmsTaskRunStatus, AmsTray, AmsTrayPrintStatus, AmsUnit, AmsUnitModel, AmsZone,
    BedInfo, BedTelemetry, CamTelemetry, CtcInfo, CtcTelemetry, DeviceTelemetry, DryBlockReason,
    DryingStartResult, ExtToolTelemetry, ExtruderCollection, ExtruderInfo, ExtrusionDirection,
    FilamentEngagement, HmsEntry, HolderTelemetry, HtDryerTelemetry, IpcamTelemetry, LightReport,
    NetInfo, NozzleCollection, NozzleFlow, NozzleInfo, NozzleTool, PrinterTelemetry,
    RackHotendTempState, RackStatus, RackType, RefillColor, RefillGroup, RefillInfo, RefillNozzle,
    RefillOrigin, RefillSlot, RefillSpool, SdcardState, TelemetryReport, VirtualTray, WireTemp,
    WireWord, XcamDetector, XcamSensitivity, XcamTelemetry, is_developer_mode,
};
pub use telemetry::{HeaterTemps, NozzleTemps, hex_bit, unpack_temperature};
pub use version::{VersionInfo, VersionModule};
