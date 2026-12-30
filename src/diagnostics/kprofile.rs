//! # Linear Advance (Pressure Advance / K-Profile) Calibration Database Builders
//!
//! Exposes command serialization schemas and validation checks to manage stored
//! pressure-advance calibration profiles on the printer's onboard EEPROM [REF-DIAG-KPROF].
//!
//! ## Structural Guidelines & Constraints
//! * **Setting ID Validation**: Refuses an empty `setting_id`. The id is the filament preset's own
//!   id (e.g. `"GFSA00"` for a system preset, `"PFUS..."` for a user preset), so no fixed format
//!   is enforced.
//! * **Polymorphic Deletions**: Separate deletion entry types for single-nozzle platforms (which
//!   also carry `setting_id`) and dual-nozzle IDEX platforms, both sent flat in `print`.

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::client::CommandOutcome;
use crate::client::command::{decode_verdict, parse_command_echo};
use crate::error::Error;
use crate::mqtt::commands::ClampedTaskId;
use crate::types::telemetry::{
    deserialize_permissive_opt_int, deserialize_permissive_opt_string,
    deserialize_permissive_string,
};

/// Reports whether a calibration profile `setting_id` is acceptable, which is any non-empty string.
///
/// `setting_id` is the filament preset's own id: a system preset such as `"GFSA00"`, or a user
/// preset such as `"PFUS..."`. BambuStudio sends it unchanged from `filament_preset->setting_id`
/// (`MachineObject::command_set_pa_calibration` in `DeviceManager.cpp`, fed by
/// `cache_preset_info` in `CalibrationWizard.cpp`). No format rule is known, so only an empty id
/// is refused [REF-DIAG-KPROF].
#[must_use]
pub fn is_setting_id_valid(setting_id: &str) -> bool {
    !setting_id.is_empty()
}

/// `Ok(())` if `setting_id` passes [`is_setting_id_valid`], else an [`Error::InvalidArgument`].
///
/// Shared by `ExtrusionCaliSetRequest::new` and `StandardCaliDelRequest::new`.
fn ensure_valid_setting_id(setting_id: &str) -> Result<(), Error> {
    if is_setting_id_valid(setting_id) {
        Ok(())
    } else {
        Err(Error::InvalidArgument(
            "setting_id must not be empty".into(),
        ))
    }
}

// ============================================================================
// 1. Database Representation Structs
// ============================================================================

/// Structured representation of a Linear Advance calibration profile entry on the printer.
///
/// Every field is optional on the read side, defaulting as BambuStudio's
/// `from_json(PACalibResult)` does (`DevCalib.cpp`): one entry missing a key must not fail
/// the whole `extrusion_cali_get` reply, which `get_k_profiles` would then wait out as a timeout
/// (#314).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct KProfileEntry {
    /// Database index corresponding to the stored slot (-1 indicates a fresh write, and is the
    /// default when the key is absent).
    ///
    /// Not serialized when negative: BambuStudio writes `cali_idx` only when it is `>= 0`, and
    /// leaving it out makes the printer allocate the next free slot.
    #[serde(skip_serializing_if = "is_negative")]
    pub cali_idx: i32,
    /// Preset identifier associated with the base filament category (e.g. `"GFA01"`).
    pub filament_id: String,
    /// Physical orifice size matching the calibrated tool (e.g. `"0.4"`).
    ///
    /// Single-nozzle firmware omits this field per-entry (it only sets it once at the
    /// `ExtrusionCaliGetResponsePayload` envelope level) — callers reading a parsed response
    /// must fall back to the envelope's `nozzle_diameter` when this is `None`.
    ///
    /// `skip_serializing_if` matters on the write side: this same struct is the element type
    /// of `extrusion_cali_set`'s `filaments` array, so round-tripping an entry read back from
    /// single-nozzle firmware would otherwise emit `"nozzle_diameter":null` — a shape neither
    /// the read side nor `reference/07_diagnostics_hms.md` §7.2 ever shows.
    ///
    /// Bound permissively: firmware may send a diameter as a bare JSON number (`0.4`) rather
    /// than the quoted form the captures show, and a strict `Option<String>` fails the whole
    /// response on that shape rather than just this field.
    #[serde(
        deserialize_with = "deserialize_permissive_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub nozzle_diameter: Option<String>,
    /// System designation of the target hotend profile structure (e.g. `"HS00-0.4"`).
    ///
    /// **The leading two characters are a flow code**, not a hardware id: `HH` = high flow,
    /// `HS` = standard. BambuStudio also reads `HE` as high flow (P1 high-flow PA profiles);
    /// `reference/07_diagnostics_hms.md` §7.2 lists every code. A printer can hold profiles for both against one diameter — an H2D was
    /// observed with 102 high-flow entries against 6 standard ones — and the same filament
    /// reads a different `k_value` through each, so the code is load-bearing when resolving a
    /// slot to a profile.
    ///
    /// Two traps follow from that:
    ///
    /// * The **fitted** nozzle reports `HH01`, not `HH00`. Compare on the first **two**
    ///   characters only; the trailing digits are the nozzle material (`01` = hardened steel),
    ///   which BambuStudio always writes as `00` in a K-profile `nozzle_id`.
    /// * Some models declare this **empty on every profile** — an X1C was probed live with all
    ///   eight entries empty here, against a four-digit `cali_idx` and a populated `setting_id`.
    ///   Handle the emptiness directly; a model-capability flag is the wrong thing to gate on.
    ///
    /// See `reference/07_diagnostics_hms.md` §7.2 for the full slot-resolution rule, including
    /// why `cali_idx` alone does not identify a profile.
    pub nozzle_id: String,
    /// Carriage layout indicator (0 = Right/Primary extruder, 1 = Left/Deputy extruder).
    pub extruder_id: u8,
    /// Custom user-defined name assigned to label the profile slot.
    pub name: String,
    /// Calibrated Linear Advance constant serialized as a float string.
    ///
    /// Bound permissively for the same reason as [`nozzle_diameter`](Self::nozzle_diameter):
    /// firmware may send the numeric form (`0.02`) on the read side. A number is rendered back
    /// to its decimal text, so callers see one representation either way. `"0"` when absent,
    /// matching BambuStudio's `0.0` default.
    #[serde(deserialize_with = "deserialize_permissive_string")]
    pub k_value: String,
    /// Extrusion coefficient parameters.
    ///
    /// Always serialized: `None` is written as `"0.0"`, which is what BambuStudio sends on a
    /// manual save.
    #[serde(
        deserialize_with = "deserialize_permissive_opt_string",
        serialize_with = "serialize_n_coef"
    )]
    pub n_coef: Option<String>,
    /// The filament preset's own id: a system preset such as `"GFSA00"`, or a user preset such
    /// as `"PFUS..."`.
    ///
    /// BambuStudio sends `filament_preset->setting_id` here (`MachineObject::command_set_pa_calibration`,
    /// `DeviceManager.cpp`). It is the same string `ams_filament_setting` sends.
    pub setting_id: String,
    /// AMS unit the profile is tied to (default 0). Always serialized.
    pub ams_id: i32,
    /// Tray the profile is tied to (default 0). Always serialized.
    ///
    /// `0` for a profile not tied to a tray, as BambuStudio's `PACalibResult` (`Calib.hpp`) and
    /// bambuddy send. Avoid `-1`: at least X1C firmware spuriously reports `result: "fail"` for
    /// `extrusion_cali` writes using `tray_id: -1` even though the write still applies, so the
    /// ack `result` is not authoritative for such a write without cross-checking the profile
    /// actually landed.
    pub tray_id: i32,
    /// Unit-local slot the profile is tied to (default 0). Always serialized.
    pub slot_id: i32,
    /// Position of the nozzle the profile belongs to, or `None` when it names none.
    ///
    /// `16 +` the rack slot for a nozzle in a rack. A negative value on the wire means "no
    /// position", as in BambuStudio (`DevCalib.cpp`), and reads as `None`. Keep it, with
    /// [`nozzle_sn`](Self::nozzle_sn), when writing back a profile that was read: without the
    /// pair the profile loses its nozzle.
    #[serde(
        deserialize_with = "deserialize_nozzle_pos",
        skip_serializing_if = "Option::is_none"
    )]
    pub nozzle_pos: Option<i32>,
    /// Serial number of that nozzle, paired with [`nozzle_pos`](Self::nozzle_pos).
    ///
    /// [`ExtrusionCaliSetRequest::new`] drops it when there is no position, and sends it empty
    /// when there is a position but no serial.
    #[serde(
        deserialize_with = "deserialize_permissive_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub nozzle_sn: Option<String>,
}

impl KProfileEntry {
    /// Returns the physical nozzle this profile belongs to, or `None` when it names none.
    ///
    /// Pass it to `PrinterClient::select_k_profile()` when selecting this profile.
    #[must_use]
    pub fn rack_nozzle(&self) -> Option<RackNozzle<'_>> {
        self.nozzle_pos
            .filter(|pos| *pos >= 0)
            .map(|position| RackNozzle {
                position,
                serial: self.nozzle_sn.as_deref(),
            })
    }
}

/// The physical nozzle a K-profile belongs to, on a machine that files profiles per nozzle.
///
/// Sent as `nozzle_pos` and `nozzle_sn`. Get one from [`KProfileEntry::rack_nozzle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RackNozzle<'a> {
    /// Wire `nozzle_pos`: `16 +` the rack slot for a nozzle in a rack. Not sent when negative.
    pub position: i32,
    /// Wire `nozzle_sn`, or `None` when the printer reported no serial, which is sent as `""`.
    pub serial: Option<&'a str>,
}

/// `serde` helper: read a `nozzle_pos`, with a negative one as `None`.
fn deserialize_nozzle_pos<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i32>, D::Error> {
    Ok(deserialize_permissive_opt_int::<D, i32>(deserializer)?.filter(|pos| *pos >= 0))
}

/// Makes a `nozzle_pos`/`nozzle_sn` pair go out whole or not at all.
///
/// BambuStudio writes both keys when the position is `>= 0`, with an empty serial if it has
/// none, and neither key otherwise (`command_set_pa_calibration`, `DeviceManager.cpp`).
fn normalize_nozzle_pair(nozzle_pos: &mut Option<i32>, nozzle_sn: &mut Option<String>) {
    if nozzle_pos.is_some_and(|pos| pos >= 0) {
        nozzle_sn.get_or_insert_with(String::new);
    } else {
        *nozzle_pos = None;
        *nozzle_sn = None;
    }
}

/// `serde` helper: skip a `cali_idx` that is negative.
fn is_negative(value: &i32) -> bool {
    *value < 0
}

/// `serde` helper: write an absent `n_coef` as `"0.0"`.
fn serialize_n_coef<S: serde::Serializer>(
    value: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(value.as_deref().unwrap_or("0.0"))
}

impl Default for KProfileEntry {
    /// The defaults BambuStudio's `from_json(PACalibResult)` applies (`DevCalib.cpp`):
    /// `cali_idx` `-1` (a fresh write), `k_value` `"0"`, `ams_id`/`tray_id`/`slot_id` `0`,
    /// everything else empty.
    fn default() -> Self {
        Self {
            cali_idx: -1,
            filament_id: String::new(),
            nozzle_diameter: None,
            nozzle_id: String::new(),
            extruder_id: 0,
            name: String::new(),
            k_value: String::from("0"),
            n_coef: None,
            setting_id: String::new(),
            ams_id: 0,
            tray_id: 0,
            slot_id: 0,
            nozzle_pos: None,
            nozzle_sn: None,
        }
    }
}

// ============================================================================
// 2. Query Calibration Database Commands (extrusion_cali_get)
// ============================================================================

/// Inner payload for [`ExtrusionCaliGetRequest`].
#[derive(Debug, Clone, Serialize)]
pub struct ExtrusionCaliGetPayload {
    /// Wire command name, always `"extrusion_cali_get"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Filament preset to scope the query to (e.g. `"GFA01"`), or `None` for the whole table.
    ///
    /// Upstream sends an empty string here when it wants every filament; both shapes are
    /// accepted, and omitting the key entirely reproduces the pre-existing bare request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament_id: Option<String>,
    /// Nozzle diameter to scope the query to (e.g. `"0.4"`).
    ///
    /// **A diameter-scoped response is the complete table for that one diameter**, and it echoes
    /// the *requested* diameter rather than reflecting installed hardware. BambuStudio omits this
    /// on multi-extruder and nozzle-rack machines, where a bare request returns the full table,
    /// and otherwise sends one request per diameter the model supports and merges the replies —
    /// see [REF-DIAG-KPROF].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_diameter: Option<String>,
    /// Which hotend's table to return — `0` = right/main, `1` = left/deputy.
    ///
    /// Scope by extruder on a dual-nozzle machine. Whether a `cali_idx` is unique across hotends
    /// depends on the model: open-bamboo-networking found it unique across both extruders on an
    /// X2D, while an H2C was measured with two profiles sharing an index and differing only by
    /// extruder (`reference/07_diagnostics_hms.md` §7.2 "Resolving a Slot to a Profile"). Sent by
    /// BambuStudio only when it has an extruder to name (`use_extruder_id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extruder_id: Option<u8>,
    /// Flow-type-qualified hotend designation, e.g. `"HS00-0.4"` or `"HH00-0.4"`.
    ///
    /// The leading two characters are the flow code — `HH` high flow, `HS` standard — and a
    /// printer can hold profiles for both against one diameter, with the same filament reading
    /// a different K through each. Sent by BambuStudio only when the nozzle volume type is
    /// known (`use_nozzle_volume_type`). See [`KProfileEntry::nozzle_id`] for the comparison
    /// rule and the models that report this empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_id: Option<String>,
    /// Rack position of the target hotend, on a machine with a nozzle rack.
    ///
    /// BambuStudio sends this and [`nozzle_sn`](Self::nozzle_sn) together, and only when it has
    /// a non-negative position — they identify a specific physical hotend rather than a
    /// carriage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_pos: Option<i32>,
    /// Serial number of the target hotend, paired with [`nozzle_pos`](Self::nozzle_pos).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_sn: Option<String>,
}

/// JSON request wrapper to trigger a complete dump of the stored calibration database.
///
/// # Firmware Quirk: Priming Required [REF-DIAG-KPROF]
///
/// The firmware ignores the first `extrusion_cali_get` command received after MQTTS
/// connection establishment. A dummy "priming" request must be sent first before the
/// real query will receive a response. `PrinterClient::get_k_profiles()` handles this
/// automatically — use `set_k_profile_primed(true)` to opt out if you manage priming
/// yourself.
pub type ExtrusionCaliGetRequest = crate::mqtt::commands::Print<ExtrusionCaliGetPayload>;

impl ExtrusionCaliGetRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "extrusion_cali_get";

    /// Builds an `extrusion_cali_get` request.
    ///
    /// `filament_id` and `nozzle_diameter` scope the query; both are omitted from the wire when
    /// `None`, which reproduces the bare request shape exactly. Whether to scope by diameter
    /// depends on the machine — see [`ExtrusionCaliGetPayload::nozzle_diameter`].
    ///
    /// Callers should prefer `PrinterClient::get_k_profiles()`, which handles the priming quirk
    /// documented above.
    pub fn new(
        filament_id: Option<&str>,
        nozzle_diameter: Option<&str>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            print: ExtrusionCaliGetPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                filament_id: filament_id.map(String::from),
                nozzle_diameter: nozzle_diameter.map(String::from),
                extruder_id: None,
                nozzle_id: None,
                nozzle_pos: None,
                nozzle_sn: None,
            },
        }
    }

    /// Scopes the query to one hotend, for a dual-nozzle machine where a `cali_idx` may not be
    /// unique across extruders on every model. `0` = right/main, `1` = left/deputy.
    #[must_use]
    pub fn with_extruder_id(mut self, extruder_id: u8) -> Self {
        self.print.extruder_id = Some(extruder_id);
        self
    }

    /// Scopes the query to one flow type, e.g. `"HS00-0.4"` (standard) or `"HH00-0.4"` (high
    /// flow) — see [`ExtrusionCaliGetPayload::nozzle_id`].
    #[must_use]
    pub fn with_nozzle_id(mut self, nozzle_id: &str) -> Self {
        self.print.nozzle_id = Some(String::from(nozzle_id));
        self
    }

    /// Names a specific physical hotend by rack position and serial. BambuStudio sends these
    /// two together and only for a non-negative position.
    #[must_use]
    pub fn with_nozzle_rack_position(mut self, nozzle_pos: i32, nozzle_sn: &str) -> Self {
        self.print.nozzle_pos = Some(nozzle_pos);
        self.print.nozzle_sn = Some(String::from(nozzle_sn));
        self
    }
}

// ============================================================================
// 2b. Query Calibration Database Response (extrusion_cali_get reply)
// ============================================================================

/// Payload envelope returned by the printer in response to `extrusion_cali_get`.
#[derive(Debug, Clone, Deserialize)]
pub struct ExtrusionCaliGetResponsePayload {
    /// Echo of the command name (`"extrusion_cali_get"`).
    pub command: String,
    /// Echo of the original request sequence identifier.
    pub sequence_id: String,
    /// Nozzle diameter filter applied to the returned profile set.
    ///
    /// Permissive for the same reason as [`KProfileEntry::nozzle_diameter`] — a numeric form
    /// here would otherwise fail the entire response envelope.
    #[serde(default, deserialize_with = "deserialize_permissive_opt_string")]
    pub nozzle_diameter: Option<String>,
    /// Complete array of stored calibration profiles matching the active nozzle.
    #[serde(default)]
    pub filaments: Vec<KProfileEntry>,
}

/// JSON response wrapper containing the printer's stored calibration profile database.
#[derive(Debug, Clone, Deserialize)]
pub struct ExtrusionCaliGetResponse {
    /// The `print` namespace envelope wrapping the returned calibration data.
    pub print: ExtrusionCaliGetResponsePayload,
}

impl ExtrusionCaliGetResponse {
    /// Reads an `extrusion_cali_get` reply out of a report-topic payload.
    ///
    /// Works on the payload of a `TelemetryEvent::Command` message and of a
    /// `TelemetryEvent::Unknown` one alike. Single-nozzle firmware omits `nozzle_diameter` per
    /// entry and sets it only on the envelope, so each entry missing one is filled from the
    /// envelope (see [`KProfileEntry::nozzle_diameter`]).
    ///
    /// - `None`: the payload is not an `extrusion_cali_get` reply (another or no `command`, or
    ///   not JSON).
    /// - `Some(Err(Error::Serialization(_)))`: it names `extrusion_cali_get` but doesn't parse.
    /// - `Some(Err(Error::ProtocolViolation(_)))`: the printer refused the query because it wasn't
    ///   signed ([`CommandRefusal::signing_refusal`](crate::client::CommandRefusal::signing_refusal)),
    ///   as a P1S with Developer Mode off does.
    /// - `Some(Ok(_))`: parsed. A P1S with no profiles stored answers `result: "fail"` with an
    ///   empty `reason`; that is an empty table, not an error.
    ///
    /// The `sequence_id` is not checked; matching a reply to a request is the command handle's job.
    #[must_use]
    pub fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>> {
        let value: serde_json::Value = serde_json::from_slice(payload).ok()?;
        if value.get("print")?.get("command")?.as_str()? != ExtrusionCaliGetRequest::COMMAND {
            return None;
        }
        if let Some(CommandOutcome::Refused(refusal)) =
            parse_command_echo(payload).map(|echo| decode_verdict(&echo))
            && let Some(why) = refusal.signing_refusal()
        {
            return Some(Err(Error::ProtocolViolation(
                format!(
                    "{} refused: {why} (err_code {:?}, reason {:?})",
                    ExtrusionCaliGetRequest::COMMAND,
                    refusal.err_code,
                    refusal.reason
                )
                .into(),
            )));
        }
        Some(
            serde_json::from_value::<Self>(value)
                .map(|mut resp| {
                    let envelope_diameter = resp.print.nozzle_diameter.clone();
                    for entry in &mut resp.print.filaments {
                        if entry.nozzle_diameter.is_none() {
                            entry.nozzle_diameter = envelope_diameter.clone();
                        }
                    }
                    resp
                })
                .map_err(|e| {
                    Error::Serialization(
                        format!("{} response: {e}", ExtrusionCaliGetRequest::COMMAND).into(),
                    )
                }),
        )
    }
}

// ============================================================================
// 3. Save or Write Calibration Commands (extrusion_cali_set)
// ============================================================================

/// Inner payload for [`ExtrusionCaliSetRequest`].
#[derive(Debug, Clone, Serialize)]
pub struct ExtrusionCaliSetPayload {
    /// Wire command name, always `"extrusion_cali_set"`.
    pub command: &'static str,
    /// Calibration profile entries to write. Multiple entries support IDEX multi-nozzle writes.
    pub filaments: Vec<KProfileEntry>,
    /// Print-level nozzle diameter, taken from the first entry's `nozzle_diameter` as
    /// BambuStudio does. Omitted when that is `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_diameter: Option<String>,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// JSON request wrapper to create or overwrite calibration profile allocations.
pub type ExtrusionCaliSetRequest = crate::mqtt::commands::Print<ExtrusionCaliSetPayload>;

impl ExtrusionCaliSetRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "extrusion_cali_set";

    /// Builds a secure write-transaction payload targeting physical EEPROM slots.
    ///
    /// Refuses any profile with an empty `setting_id`. Supports multi-profile writes for IDEX
    /// platforms. The print-level `nozzle_diameter` is the first entry's. Each entry's
    /// `nozzle_pos`/`nozzle_sn` pair is sent when it names a position.
    pub fn new(
        mut profiles: Vec<KProfileEntry>,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Result<Self, Error> {
        for profile in &mut profiles {
            ensure_valid_setting_id(&profile.setting_id)?;
            normalize_nozzle_pair(&mut profile.nozzle_pos, &mut profile.nozzle_sn);
        }

        let nozzle_diameter = profiles.first().and_then(|p| p.nozzle_diameter.clone());
        Ok(Self {
            print: ExtrusionCaliSetPayload {
                command: Self::COMMAND,
                nozzle_diameter,
                filaments: profiles,
                sequence_id: sequence_id.into(),
            },
        })
    }
}

// ============================================================================
// 3b. Bind Calibration Profile to AMS Slot (extrusion_cali_sel)
// ============================================================================

/// Inner payload for [`ExtrusionCaliSelRequest`].
#[derive(Debug, Clone, Serialize)]
pub struct ExtrusionCaliSelPayload {
    /// Wire command name, always `"extrusion_cali_sel"`.
    pub command: &'static str,
    /// Target AMS/external-spool address — see the addressing cheat-sheet on [`ExtrusionCaliSelRequest::new`].
    pub ams_id: i32,
    /// Absolute global tray ID (not local slot index).
    pub tray_id: i32,
    /// Local slot within the unit: `0..=3` on a standard AMS or an AMS Lite on an A2L, `0` on
    /// an AMS-HT or external spool. BambuStudio (`DeviceManager.cpp`) and bambuddy
    /// both send it alongside the global `tray_id` (#315).
    pub slot_id: i32,
    /// Index of the calibration entry within the target's profile database (`KProfileEntry::cali_idx`).
    pub cali_idx: i32,
    /// Filament preset ID this K-profile applies to (`KProfileEntry::filament_id`).
    pub filament_id: String,
    /// Nozzle diameter this K-profile applies to (`KProfileEntry::nozzle_diameter`).
    pub nozzle_diameter: String,
    /// Position of the nozzle this K-profile belongs to (`KProfileEntry::nozzle_pos`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_pos: Option<i32>,
    /// Serial number of that nozzle (`KProfileEntry::nozzle_sn`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_sn: Option<String>,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// JSON request wrapper to bind a stored K-profile calibration entry to an AMS material slot [REF-AMS-MAP].
///
/// The `setting_id` field is intentionally omitted from this payload to prevent
/// database mislinking on the motion board.
pub type ExtrusionCaliSelRequest = crate::mqtt::commands::Print<ExtrusionCaliSelPayload>;

impl ExtrusionCaliSelRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "extrusion_cali_sel";

    /// Creates a request payload to bind a stored K-profile calibration entry to an AMS
    /// material slot.
    ///
    /// **IDEX External-Spool Addressing Cheat-Sheet [REF-MQTT-LIFECYCLE]:** external-spool
    /// addressing differs by command family — this rule is *not* the same one used by
    /// `ams_filament_setting` (filament configuration, see
    /// [`crate::mqtt::AmsFilamentSettingRequest::new`]):
    /// * `extrusion_cali_sel` (this command) — Single-Nozzle Platforms: `ams_id: 255` /
    ///   `tray_id: 255` (BambuStudio `DevFilaSystem::ParseVirtualTrayInfos`,
    ///   `AMSMaterialsSetting::save_pa_profile_selection`). Dual-Nozzle IDEX: Ext-L requires `ams_id: 254` / `tray_id: 254`;
    ///   Ext-R requires `ams_id: 255` / `tray_id: 255`. **Warning:** targeting the wrong
    ///   address for Ext-R on IDEX machines mis-routes the pressure advance profile to
    ///   the left carriage (Ext-L) EEPROM, leaving the primary right carriage completely
    ///   uncalibrated.
    /// * `ams_filament_setting` — Single-Nozzle Platforms: `ams_id: 255` / `tray_id: 254`.
    ///   Dual-Nozzle IDEX: both Ext-L (`ams_id: 254`) and Ext-R (`ams_id: 255`) require
    ///   `tray_id: 254`, never `0` (BUG-117 / BambuStudio `DeviceManager.cpp`).
    ///
    /// The address is a [`CaliSelAddress`], which derives the wire `ams_id`, global `tray_id` and
    /// local `slot_id` from a unit and slot, so the three can't disagree (#397).
    pub fn new(
        address: CaliSelAddress,
        cali_idx: i32,
        filament_id: &str,
        nozzle_diameter: &str,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self {
            print: ExtrusionCaliSelPayload {
                command: Self::COMMAND,
                ams_id: i32::from(address.ams_id),
                tray_id: i32::from(address.tray_id),
                slot_id: i32::from(address.slot_id),
                cali_idx,
                filament_id: String::from(filament_id),
                nozzle_diameter: String::from(nozzle_diameter),
                nozzle_pos: None,
                nozzle_sn: None,
                sequence_id: sequence_id.into(),
            },
        }
    }

    /// Names the physical nozzle the profile belongs to ([`KProfileEntry::rack_nozzle`]).
    ///
    /// A negative position names none, so nothing is sent for it.
    #[must_use]
    pub fn with_rack_nozzle(mut self, nozzle: RackNozzle<'_>) -> Self {
        self.print.nozzle_pos = Some(nozzle.position);
        self.print.nozzle_sn = nozzle.serial.map(String::from);
        normalize_nozzle_pair(&mut self.print.nozzle_pos, &mut self.print.nozzle_sn);
        self
    }
}

/// The three address fields of an `extrusion_cali_sel`, derived from a unit and its local slot.
///
/// The wire `tray_id` is the global tray from
/// [`resolve_global_tray_id`](crate::ams::resolve_global_tray_id): `ams_id * 4 + slot` on a
/// standard unit (`reference/05_materials_ams.md` §5.3's `"ams_id": 0, "tray_id": 1` example is
/// unit 0 slot 1), `24 + slot` on an A2L-attached AMS Lite (BambuStudio's `GetTrayIndexMap`,
/// `DevFilaSystem.cpp`), the `ams_id` itself on an AMS-HT (slot 0 only) or an external
/// holder (slot ignored) — which gives the cheat-sheet pairs on [`ExtrusionCaliSelRequest::new`].
/// `slot_id` is the unit-local slot BambuStudio and bambuddy send beside it (#315): the caller's
/// slot on a four-slot unit, `0` on an AMS-HT or external holder. `ams_id` is the wire form (an
/// A2L's AMS Lite is `16`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CaliSelAddress {
    ams_id: u8,
    tray_id: u8,
    slot_id: u8,
}

impl CaliSelAddress {
    /// Derives the address of slot `slot_id` on the unit at `ams_id` (telemetry or wire form).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when no tray answers to that unit and slot.
    pub fn new(ams_id: u8, slot_id: u8) -> Result<Self, Error> {
        Self::build(
            ams_id,
            slot_id,
            crate::ams::ids::is_external_spool_id(ams_id),
            |unit| crate::ams::resolve_global_tray_id(unit, slot_id),
        )
    }

    /// Derives the address as [`new`](Self::new) does, also accepting the external inputs `quirks` reports.
    ///
    /// On a rack with no fixed hotend, inputs `247..=253` (H3C) or `249..=253` (P3C) address like
    /// `254`/`255`: `tray_id` and `ams_id` are the
    /// input's own id and `slot_id` is `0`, because BambuStudio's `GetTrayIndexMap`
    /// (`DevFilaSystem.cpp`) maps every virtual tray to `{id, 0}`, and `extrusion_cali_sel` takes
    /// its `tray_id` from there (`AMSMaterialsSetting.cpp`).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when no tray answers to that unit and slot.
    pub fn new_for(
        quirks: &crate::quirks::ModelQuirks,
        ams_id: u8,
        slot_id: u8,
    ) -> Result<Self, Error> {
        Self::build(
            ams_id,
            slot_id,
            quirks.is_external_spool_id(ams_id),
            |unit| crate::ams::resolve_global_tray_id_for(quirks, unit, slot_id),
        )
    }

    fn build(
        ams_id: u8,
        slot_id: u8,
        external: bool,
        resolve: impl FnOnce(u8) -> Option<u8>,
    ) -> Result<Self, Error> {
        use crate::ams::ids::{
            VALID_AMS_IDS_TEXT, is_ams_ht_id, is_valid_ams_id, normalize_ams_unit_id, wire_ams_id,
        };
        let tray_id = (is_valid_ams_id(ams_id) || external)
            .then(|| resolve(normalize_ams_unit_id(ams_id)))
            .flatten()
            .ok_or_else(|| {
                Error::InvalidArgument(
                    format!(
                        "ams_id {ams_id} slot_id {slot_id} is not a tray (ams_id {VALID_AMS_IDS_TEXT})"
                    )
                    .into(),
                )
            })?;
        let local_slot = if is_ams_ht_id(ams_id) || external {
            0
        } else {
            slot_id
        };
        Ok(Self {
            ams_id: wire_ams_id(ams_id),
            tray_id,
            slot_id: local_slot,
        })
    }
}

// ============================================================================
// 4. Delete Profile Commands (extrusion_cali_del)
// ============================================================================

/// Deletion data fields utilized by standard single-nozzle databases (Schema A).
///
/// Serialized **flat into `print`**, not inside a `filaments` array: BambuStudio, bambuddy and
/// OrcaSlicer all send `extrusion_cali_del` that way (`reference/07_diagnostics_hms.md` §7.2,
/// #313).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StandardCaliDelEntry {
    /// Carriage index of the entry being deleted — `0` on a single-nozzle printer.
    pub extruder_id: u8,
    /// Index of the calibration entry to delete (`KProfileEntry::cali_idx`).
    pub cali_idx: i32,
    /// Filament preset ID of the entry being deleted (`KProfileEntry::filament_id`).
    pub filament_id: String,
    /// Nozzle diameter of the entry being deleted (`KProfileEntry::nozzle_diameter`).
    pub nozzle_diameter: String,
    /// System nozzle profile designation of the entry being deleted (`KProfileEntry::nozzle_id`).
    pub nozzle_id: String,
    /// Setting ID of the entry being deleted, validated by [`is_setting_id_valid`].
    ///
    /// BambuStudio sends none on delete; bambuddy adds it on single-nozzle printers.
    pub setting_id: String,
    /// Position of the nozzle the entry belongs to (`KProfileEntry::nozzle_pos`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_pos: Option<i32>,
    /// Serial number of that nozzle (`KProfileEntry::nozzle_sn`), dropped without a position.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_sn: Option<String>,
}

/// Deletion data fields utilized by dual-nozzle IDEX databases (Schema B).
///
/// Serialized flat into `print`, as [`StandardCaliDelEntry`]. `cali_idx` and `filament_id` are
/// what name the profile; the carriage fields alone name none (#313).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IdexCaliDelEntry {
    /// Index of the calibration entry to delete (`KProfileEntry::cali_idx`).
    pub cali_idx: i32,
    /// Filament preset ID of the entry being deleted (`KProfileEntry::filament_id`).
    pub filament_id: String,
    /// Nozzle diameter of the entry being deleted (`KProfileEntry::nozzle_diameter`).
    pub nozzle_diameter: String,
    /// System nozzle profile designation of the entry being deleted (`KProfileEntry::nozzle_id`).
    pub nozzle_id: String,
    /// Carriage index of the entry being deleted (0 = Right/Primary, 1 = Left/Deputy).
    pub extruder_id: u8,
    /// Position of the nozzle the entry belongs to (`KProfileEntry::nozzle_pos`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_pos: Option<i32>,
    /// Serial number of that nozzle (`KProfileEntry::nozzle_sn`), dropped without a position.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_sn: Option<String>,
}

/// Inner payload for [`StandardCaliDelRequest`].
#[derive(Debug, Clone, Serialize)]
pub struct StandardCaliDelPayload {
    /// Wire command name, always `"extrusion_cali_del"`.
    pub command: &'static str,
    /// The entry to delete, flattened into `print`.
    #[serde(flatten)]
    pub target: StandardCaliDelEntry,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// JSON request wrapper targeting single-nozzle profile deletions (Schema A) [REF-DIAG-KPROF].
pub type StandardCaliDelRequest = crate::mqtt::commands::Print<StandardCaliDelPayload>;

impl StandardCaliDelRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "extrusion_cali_del";

    /// Builds a single-nozzle deletion transaction, refusing an empty `setting_id`.
    pub fn new(
        mut target: StandardCaliDelEntry,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Result<Self, Error> {
        ensure_valid_setting_id(&target.setting_id)?;
        normalize_nozzle_pair(&mut target.nozzle_pos, &mut target.nozzle_sn);

        Ok(Self {
            print: StandardCaliDelPayload {
                command: Self::COMMAND,
                target,
                sequence_id: sequence_id.into(),
            },
        })
    }
}

/// Inner payload for [`IdexCaliDelRequest`].
#[derive(Debug, Clone, Serialize)]
pub struct IdexCaliDelPayload {
    /// Wire command name, always `"extrusion_cali_del"`.
    pub command: &'static str,
    /// The entry to delete, flattened into `print`.
    #[serde(flatten)]
    pub target: IdexCaliDelEntry,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
}

/// JSON request wrapper targeting dual-nozzle IDEX profile deletions (Schema B) [REF-DIAG-KPROF].
pub type IdexCaliDelRequest = crate::mqtt::commands::Print<IdexCaliDelPayload>;

impl IdexCaliDelRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "extrusion_cali_del";

    /// Builds a dual-nozzle carriage deletion transaction keyed on physical coordinates.
    pub fn new(mut target: IdexCaliDelEntry, sequence_id: impl Into<ClampedTaskId>) -> Self {
        normalize_nozzle_pair(&mut target.nozzle_pos, &mut target.nozzle_sn);
        Self {
            print: IdexCaliDelPayload {
                command: Self::COMMAND,
                target,
                sequence_id: sequence_id.into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_unsigned_refusal_is_an_error_and_a_plain_fail_an_empty_table() {
        let read = |fields: &str| {
            let payload = format!(
                r#"{{"print":{{"command":"extrusion_cali_get","sequence_id":"30001"{fields}}}}}"#
            );
            ExtrusionCaliGetResponse::from_reply(payload.as_bytes()).expect("a reply")
        };
        for refused in [
            r#","err_code":84033543"#,
            r#","err_code":84033543,"reason":"""#,
            r#","result":"failed","err_code":84033543,"reason":"mqtt message verify failed""#,
        ] {
            assert!(
                matches!(read(refused), Err(Error::ProtocolViolation(_))),
                "{refused}"
            );
        }
        // What a P1S with no profiles stored answers.
        let empty = read(r#","result":"fail","reason":"""#).expect("an empty table");
        assert!(empty.print.filaments.is_empty());
    }

    #[test]
    fn test_extrusion_cali_get_json() {
        let req = ExtrusionCaliGetRequest::new(None, None, 50001);
        let json = serde_json::to_string(&req).unwrap();
        assert_eq!(
            json,
            r#"{"print":{"command":"extrusion_cali_get","sequence_id":"50001"}}"#
        );
    }

    #[test]
    fn test_extrusion_cali_set_empty_id() {
        let bad_profile = KProfileEntry {
            filament_id: "GFA01".into(),
            nozzle_diameter: Some("0.4".into()),
            nozzle_id: "HS00-0.4".into(),
            name: "Empty ID".into(),
            k_value: "0.022".into(),
            setting_id: String::new(),
            ..Default::default()
        };

        let result = ExtrusionCaliSetRequest::new(vec![bad_profile], 50002);
        assert!(result.is_err());
    }

    #[test]
    fn test_extrusion_cali_set_json_matches_bambustudio_shape() {
        let fresh = KProfileEntry {
            filament_id: "GFA01".into(),
            nozzle_diameter: Some("0.4".into()),
            nozzle_id: "HS00-0.4".into(),
            name: "Fresh".into(),
            k_value: "0.022".into(),
            setting_id: "GFSA00".into(),
            ..Default::default()
        };
        let req = ExtrusionCaliSetRequest::new(vec![fresh.clone()], 50002).unwrap();
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            serde_json::json!({"print": {
                "command": "extrusion_cali_set",
                "nozzle_diameter": "0.4",
                "sequence_id": "50002",
                "filaments": [{
                    "filament_id": "GFA01",
                    "nozzle_diameter": "0.4",
                    "nozzle_id": "HS00-0.4",
                    "extruder_id": 0,
                    "name": "Fresh",
                    "k_value": "0.022",
                    "n_coef": "0.0",
                    "setting_id": "GFSA00",
                    "ams_id": 0,
                    "tray_id": 0,
                    "slot_id": 0
                }]
            }})
        );

        let existing = KProfileEntry {
            cali_idx: 7,
            ..fresh
        };
        let req = ExtrusionCaliSetRequest::new(vec![existing], 50002).unwrap();
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["print"]["filaments"][0]["cali_idx"], 7);
    }

    #[test]
    fn test_cali_sel_address_accepts_the_models_external_inputs() {
        use crate::models::PrinterModel;
        let h3c = PrinterModel::H3C.quirks();
        // BambuStudio's GetTrayIndexMap: a virtual tray is `{id, 0}`, whatever slot was asked.
        assert_eq!(
            CaliSelAddress::new_for(h3c, 247, 3).unwrap(),
            CaliSelAddress {
                ams_id: 247,
                tray_id: 247,
                slot_id: 0
            }
        );
        assert_eq!(
            CaliSelAddress::new_for(h3c, 255, 0).unwrap(),
            CaliSelAddress::new(255, 0).unwrap()
        );
        // Model-free, and on a model without per-dock inputs, 247 is not a tray.
        assert!(CaliSelAddress::new(247, 0).is_err());
        assert!(CaliSelAddress::new_for(PrinterModel::X1C.quirks(), 247, 0).is_err());
        // Bus units resolve as before.
        assert_eq!(
            CaliSelAddress::new_for(h3c, 0, 1).unwrap(),
            CaliSelAddress::new(0, 1).unwrap()
        );
    }

    #[test]
    fn test_extrusion_cali_sel_json() {
        let req = ExtrusionCaliSelRequest::new(
            CaliSelAddress::new(0, 1).unwrap(),
            4,
            "GFA01",
            "0.4",
            40003,
        );
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(r#""command":"extrusion_cali_sel"#));
        assert!(json.contains(r#""ams_id":0"#));
        assert!(json.contains(r#""tray_id":1"#));
        assert!(json.contains(r#""slot_id":1"#));
        assert!(json.contains(r#""cali_idx":4"#));
        assert!(json.contains(r#""filament_id":"GFA01""#));
        assert!(json.contains(r#""nozzle_diameter":"0.4""#));
        // setting_id must be absent to prevent database mislinking
        assert!(!json.contains("setting_id"));
    }

    #[test]
    fn test_standard_cali_del_json() {
        let entry = StandardCaliDelEntry {
            extruder_id: 0,
            cali_idx: 4,
            filament_id: "GFA01".into(),
            nozzle_diameter: "0.4".into(),
            nozzle_id: "HS00-0.4".into(),
            setting_id: "GFSA00".into(),
            nozzle_pos: None,
            nozzle_sn: None,
        };
        let req = StandardCaliDelRequest::new(entry, 50003).unwrap();
        let json: serde_json::Value = serde_json::to_value(&req).unwrap();
        // Flat in `print`, as BambuStudio/bambuddy/OrcaSlicer send it — no `filaments` (#313).
        assert_eq!(
            json,
            serde_json::json!({"print": {
                "command": "extrusion_cali_del",
                "extruder_id": 0,
                "cali_idx": 4,
                "filament_id": "GFA01",
                "nozzle_diameter": "0.4",
                "nozzle_id": "HS00-0.4",
                "setting_id": "GFSA00",
                "sequence_id": "50003"
            }})
        );
    }

    #[test]
    fn test_kprofile_entry_missing_keys_default_like_bambustudio() {
        // Regression (#314): one entry missing an upstream-optional key failed the whole reply.
        let entry: KProfileEntry =
            serde_json::from_str(r#"{"name": "PLA", "k_value": "0.02"}"#).expect("partial entry");
        assert_eq!(entry.cali_idx, -1);
        assert_eq!(entry.extruder_id, 0);
        assert_eq!(entry.filament_id, "");
        assert_eq!(entry.setting_id, "");
        let entry: KProfileEntry = serde_json::from_str("{}").expect("empty entry");
        assert_eq!(entry.k_value, "0");
    }

    #[test]
    fn test_standard_cali_del_empty_id() {
        let entry = StandardCaliDelEntry {
            extruder_id: 0,
            cali_idx: 4,
            filament_id: "GFA01".into(),
            nozzle_diameter: "0.4".into(),
            nozzle_id: "HS00-0.4".into(),
            setting_id: String::new(),
            nozzle_pos: None,
            nozzle_sn: None,
        };
        assert!(StandardCaliDelRequest::new(entry, 50003).is_err());
    }

    #[test]
    fn test_idex_cali_del_json() {
        let entry = IdexCaliDelEntry {
            cali_idx: 4,
            filament_id: "GFA01".into(),
            nozzle_diameter: "0.4".into(),
            nozzle_id: "HS00-0.4".into(),
            extruder_id: 1,
            nozzle_pos: None,
            nozzle_sn: None,
        };
        let req = IdexCaliDelRequest::new(entry, 50004);
        let json: serde_json::Value = serde_json::to_value(&req).unwrap();
        // Flat, and naming the profile by cali_idx + filament_id; no setting_id (#313).
        assert_eq!(
            json,
            serde_json::json!({"print": {
                "command": "extrusion_cali_del",
                "cali_idx": 4,
                "filament_id": "GFA01",
                "nozzle_diameter": "0.4",
                "nozzle_id": "HS00-0.4",
                "extruder_id": 1,
                "sequence_id": "50004"
            }})
        );
    }

    /// Builds the four write payloads' `nozzle_pos`/`nozzle_sn` holders from one read entry.
    fn writes_of(entry: &KProfileEntry) -> [serde_json::Value; 4] {
        let set = ExtrusionCaliSetRequest::new(vec![entry.clone()], 1).unwrap();
        let mut sel =
            ExtrusionCaliSelRequest::new(CaliSelAddress::new(0, 1).unwrap(), 4, "GFA01", "0.4", 1);
        if let Some(nozzle) = entry.rack_nozzle() {
            sel = sel.with_rack_nozzle(nozzle);
        }
        let standard = StandardCaliDelEntry {
            extruder_id: entry.extruder_id,
            cali_idx: entry.cali_idx,
            filament_id: entry.filament_id.clone(),
            nozzle_diameter: "0.4".into(),
            nozzle_id: entry.nozzle_id.clone(),
            setting_id: entry.setting_id.clone(),
            nozzle_pos: entry.nozzle_pos,
            nozzle_sn: entry.nozzle_sn.clone(),
        };
        let idex = IdexCaliDelEntry {
            cali_idx: entry.cali_idx,
            filament_id: entry.filament_id.clone(),
            nozzle_diameter: "0.4".into(),
            nozzle_id: entry.nozzle_id.clone(),
            extruder_id: entry.extruder_id,
            nozzle_pos: entry.nozzle_pos,
            nozzle_sn: entry.nozzle_sn.clone(),
        };
        let print = |value: serde_json::Value| value["print"].clone();
        [
            serde_json::to_value(&set).unwrap()["print"]["filaments"][0].clone(),
            print(serde_json::to_value(&sel).unwrap()),
            print(serde_json::to_value(StandardCaliDelRequest::new(standard, 1).unwrap()).unwrap()),
            print(serde_json::to_value(IdexCaliDelRequest::new(idex, 1)).unwrap()),
        ]
    }

    #[test]
    fn test_rack_nozzle_survives_read_then_write() {
        // Regression (#803): the pair was dropped on read and could not be written.
        let entry: KProfileEntry = serde_json::from_str(
            r#"{"cali_idx": 4, "filament_id": "GFA01", "setting_id": "GFSA00",
                "nozzle_pos": 17, "nozzle_sn": "NOZZLE-A"}"#,
        )
        .unwrap();
        assert_eq!(
            entry.rack_nozzle(),
            Some(RackNozzle {
                position: 17,
                serial: Some("NOZZLE-A")
            })
        );
        for json in writes_of(&entry) {
            assert_eq!(json["nozzle_pos"], 17, "{json}");
            assert_eq!(json["nozzle_sn"], "NOZZLE-A", "{json}");
        }
    }

    #[test]
    fn test_nozzle_position_without_serial_sends_an_empty_one() {
        // BambuStudio and bambuddy send both keys whenever there is a position.
        let entry: KProfileEntry =
            serde_json::from_str(r#"{"setting_id": "GFSA00", "nozzle_pos": 16}"#).unwrap();
        for json in writes_of(&entry) {
            assert_eq!(json["nozzle_pos"], 16, "{json}");
            assert_eq!(json["nozzle_sn"], "", "{json}");
        }
    }

    #[test]
    fn test_no_nozzle_position_sends_neither_key() {
        // BambuStudio writes the pair only for a position >= 0, and reads an absent one as -1.
        let read: KProfileEntry = serde_json::from_str(
            r#"{"setting_id": "GFSA00", "nozzle_pos": -1, "nozzle_sn": "NOZZLE-A"}"#,
        )
        .unwrap();
        assert_eq!(read.nozzle_pos, None);
        let built = KProfileEntry {
            nozzle_pos: Some(-1),
            ..read.clone()
        };
        for entry in [read, built] {
            assert_eq!(entry.rack_nozzle(), None);
            for json in writes_of(&entry) {
                assert!(json.get("nozzle_pos").is_none(), "{json}");
                assert!(json.get("nozzle_sn").is_none(), "{json}");
            }
        }
    }

    #[test]
    fn test_nozzle_diameter_none_omitted_from_extrusion_cali_set() {
        // KProfileEntry is both the extrusion_cali_get response element and the
        // extrusion_cali_set request element. Single-nozzle firmware legitimately omits
        // nozzle_diameter per-entry, so a caller round-tripping a profile back into a write
        // (e.g. to edit k_value) used to emit "nozzle_diameter":null — a shape the read side
        // never produces and reference/07_diagnostics_hms.md §7.2 never shows.
        let profile = KProfileEntry {
            filament_id: "GFA01".into(),
            nozzle_id: "HS00-0.4".into(),
            name: "Round-tripped".into(),
            k_value: "0.022".into(),
            setting_id: "GFSA00".into(),
            ..Default::default()
        };

        let req = ExtrusionCaliSetRequest::new(vec![profile], 50002).unwrap();
        let json = serde_json::to_string(&req).unwrap();
        assert!(
            !json.contains("nozzle_diameter"),
            "None nozzle_diameter should be omitted, not sent as null: {json}"
        );
    }

    #[test]
    fn test_n_coef_some_included_in_json() {
        let profile = KProfileEntry {
            filament_id: "GFA01".into(),
            nozzle_diameter: Some("0.4".into()),
            nozzle_id: "HS00-0.4".into(),
            name: "Test".into(),
            k_value: "0.022".into(),
            n_coef: Some("0.000000".into()),
            setting_id: "GFSA00".into(),
            ..Default::default()
        };
        let json = serde_json::to_string(&profile).unwrap();
        assert!(json.contains(r#""n_coef":"0.000000""#));
    }

    #[test]
    fn test_extrusion_cali_get_response_deserialization() {
        let json = r#"{
            "print": {
                "command": "extrusion_cali_get",
                "sequence_id": "50001",
                "nozzle_diameter": "0.4",
                "filaments": [{
                    "cali_idx": 4,
                    "filament_id": "GFA01",
                    "nozzle_diameter": "0.4",
                    "nozzle_id": "HS00-0.4",
                    "extruder_id": 0,
                    "name": "My Custom PLA Matte",
                    "k_value": "0.022000",
                    "n_coef": "0.000000",
                    "setting_id": "GFSA00"
                }]
            }
        }"#;
        let resp: ExtrusionCaliGetResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.print.nozzle_diameter, Some("0.4".into()));
        assert_eq!(resp.print.filaments.len(), 1);
        assert_eq!(resp.print.filaments[0].cali_idx, 4);
        assert_eq!(resp.print.filaments[0].k_value, "0.022000");
        assert_eq!(resp.print.filaments[0].n_coef, Some("0.000000".into()));
    }

    #[test]
    fn test_extrusion_cali_get_response_deserializes_entry_missing_nozzle_diameter() {
        // Single-nozzle firmware omits nozzle_diameter per-entry, setting it only at the
        // envelope level — this must deserialize (not fail the whole response) even though
        // the per-entry field is absent. See KProfileEntry::nozzle_diameter's doc comment.
        let json = r#"{
            "print": {
                "command": "extrusion_cali_get",
                "sequence_id": "50001",
                "nozzle_diameter": "0.4",
                "filaments": [{
                    "cali_idx": 4,
                    "filament_id": "GFA01",
                    "nozzle_id": "HS00-0.4",
                    "extruder_id": 0,
                    "name": "My Custom PLA Matte",
                    "k_value": "0.022000",
                    "setting_id": "GFSA00"
                }]
            }
        }"#;
        let resp: ExtrusionCaliGetResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.print.filaments[0].nozzle_diameter, None);
    }

    #[test]
    fn test_extrusion_cali_get_response_accepts_numeric_wire_forms() {
        // k_value, n_coef and nozzle_diameter (per-entry and on the envelope) may arrive as
        // bare JSON numbers rather than the quoted forms the captures show. Strict String
        // bindings failed the whole response on that shape, and get_k_profiles()'s poll
        // predicate discards the parse error — so the caller saw a timeout, not a parse error.
        let json = r#"{
            "print": {
                "command": "extrusion_cali_get",
                "sequence_id": "50001",
                "nozzle_diameter": 0.4,
                "filaments": [{
                    "cali_idx": 4,
                    "filament_id": "GFA01",
                    "nozzle_diameter": 0.4,
                    "nozzle_id": "HS00-0.4",
                    "extruder_id": 0,
                    "name": "My Custom PLA Matte",
                    "k_value": 0.022,
                    "n_coef": 0,
                    "setting_id": "GFSA00"
                }]
            }
        }"#;
        let resp: ExtrusionCaliGetResponse = serde_json::from_str(json).unwrap();
        // Numbers are rendered back to decimal text, so callers see one representation.
        assert_eq!(resp.print.nozzle_diameter, Some("0.4".into()));
        assert_eq!(resp.print.filaments[0].nozzle_diameter, Some("0.4".into()));
        assert_eq!(resp.print.filaments[0].k_value, "0.022");
        assert_eq!(resp.print.filaments[0].n_coef, Some("0".into()));
    }

    #[test]
    fn test_kprofile_entry_rejects_null_k_value() {
        // The permissive binding accepts a number, not a null: k_value has no "not reported"
        // state, and defaulting it to an empty string would report a value the printer never
        // sent as if it were calibration data.
        let json = r#"{
            "cali_idx": 4,
            "filament_id": "GFA01",
            "nozzle_id": "HS00-0.4",
            "extruder_id": 0,
            "name": "My Custom PLA Matte",
            "k_value": null,
            "setting_id": "GFSA00"
        }"#;
        assert!(serde_json::from_str::<KProfileEntry>(json).is_err());
    }
}
