//! # Diagnostics & Calibration
//!
//! Tools for interpreting printer health alerts and managing calibration data.
//!
//! The [`hms`] submodule decodes HMS (Health Management System) fault codes and print
//! error registers into human-readable alerts with severity levels. The [`kprofile`]
//! submodule manages Linear Advance (K-factor) calibration profiles — querying the
//! printer's stored profiles, creating new ones, and deleting them (with separate
//! request types for standard and IDEX platforms).

pub mod hms;
pub mod kprofile;
pub(crate) mod kprofile_scope;

pub use hms::{
    DecodedHmsAlert, DecodedPrintError, HMS_WIKI_HOME_URL, HmsSeverity, HmsWikiLanguage,
    decode_hms_alert, decode_print_error,
};
pub use kprofile::{
    CaliSelAddress, ExtrusionCaliGetRequest, ExtrusionCaliGetResponse, ExtrusionCaliSelRequest,
    ExtrusionCaliSetRequest, IdexCaliDelEntry, IdexCaliDelRequest, KProfileEntry, RackNozzle,
    StandardCaliDelEntry, StandardCaliDelRequest, is_setting_id_valid,
};
pub use kprofile_scope::KProfileScope;
