//! # Reading a plate's filament list from a `.3mf`'s `Metadata/slice_info.config`
//!
//! The filaments a plate uses, with their type, colour and preset id, are in the archive's
//! `Metadata/slice_info.config`, which both slicers write near the **end** of the file
//! (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]), so the front-section reads in the parent module
//! can't reach it. [`read_plate_filaments`] finds it through the ZIP's end of central directory
//! instead: the file's tail, then that member's central directory entry, then its local header,
//! then the member's data, which is deflated (`_BBS_3MF_Exporter` writes it with
//! `mz_zip_writer_add_mem(..., MZ_DEFAULT_COMPRESSION)`, `bbs_3mf.cpp`). It reads from an
//! [`UploadSource`], so a file the caller holds on an SD card is read in a few small pieces
//! rather than loaded.
//!
//! Only the file the caller holds locally is read this way. From the printer, the file tunnel
//! can read the member alone (`FileTunnel::read_file_member`), and over FTPS (which has no
//! `REST`) the `stream` module reads the member while the file downloads, keeping only the
//! members a read asked for; `PrinterClient::read_project` returns them, and
//! [`ProjectRead::plate_filaments`](super::ProjectRead::plate_filaments) applies
//! [`parse_slice_info`].
//!
//! Zip64 is refused, not parsed: a `.3mf` under 4 GiB never needs it, and the printer's own
//! upload limit is far below that.

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::{
    ZIP_CENTRAL_HEADER_SIG, ZIP_FLAG_ENCRYPTED, ZIP_LOCAL_HEADER_LEN, ZIP_LOCAL_HEADER_SIG,
    ZIP_METHOD_DEFLATE, ZIP_METHOD_STORED, ZIP64_SIZE_MARKER, crc32, le_u16, le_u32, violation,
};
use crate::error::Error;
use crate::types::telemetry::NozzleFlow;
use crate::upload::{UploadSource, read_next};

mod stream;

pub(crate) use stream::ProjectStream;

/// The member that lists each plate's filaments.
pub(crate) const SLICE_INFO_MEMBER: &str = "Metadata/slice_info.config";

/// Largest `slice_info.config` read, compressed or inflated, in bytes.
///
/// A member claiming more is refused before anything is allocated for it. A real one is a few KB
/// per plate (the objects, filaments and warnings of each), so 2 MiB leaves room for a project
/// with 100 plates while bounding the allocation an embedded consumer makes for a hostile file.
pub(crate) const SLICE_INFO_MAX_BYTES: usize = 2 * 1024 * 1024;

/// The member that holds each plate's own settings, and so a plate's bed type when it overrides the project's.
pub(crate) const MODEL_SETTINGS_MEMBER: &str = "Metadata/model_settings.config";

/// The member that holds the project's settings, and so its `curr_bed_type`.
pub(crate) const PROJECT_SETTINGS_MEMBER: &str = "Metadata/project_settings.config";

/// Largest `model_settings.config` read, inflated, in bytes.
///
/// It holds a few lines per object and plate, so a project with hundreds of objects stays in the
/// tens of KB; 1 MiB bounds the allocation an embedded consumer makes for a hostile file.
pub(crate) const MODEL_SETTINGS_MAX_BYTES: usize = 1024 * 1024;

/// Largest `project_settings.config` read, inflated, in bytes.
///
/// A real one is about 64 KB inflated (about 10 KB deflated), written once per project; 1 MiB
/// leaves room for the keys a dual-nozzle project adds while bounding a hostile file.
pub(crate) const PROJECT_SETTINGS_MAX_BYTES: usize = 1024 * 1024;

/// Largest single plate image kept, in bytes.
///
/// The slicers store each image uncompressed; the ones measured are 2 to 40 KB
/// (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]), and a dual-nozzle printer's larger plate
/// renders stay well under 1 MiB, which bounds what a file can make the reader allocate per image.
pub(crate) const PROJECT_IMAGE_MAX_BYTES: usize = 1024 * 1024;

/// What an [`Error::NotSliced`] tells the caller to do.
const EXPORT_SLICED: &str = "export it sliced (Bambu Studio's \"Export plate sliced file\")";

/// The error for a `.3mf` with no `slice_info.config`: it was never sliced.
pub(crate) fn no_slice_info() -> Error {
    Error::NotSliced(format!("the .3mf has no {SLICE_INFO_MEMBER}: {EXPORT_SLICED}").into())
}

/// ZIP end of central directory signature (`PK\x05\x06`).
const ZIP_EOCD_SIG: [u8; 4] = *b"PK\x05\x06";
/// Zip64 end of central directory locator signature (`PK\x06\x07`).
const ZIP64_LOCATOR_SIG: [u8; 4] = *b"PK\x06\x07";
/// Length of the end of central directory record before its comment.
const ZIP_EOCD_LEN: usize = 22;
/// Longest archive comment, since its length is a `u16`.
const ZIP_MAX_COMMENT: usize = u16::MAX as usize;
/// Fixed part of a central directory entry, before the name, extra field and comment.
const ZIP_CENTRAL_ENTRY_LEN: usize = 46;
/// A 16-bit end-of-central-directory field set to this defers to Zip64.
const ZIP64_COUNT_MARKER: u16 = 0xFFFF;
/// Bytes fetched at a time while walking the central directory and reading headers.
const READ_WINDOW: usize = 4096;

/// Which extruder the slicer assigned a project filament to, as `filament_maps` encodes it.
const FILAMENT_MAP_DEPUTY: u8 = 1;

/// The member that lists each plate's filament change order.
pub(crate) const FILAMENT_SEQUENCE_MEMBER: &str = "Metadata/filament_sequence.json";

/// The plate metadata key that turns on version 1 of the nozzle mapping request.
const DYNAMIC_NOZZLE_MAP_KEY: &str = "enable_filament_dynamic_map";

/// The key BambuStudio reads a plate's filament order from, before falling back to [`FILAMENT_SEQUENCE_FALLBACK_KEY`].
const FILAMENT_SEQUENCE_KEY: &str = "filament_sequence";

/// The older key a plate's filament order is written under.
const FILAMENT_SEQUENCE_FALLBACK_KEY: &str = "sequence";

/// One filament a plate uses, as `slice_info.config` lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlateFilament {
    /// The project filament index, **1-based**, as the file writes it.
    ///
    /// This is the `filament_id` [`build_ams_mapping2`](crate::ams::build_ams_mapping2) takes, and
    /// the position (minus one) of this filament's entry in an `ams_mapping2` array. BambuStudio
    /// holds it 0-based internally and writes `id + 1`.
    pub id: u32,
    /// The material, such as `"PLA"` or `"PETG"`.
    pub filament_type: String,
    /// The colour as the file writes it, `"#RRGGBB"` (or `"#RRGGBBAA"`).
    pub color: String,
    /// The filament preset's id, such as `"GFA00"`; empty for a custom preset.
    ///
    /// BambuStudio's `filament_id`, which it matches against a tray's `tray_info_idx`. The file
    /// has no `setting_id`, so BambuStudio's finer preset match never fires for a file's filament.
    pub tray_info_idx: String,
    /// The nozzle diameter in mm the slicer printed this filament with, `None` when the file
    /// records none (absent, unparseable or not above zero).
    ///
    /// Resolved as BambuStudio's `fill_slicing_nozzle_info` does for a file
    /// (`SelectMachine.cpp`): the filament's `group_id` list selects the plate's `<nozzle>`
    /// elements and the smallest of their `nozzle_diameter` values wins; with no `<nozzle>`
    /// matched, the filament's own `nozzle_diameter` attribute is used. BambuStudio's last
    /// fallback, the machine's nozzle-mapping result and the preset bundle, has no counterpart
    /// here. A hotend rack's automatic mapping reads it; `None` skips the nozzle check.
    pub nozzle_diameter: Option<f32>,
    /// The flow the slicer printed this filament with, as the file spells it (`"Standard"`,
    /// `"High Flow"`, `"TPU High Flow"`, `"TPU285"`, `"E3D High Flow"`), or
    /// [`NozzleFlow::HYBRID_VOLUME_TYPE`] when the filament's nozzles differ in flow; `None`
    /// when the file records none.
    ///
    /// Resolved like [`nozzle_diameter`](Self::nozzle_diameter). A `<nozzle>` element's unknown
    /// `volume_type` reads as `"Standard"`, as in BambuStudio's `_handle_start_config_nozzle`; the
    /// filament's own attribute is kept as written.
    pub nozzle_volume_type: Option<String>,
    /// The `group_id` list of this filament's `<filament>` element, the ids of the plate's
    /// [`<nozzle>`](SlicedNozzle) elements it prints with, in the order the file lists them.
    ///
    /// Empty when the attribute is absent or empty. A value that isn't an unsigned integer is
    /// dropped, as BambuStudio's `parse_int_list` (`bbs_3mf.cpp`) drops what it can't read.
    pub nozzle_groups: Vec<u32>,
}

/// One `<nozzle>` element of a plate in `slice_info.config`: a logical nozzle the slice used.
///
/// BambuStudio's `_handle_start_config_nozzle` (`bbs_3mf.cpp`) reads `id`, `extruder_id`,
/// `nozzle_diameter` and `volume_type` from it. The text fields are as the file wrote them.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SlicedNozzle {
    /// The `id`, which a filament's [`nozzle_groups`](PlateFilament::nozzle_groups) names; `0`
    /// when it doesn't parse, as BambuStudio's `atoi` gives.
    pub group_id: u32,
    /// The `extruder_id` as the file writes it, **1-based**: `1` is the left (deputy) extruder
    /// and `2` the right (main) one. `0` when it doesn't parse.
    pub extruder_id: u32,
    /// The `nozzle_diameter` text, such as `"0.4"`; empty when absent.
    pub diameter: String,
    /// The `volume_type` text, such as `"Standard"` or `"High Flow"`; empty when absent.
    ///
    /// BambuStudio reads an unknown one as `Standard`.
    pub volume_type: String,
}

/// The filaments one plate uses, and the extruder each project filament was assigned to.
#[derive(Debug, Clone, PartialEq)]
pub struct PlateFilaments {
    /// The plate, 1-based, as telemetry's `plate_idx` reports it.
    pub plate: u32,
    /// The filaments the plate prints with, in file order. A project filament the plate doesn't
    /// use isn't listed.
    pub filaments: Vec<PlateFilament>,
    /// The extruder of every **project** filament, indexed by `id - 1`: `1` is the left (deputy)
    /// extruder and `2` the right (main) one. `None` when the file records none.
    ///
    /// Only a dual-nozzle project sets it to anything but a single extruder.
    pub filament_maps: Option<Vec<u8>>,
    /// The printer type id the plate was sliced for, such as `"C12"` for a P1S or `"N2S"` for an
    /// A1; `None` when the file records none or an empty one.
    ///
    /// BambuStudio's `printer_model_id` plate metadata (`PRINTER_MODEL_ID_ATTR`, `bbs_3mf.cpp`).
    /// Whether a printer accepts it is
    /// [`ModelQuirks::accepts_sliced_for`](crate::quirks::ModelQuirks::accepts_sliced_for).
    pub printer_model_id: Option<String>,
    /// Whether the slicer assigned filaments to nozzles dynamically.
    ///
    /// The plate's `<metadata key="enable_filament_dynamic_map" value="true"/>`
    /// (`ENABLE_FILAMENT_DYNAMIC_MAP_ATTR`, `bbs_3mf.cpp`); absent or any other value is `false`.
    /// It selects version 1 of the `get_auto_nozzle_mapping` request
    /// ([`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping)).
    pub dynamic_nozzle_map: bool,
    /// The plate's `<nozzle>` elements, in file order. A malformed one is skipped.
    pub nozzles: Vec<SlicedNozzle>,
}

impl PlateFilaments {
    /// The extruder value of filament `id` (1-based), or `None` when the file records none for it.
    #[must_use]
    pub fn extruder_of(&self, id: u32) -> Option<u8> {
        let index = usize::try_from(id.checked_sub(1)?).ok()?;
        self.filament_maps.as_deref()?.get(index).copied()
    }

    /// Whether filament `id` (1-based) is assigned to the left (deputy) extruder.
    #[must_use]
    pub fn is_deputy(&self, id: u32) -> bool {
        self.extruder_of(id) == Some(FILAMENT_MAP_DEPUTY)
    }
}

/// Reads plate `plate`'s filaments from the `.3mf` in `source`, found through the ZIP's central directory.
///
/// `plate` is 1-based. Reads the file's last 4 KiB (64 KiB only for an archive with a long
/// comment), the central directory in 4 KiB pieces, and then the one member, inflating it with
/// a cap of 2 MiB.
///
/// # Errors
///
/// - [`Error::NotSliced`] when there is no `Metadata/slice_info.config`, or it lists no plate:
///   an unsliced project.
/// - [`Error::InvalidArgument`] when `slice_info.config` lists plates but not `plate`, or
///   `source` fails its own length.
/// - [`Error::ProtocolViolation`] when the bytes aren't a ZIP this reader follows: no end of
///   central directory, a Zip64 or multi-disk archive, an encrypted or oversized member, a
///   method other than stored or deflate, a failed inflate or CRC-32, or XML it can't read.
///
/// Whatever `source`'s own read fails with.
pub async fn read_plate_filaments(
    mut source: impl UploadSource,
    plate: u32,
) -> Result<PlateFilaments, Error> {
    let bytes = read_slice_info_member(&mut source).await?;
    let text = core::str::from_utf8(&bytes)
        .map_err(|_| violation("slice_info.config is not valid UTF-8"))?;
    parse_slice_info(text, plate)
}

/// Reads the printer type id the `.3mf` in `source` was sliced for, found as [`read_plate_filaments`] finds the file.
///
/// Returns the first plate's `printer_model_id` (BambuStudio writes the same one on every plate
/// of a file), or `None` when the file records none. Check it against a printer with
/// [`ModelQuirks::accepts_sliced_for`](crate::quirks::ModelQuirks::accepts_sliced_for), and
/// pass it to [`PrintJobConfig::sliced_for`](crate::mqtt::PrintJobConfig::sliced_for).
///
/// # Errors
///
/// - [`Error::NotSliced`] when there is no `slice_info.config`, or it lists no plate: an
///   unsliced project.
/// - [`Error::ProtocolViolation`] when two plates name different ids, or for the unreadable
///   archives [`read_plate_filaments`] refuses.
///
/// Whatever `source`'s own read fails with.
pub async fn read_sliced_for(mut source: impl UploadSource) -> Result<Option<String>, Error> {
    let bytes = read_slice_info_member(&mut source).await?;
    let text = core::str::from_utf8(&bytes)
        .map_err(|_| violation("slice_info.config is not valid UTF-8"))?;
    parse_sliced_for(text)
}

/// Reads plate `plate`'s filament change order from the `.3mf` in `source`, found as [`read_plate_filaments`] finds `slice_info.config`.
///
/// The member is `Metadata/filament_sequence.json`. Returns the filament ids in the order the
/// slice changes to them, **1-based as the file writes them**, which is what
/// [`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping)
/// takes. A file with no such member, or none for `plate`, gives an empty list: BambuStudio then
/// sends the printer an empty filament sequence.
///
/// # Errors
///
/// - [`Error::ProtocolViolation`] when the member isn't JSON this reader follows, or for the
///   unreadable archives [`read_plate_filaments`] refuses.
///
/// Whatever `source`'s own read fails with.
pub async fn read_filament_sequence(
    mut source: impl UploadSource,
    plate: u32,
) -> Result<Vec<u32>, Error> {
    let Some(bytes) = read_member_opt(&mut source, FILAMENT_SEQUENCE_MEMBER).await? else {
        return Ok(Vec::new());
    };
    let text = core::str::from_utf8(&bytes)
        .map_err(|_| violation("filament_sequence.json is not valid UTF-8"))?;
    parse_filament_sequence(text, plate)
}

/// Parses plate `plate`'s filament change order out of an already inflated `filament_sequence.json`.
///
/// The file is `{"plate_N": {"filament_sequence": [1, 2, ...]}}`, and BambuStudio falls back to
/// the key `"sequence"` when a plate has no `"filament_sequence"` (`_BBS_3MF_Importer`,
/// `bbs_3mf.cpp`). The ids are returned as written, 1-based. A missing plate, or a plate with
/// neither key, gives an empty list.
///
/// # Errors
///
/// [`Error::ProtocolViolation`] when the text isn't JSON, or a sequence holds anything but an
/// unsigned integer.
pub fn parse_filament_sequence(text: &str, plate: u32) -> Result<Vec<u32>, Error> {
    let root: serde_json::Value = serde_json::from_slice(text.as_bytes())
        .map_err(|_| violation("filament_sequence.json is not valid JSON"))?;
    let Some(entry) = root.get(format!("plate_{plate}")) else {
        return Ok(Vec::new());
    };
    let Some(sequence) = entry
        .get(FILAMENT_SEQUENCE_KEY)
        .or_else(|| entry.get(FILAMENT_SEQUENCE_FALLBACK_KEY))
        .and_then(serde_json::Value::as_array)
    else {
        return Ok(Vec::new());
    };
    sequence
        .iter()
        .map(|id| {
            id.as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .ok_or_else(|| violation("filament_sequence.json holds a non-integer filament id"))
        })
        .collect()
}

/// Parses plate `plate`'s filaments out of an already inflated `slice_info.config`.
///
/// Reads the `<plate>` blocks BambuStudio's exporter writes: `<metadata key="index" value="N"/>`
/// names the plate, `<metadata key="filament_maps" value="1 2 ..."/>` gives the extruder of each
/// project filament, and each `<filament id=".." tray_info_idx=".." type=".." color=".."/>` is a
/// filament the plate uses. `<mixed_filament>` elements are not filaments here. The XML entities
/// `&amp; &lt; &gt; &quot; &apos;` are unescaped in attribute values; any other `&` is kept.
///
/// # Errors
///
/// - [`Error::NotSliced`] when the file lists no plate at all: an unsliced project.
/// - [`Error::InvalidArgument`] when it lists plates but none has index `plate`.
/// - [`Error::ProtocolViolation`] for markup it can't scan, a `<filament>` with no valid positive
///   `id`, or a `filament_maps` with a value that isn't a number.
pub fn parse_slice_info(text: &str, plate: u32) -> Result<PlateFilaments, Error> {
    let mut found = None;
    let mut plates_seen = Vec::new();
    scan_plates(text, |current| {
        if current.plate == plate {
            found = Some(current);
            return true;
        }
        plates_seen.push(current.plate);
        false
    })?;
    if let Some(found) = found {
        return Ok(found);
    }
    Err(no_such_plate(plate, &plates_seen))
}

/// Parses the printer type id the sliced file's plates were sliced for, out of an already inflated `slice_info.config`.
///
/// Reads every `<plate>`'s `<metadata key="printer_model_id" value="C12"/>`. `None` when the
/// plates carry no id or an empty one.
///
/// # Errors
///
/// - [`Error::NotSliced`] when the file lists no sliced plate: an unsliced project.
/// - [`Error::ProtocolViolation`] when two plates name different ids (or one has none), or for
///   markup [`parse_slice_info`] can't scan.
pub fn parse_sliced_for(text: &str) -> Result<Option<String>, Error> {
    let mut first: Option<PlateFilaments> = None;
    let mut disagreement = false;
    scan_plates(text, |current| {
        match &first {
            None => first = Some(current),
            Some(first) => disagreement |= first.printer_model_id != current.printer_model_id,
        }
        false
    })?;
    let first = first.ok_or_else(|| {
        Error::NotSliced(
            format!(
                "slice_info.config lists no sliced plate, so the .3mf is an unsliced project and \
                 records no printer_model_id: {EXPORT_SLICED}"
            )
            .into(),
        )
    })?;
    if disagreement {
        return Err(violation(
            "slice_info.config's plates name different printer_model_id values",
        ));
    }
    Ok(first.printer_model_id)
}

/// Reads each `<plate>`'s `plater_id` and its `bed_type`, when it has one, out of an inflated `model_settings.config`.
///
/// BambuStudio's `_add_model_config_file_to_archive` (`bbs_3mf.cpp`) writes
/// `<metadata key="plater_id" value="N"/>` for every plate, and `<metadata key="bed_type"
/// value="Textured PEI Plate"/>` only when the plate overrides the project's bed type. The value
/// is returned as written, unescaped. A `<plate>` with no valid `plater_id` is left out.
///
/// # Errors
///
/// [`Error::ProtocolViolation`] for markup it can't scan.
pub(super) fn parse_plate_bed_overrides(text: &str) -> Result<Vec<(u32, Option<String>)>, Error> {
    let mut plates = Vec::new();
    let mut open: Option<(Option<u32>, Option<String>)> = None;
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after
                .find("-->")
                .ok_or_else(|| violation("unterminated XML comment in model_settings.config"))?;
            rest = &after[end + 3..];
            continue;
        }
        let end = tag_end(rest)
            .ok_or_else(|| violation("unterminated XML tag in model_settings.config"))?;
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            if name.trim() == "plate"
                && let Some((Some(id), bed)) = open.take()
            {
                plates.push((id, bed));
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag = tag.strip_suffix('/').unwrap_or(tag);
        let name_end = tag
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(tag.len());
        let (name, attrs) = tag.split_at(name_end);
        match name {
            "plate" if !self_closing => open = Some((None, None)),
            "metadata" if open.is_some() => {
                let attrs = Attributes::new(attrs)?;
                let (id, bed) = open.as_mut().expect("checked by the match guard");
                match attrs.get("key").as_deref() {
                    Some("plater_id") => {
                        *id = attrs.get("value").and_then(|v| v.trim().parse().ok());
                    }
                    Some("bed_type") => *bed = attrs.get("value"),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok(plates)
}

/// The error for a `slice_info.config` with no plate `plate`, given the plates it does list.
fn no_such_plate(plate: u32, plates_seen: &[u32]) -> Error {
    if plates_seen.is_empty() {
        return Error::NotSliced(
            format!(
                "slice_info.config lists no sliced plate, so the .3mf is an unsliced project: \
                 {EXPORT_SLICED} to read plate {plate}"
            )
            .into(),
        );
    }
    Error::InvalidArgument(
        format!("slice_info.config has no plate {plate}; its sliced plates are {plates_seen:?}")
            .into(),
    )
}

/// Hands each `<plate>` of `text` to `visit` as it closes, in file order, until `visit` returns `true`.
fn scan_plates(text: &str, mut visit: impl FnMut(PlateFilaments) -> bool) -> Result<(), Error> {
    let mut in_plate = false;
    let mut current = empty_plate();
    // What each filament of the open plate said about its own nozzle. `<nozzle>` may come before
    // or after the `<filament>`s, so they are resolved when the plate closes.
    let mut hints: Vec<FilamentNozzleHint> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after
                .find("-->")
                .ok_or_else(|| violation("unterminated XML comment in slice_info.config"))?;
            rest = &after[end + 3..];
            continue;
        }
        let end =
            tag_end(rest).ok_or_else(|| violation("unterminated XML tag in slice_info.config"))?;
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            if name.trim() == "plate" && in_plate {
                in_plate = false;
                resolve_nozzles(&mut current.filaments, &hints, &current.nozzles);
                hints.clear();
                if visit(core::mem::replace(&mut current, empty_plate())) {
                    return Ok(());
                }
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag = tag.strip_suffix('/').unwrap_or(tag);
        let name_end = tag
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(tag.len());
        let (name, attrs) = tag.split_at(name_end);
        match name {
            // A `<plate/>` has no body and no closing tag, so opening one would attach the
            // tags after it to a plate that never closes.
            "plate" if !self_closing => {
                in_plate = true;
                current = empty_plate();
                hints.clear();
            }
            "nozzle" if in_plate => {
                // Optional detail: a malformed `<nozzle>` is skipped, not fatal, as BambuStudio's
                // importer never rejects a plate over one.
                let Ok(attrs) = Attributes::new(attrs) else {
                    log::debug!("slice_info.config: unreadable <nozzle> attributes, skipped");
                    continue;
                };
                current.nozzles.push(SlicedNozzle {
                    group_id: attrs
                        .get("id")
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or_default(),
                    extruder_id: attrs
                        .get("extruder_id")
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or_default(),
                    diameter: attrs.get("nozzle_diameter").unwrap_or_default(),
                    volume_type: attrs.get("volume_type").unwrap_or_default(),
                });
            }
            "metadata" if in_plate => {
                let attrs = Attributes::new(attrs)?;
                match attrs.get("key").as_deref() {
                    Some("index") => {
                        current.plate = attrs
                            .get("value")
                            .and_then(|v| v.trim().parse().ok())
                            .ok_or_else(|| violation("plate index is not a number"))?;
                    }
                    Some("filament_maps") => {
                        current.filament_maps = parse_filament_maps(&attrs.get("value"))?;
                    }
                    Some("printer_model_id") => {
                        current.printer_model_id = attrs
                            .get("value")
                            .map(|v| String::from(v.trim()))
                            .filter(|v| !v.is_empty());
                    }
                    Some(DYNAMIC_NOZZLE_MAP_KEY) => {
                        current.dynamic_nozzle_map = attrs
                            .get("value")
                            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
                    }
                    _ => {}
                }
            }
            "filament" if in_plate => {
                let attrs = Attributes::new(attrs)?;
                let id = attrs
                    .get("id")
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .filter(|&id| id > 0)
                    .ok_or_else(|| violation("<filament> without a positive id"))?;
                current.filaments.push(PlateFilament {
                    id,
                    filament_type: attrs.get("type").unwrap_or_default(),
                    color: attrs.get("color").unwrap_or_default(),
                    tray_info_idx: attrs.get("tray_info_idx").unwrap_or_default(),
                    nozzle_diameter: None,
                    nozzle_volume_type: None,
                    nozzle_groups: attrs
                        .get("group_id")
                        .map(|v| {
                            v.split(FILAMENT_GROUP_SEPARATORS)
                                .filter(|g| !g.is_empty())
                                .filter_map(|g| g.trim().parse().ok())
                                .collect()
                        })
                        .unwrap_or_default(),
                });
                hints.push(FilamentNozzleHint {
                    diameter: parse_diameter(&attrs.get("nozzle_diameter")),
                    volume_type: attrs.get("volume_type").filter(|v| !v.is_empty()),
                });
            }
            _ => {}
        }
    }
    // A plate cut off before `</plate>` is a damaged file, not an unsliced one.
    if in_plate {
        return Err(violation("unterminated <plate> in slice_info.config"));
    }
    Ok(())
}

/// What a `<filament>` says about its nozzle in its own attributes, which a filament matching no `<nozzle>` keeps.
struct FilamentNozzleHint {
    /// The filament's own `nozzle_diameter`, when it parses to more than zero.
    diameter: Option<f32>,
    /// The filament's own `volume_type`, when not empty.
    volume_type: Option<String>,
}

/// Separate the ids in a `<filament>`'s `group_id` (`"0,1"`), as BambuStudio's `parse_int_list` (`bbs_3mf.cpp`) splits them.
const FILAMENT_GROUP_SEPARATORS: [char; 2] = [',', ' '];

/// The `volume_type` spelling BambuStudio knows that `value` is, `None` when it is unknown.
fn known_volume_type(value: &str) -> Option<&'static str> {
    if value == NozzleFlow::HYBRID_VOLUME_TYPE {
        return Some(NozzleFlow::HYBRID_VOLUME_TYPE);
    }
    NozzleFlow::from_volume_type(value).map(NozzleFlow::volume_type)
}

/// Parses a `nozzle_diameter`, `None` when it is absent, not a number or not above zero.
fn parse_diameter(value: &Option<String>) -> Option<f32> {
    value
        .as_deref()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|d| *d > 0.0)
}

/// Fills each filament's nozzle diameter and volume type from the plate's `<nozzle>` elements.
///
/// BambuStudio's `fill_nozzle_info_from_nozzles` (`SelectMachine.cpp`) over the nozzles a
/// filament's `group_id` list names: the smallest diameter, and `Hybrid` when their volume types
/// differ. A filament that matches no `<nozzle>` keeps its own attributes.
fn resolve_nozzles(
    filaments: &mut [PlateFilament],
    hints: &[FilamentNozzleHint],
    nozzles: &[SlicedNozzle],
) {
    for (filament, hint) in filaments.iter_mut().zip(hints) {
        let matched: Vec<&SlicedNozzle> = filament
            .nozzle_groups
            .iter()
            .flat_map(|g| nozzles.iter().filter(move |n| n.group_id == *g))
            .collect();
        let Some(first) = matched.first() else {
            filament.nozzle_diameter = hint.diameter;
            filament.nozzle_volume_type = hint.volume_type.clone();
            continue;
        };
        let smallest = matched
            .iter()
            .map(|n| nozzle_diameter_mm(n))
            .fold(f32::INFINITY, f32::min);
        filament.nozzle_diameter = Some(smallest).filter(|d| *d > 0.0);
        let first_volume = nozzle_volume_type(first);
        let differs = matched
            .iter()
            .any(|n| nozzle_volume_type(n) != first_volume);
        filament.nozzle_volume_type = Some(String::from(if differs {
            NozzleFlow::HYBRID_VOLUME_TYPE
        } else {
            first_volume
        }));
    }
}

/// A `<nozzle>`'s diameter in mm; `0.0` when it doesn't parse, as BambuStudio's conversion gives.
fn nozzle_diameter_mm(nozzle: &SlicedNozzle) -> f32 {
    parse_diameter(&Some(nozzle.diameter.clone())).unwrap_or_default()
}

/// A `<nozzle>`'s `volume_type` as BambuStudio reads it: `Standard` when it isn't one it knows.
fn nozzle_volume_type(nozzle: &SlicedNozzle) -> &'static str {
    known_volume_type(nozzle.volume_type.trim()).unwrap_or(NozzleFlow::Standard.volume_type())
}

/// A plate with nothing read into it yet.
fn empty_plate() -> PlateFilaments {
    PlateFilaments {
        plate: 0,
        filaments: Vec::new(),
        filament_maps: None,
        printer_model_id: None,
        dynamic_nozzle_map: false,
        nozzles: Vec::new(),
    }
}

/// Index of the `>` that ends the tag starting at `s[0] == '<'`, skipping any inside a quoted value.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(i),
            None => {}
        }
    }
    None
}

/// Parses a `filament_maps` value, space-separated extruder numbers; an empty value is `None`.
fn parse_filament_maps(value: &Option<String>) -> Result<Option<Vec<u8>>, Error> {
    let Some(value) = value else {
        return Ok(None);
    };
    let maps = value
        .split_ascii_whitespace()
        .map(|n| {
            n.parse::<u8>()
                .map_err(|_| violation("filament_maps holds a value that is not a number"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(if maps.is_empty() { None } else { Some(maps) })
}

/// The attributes of one tag, scanned from its text after the element name.
struct Attributes<'a> {
    pairs: Vec<(&'a str, &'a str)>,
}

impl<'a> Attributes<'a> {
    /// Scans `name="value"` and `name='value'` pairs.
    fn new(mut s: &'a str) -> Result<Self, Error> {
        let mut pairs = Vec::new();
        loop {
            s = s.trim_start();
            if s.is_empty() {
                return Ok(Self { pairs });
            }
            let eq = s
                .find('=')
                .ok_or_else(|| violation("XML attribute without a value in slice_info.config"))?;
            let name = s[..eq].trim();
            let after = s[eq + 1..].trim_start();
            let quote = after
                .chars()
                .next()
                .filter(|c| *c == '"' || *c == '\'')
                .ok_or_else(|| violation("unquoted XML attribute in slice_info.config"))?;
            let body = &after[1..];
            let close = body
                .find(quote)
                .ok_or_else(|| violation("unterminated XML attribute in slice_info.config"))?;
            pairs.push((name, &body[..close]));
            s = &body[close + 1..];
        }
    }

    /// The unescaped value of attribute `name`, if present.
    fn get(&self, name: &str) -> Option<String> {
        self.pairs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| unescape(v))
    }
}

/// Unescapes `&amp; &lt; &gt; &quot; &apos;`; any other `&` stays as written.
fn unescape(value: &str) -> String {
    const ENTITIES: [(&str, char); 5] = [
        ("&amp;", '&'),
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&apos;", '\''),
    ];
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match ENTITIES.iter().find(|(entity, _)| rest.starts_with(entity)) {
            Some((entity, c)) => {
                out.push(*c);
                rest = &rest[entity.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A buffered view over a source, so the central directory's many small reads are a few large ones.
struct Window {
    start: u64,
    buf: Vec<u8>,
}

impl Window {
    fn new() -> Self {
        Self {
            start: 0,
            buf: Vec::new(),
        }
    }

    /// Returns `len` bytes at `offset`, refilling the window when they aren't in it.
    async fn slice<S: UploadSource>(
        &mut self,
        source: &mut S,
        offset: u64,
        len: usize,
    ) -> Result<&[u8], Error> {
        let total = source.len();
        let end = offset
            .checked_add(len as u64)
            .filter(|&end| end <= total)
            .ok_or_else(|| violation("a ZIP structure points past the end of the file"))?;
        let held = offset >= self.start && end <= self.start + self.buf.len() as u64;
        if !held {
            let remaining = usize::try_from(total - offset).unwrap_or(usize::MAX);
            self.buf.clear();
            self.buf.resize(len.max(READ_WINDOW).min(remaining), 0);
            self.start = offset;
            read_exact_at(source, offset, &mut self.buf).await?;
        }
        let at = (offset - self.start) as usize;
        Ok(&self.buf[at..at + len])
    }
}

/// Fills `buf` from `source` at `offset`, across short reads.
async fn read_exact_at<S: UploadSource>(
    source: &mut S,
    offset: u64,
    buf: &mut [u8],
) -> Result<(), Error> {
    let mut done = 0;
    while done < buf.len() {
        let n = read_next(source, offset + done as u64, &mut buf[done..]).await?;
        if n == 0 {
            return Err(violation("the .3mf source ended before its length"));
        }
        done += n;
    }
    Ok(())
}

/// Where a member's data sits, from its central directory entry.
struct MemberLocation {
    method: u16,
    crc: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    local_header_offset: u32,
}

/// Returns `slice_info.config`'s bytes as [`read_member_opt`] does, or [`Error::NotSliced`] when the archive has no such member.
async fn read_slice_info_member<S: UploadSource>(source: &mut S) -> Result<Vec<u8>, Error> {
    read_member_opt(source, SLICE_INFO_MEMBER)
        .await?
        .ok_or_else(no_slice_info)
}

/// Returns the bytes of the archive member `name`, inflated if it is deflated and checked against its CRC-32, or `None` when the archive has no such member.
async fn read_member_opt<S: UploadSource>(
    source: &mut S,
    name: &str,
) -> Result<Option<Vec<u8>>, Error> {
    let len = source.len();
    let mut window = Window::new();

    // End of central directory: the last record whose comment runs exactly to the end of file.
    // A .3mf carries no archive comment, so the last window holds it; the longest comment's
    // reach (64 KiB) is read only when that misses.
    let max_tail = usize::try_from(len).map_or(ZIP_EOCD_LEN + ZIP_MAX_COMMENT, |l| {
        l.min(ZIP_EOCD_LEN + ZIP_MAX_COMMENT)
    });
    if max_tail < ZIP_EOCD_LEN {
        return Err(violation("the file is too short to be a ZIP archive"));
    }
    let mut found = None;
    for tail_len in [READ_WINDOW.min(max_tail), max_tail] {
        let tail_start = len - tail_len as u64;
        let tail = window.slice(source, tail_start, tail_len).await?.to_vec();
        let eocd = (0..=tail_len - ZIP_EOCD_LEN).rev().find(|&at| {
            tail[at..at + 4] == ZIP_EOCD_SIG
                && at + ZIP_EOCD_LEN + usize::from(le_u16(&tail, at + 20)) == tail_len
        });
        if let Some(eocd) = eocd {
            found = Some((tail, tail_start, eocd));
            break;
        }
        if tail_len == max_tail {
            break;
        }
    }
    let (tail, tail_start, eocd) =
        found.ok_or_else(|| violation("no ZIP end of central directory: not a .3mf archive"))?;
    let record = &tail[eocd..eocd + ZIP_EOCD_LEN];
    let entries = le_u16(record, 10);
    let cd_size = le_u32(record, 12);
    let cd_offset = le_u32(record, 16);
    if (eocd >= 20 && tail[eocd - 20..eocd - 16] == ZIP64_LOCATOR_SIG)
        || entries == ZIP64_COUNT_MARKER
        || cd_size == ZIP64_SIZE_MARKER
        || cd_offset == ZIP64_SIZE_MARKER
    {
        return Err(violation("a Zip64 .3mf archive is not supported"));
    }
    if le_u16(record, 4) != 0 || le_u16(record, 6) != 0 || le_u16(record, 8) != entries {
        return Err(violation("a multi-disk .3mf archive is not supported"));
    }
    let eocd_at = tail_start + eocd as u64;
    if u64::from(cd_offset) + u64::from(cd_size) > eocd_at {
        return Err(violation(
            "the ZIP central directory overlaps the end of central directory record",
        ));
    }

    // Central directory: find the member's entry.
    let Some(location) = find_central_entry(
        source,
        &mut window,
        u64::from(cd_offset),
        u64::from(cd_size),
        entries,
        name.as_bytes(),
    )
    .await?
    else {
        return Ok(None);
    };

    if location.compressed_size == ZIP64_SIZE_MARKER
        || location.uncompressed_size == ZIP64_SIZE_MARKER
        || location.local_header_offset == ZIP64_SIZE_MARKER
    {
        return Err(violation("a Zip64 .3mf archive is not supported"));
    }
    if location.compressed_size as usize > SLICE_INFO_MAX_BYTES
        || location.uncompressed_size as usize > SLICE_INFO_MAX_BYTES
    {
        return Err(member_violation(name, "is larger than the read cap"));
    }

    // Local header: only to learn where the data starts. Its sizes are zero when the entry has a
    // data descriptor, so the central directory's are the ones used.
    let local_at = u64::from(location.local_header_offset);
    let fixed: [u8; ZIP_LOCAL_HEADER_LEN] = window
        .slice(source, local_at, ZIP_LOCAL_HEADER_LEN)
        .await?
        .try_into()
        .map_err(|_| violation("short ZIP local header"))?;
    if fixed[..4] != ZIP_LOCAL_HEADER_SIG {
        return Err(violation(
            "no ZIP local header where the central directory points",
        ));
    }
    let data_at = local_at
        + ZIP_LOCAL_HEADER_LEN as u64
        + u64::from(le_u16(&fixed, 26))
        + u64::from(le_u16(&fixed, 28));
    if data_at + u64::from(location.compressed_size) > u64::from(cd_offset) {
        return Err(violation(
            "the member's data runs into the central directory",
        ));
    }
    let mut data = vec![0u8; location.compressed_size as usize];
    read_exact_at(source, data_at, &mut data).await?;

    let bytes = match location.method {
        ZIP_METHOD_STORED => {
            if location.compressed_size != location.uncompressed_size {
                return Err(violation("a stored member's two sizes disagree"));
            }
            data
        }
        ZIP_METHOD_DEFLATE => {
            miniz_oxide::inflate::decompress_to_vec_with_limit(&data, SLICE_INFO_MAX_BYTES)
                .map_err(|_| member_violation(name, "fails to inflate"))?
        }
        _ => {
            return Err(member_violation(
                name,
                "uses a compression method other than stored or deflate",
            ));
        }
    };
    if bytes.len() != location.uncompressed_size as usize || crc32(&bytes) != location.crc {
        return Err(member_violation(name, "fails its size or CRC-32"));
    }
    Ok(Some(bytes))
}

/// A [`Error::ProtocolViolation`] about archive member `name`, so the message names the member actually read.
fn member_violation(name: &str, what: &str) -> Error {
    Error::ProtocolViolation(format!("{name} {what}").into())
}

/// Walks the central directory for an entry named `name`, ignoring ASCII case as BambuStudio does.
async fn find_central_entry<S: UploadSource>(
    source: &mut S,
    window: &mut Window,
    cd_offset: u64,
    cd_size: u64,
    entries: u16,
    name: &[u8],
) -> Result<Option<MemberLocation>, Error> {
    let mut pos = 0u64;
    for _ in 0..entries {
        if pos + ZIP_CENTRAL_ENTRY_LEN as u64 > cd_size {
            return Err(violation("the ZIP central directory ends inside an entry"));
        }
        let fixed: [u8; ZIP_CENTRAL_ENTRY_LEN] = window
            .slice(source, cd_offset + pos, ZIP_CENTRAL_ENTRY_LEN)
            .await?
            .try_into()
            .map_err(|_| violation("short ZIP central directory entry"))?;
        if fixed[..4] != ZIP_CENTRAL_HEADER_SIG {
            return Err(violation("no ZIP central directory entry where one is due"));
        }
        let name_len = usize::from(le_u16(&fixed, 28));
        let entry_len = ZIP_CENTRAL_ENTRY_LEN as u64
            + name_len as u64
            + u64::from(le_u16(&fixed, 30))
            + u64::from(le_u16(&fixed, 32));
        if pos + entry_len > cd_size {
            return Err(violation("the ZIP central directory ends inside an entry"));
        }
        if name_len == name.len() {
            let entry_name = window
                .slice(
                    source,
                    cd_offset + pos + ZIP_CENTRAL_ENTRY_LEN as u64,
                    name_len,
                )
                .await?;
            if entry_name.eq_ignore_ascii_case(name) {
                if le_u16(&fixed, 8) & ZIP_FLAG_ENCRYPTED != 0 {
                    return Err(violation("encrypted .3mf entry"));
                }
                return Ok(Some(MemberLocation {
                    method: le_u16(&fixed, 10),
                    crc: le_u32(&fixed, 16),
                    compressed_size: le_u32(&fixed, 20),
                    uncompressed_size: le_u32(&fixed, 24),
                    local_header_offset: le_u32(&fixed, 42),
                }));
            }
        }
        pos += entry_len;
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
