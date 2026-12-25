//! # AMS Filament System
//!
//! Helpers for working with Bambu Lab's Automatic Material System.
//!
//! Handles the mapping between slicer material slots and physical AMS tray positions,
//! including multi-AMS index resolution, spool presence detection, and stale tray data
//! cleanup. Supports standard AMS units, AMS-HT dry chambers, and virtual external spools.

pub mod auto_map;
mod fila_switch;
pub(crate) mod ids;
pub mod mapping;
pub(crate) mod mapping_check;
pub mod parser;

pub use auto_map::{
    AmsMappingResult, FilamentMatch, MappingNozzles, RackMapping, color_distance,
    derive_ams_mapping,
};
pub use fila_switch::LoadExtruderRequirement;
pub(crate) use fila_switch::load_extruder_requirement;
pub use ids::{is_ams_ht_id, normalize_ams_unit_id};
pub use mapping::{
    AmsEntryKind, AmsLiteSlot, AmsMapping2Entry, AmsPoolComposition, MaterialSource,
    build_ams_mapping, build_ams_mapping2, classify_mapping2_entry, is_ams_pool_composition_valid,
    is_external_spool_safety_valid, is_external_spool_safety_valid_flat,
};
pub use mapping_check::{MappingFinding, MappingIssue};
pub use parser::{
    clean_stale_tray_data, evaluate_spool_presence, resolve_global_tray_id,
    resolve_global_tray_id_for, resolve_printing_global_id, slot_label,
};
