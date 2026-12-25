//! # What one read of a `.3mf` asks for, and what it returns
//!
//! [`ProjectReadOptions`] names the parts of a sliced `.3mf` a caller wants (the plates that hold
//! G-code, `slice_info.config`, the bed types, each plate's filament change order, plate images),
//! and [`PrinterClient::read_project`](crate::client::PrinterClient::read_project) reads the file
//! once and returns them as a [`ProjectRead`]. [`read_project`](super::read_project) takes the
//! same options for a `.3mf` the caller holds itself, as any [`UploadSource`](crate::upload::UploadSource),
//! and returns the same result and the same errors. Over FTPS the
//! transfer stops as soon as the last wanted part is settled, so a read that wants only plates
//! and images ends in the file's front section, and
//! anything from `slice_info.config` costs about a whole download (the slicers write it after
//! the G-code: `reference/02_ftps.md` [REF-FTPS-3MF-FRONT]).
//!
//! **Bed type** is read the way BambuStudio records it (`_add_model_config_file_to_archive` and
//! `_save_model_to_file`, `bbs_3mf.cpp`): a plate's own `bed_type` in
//! `Metadata/model_settings.config`, written only when the plate overrides the project, else the
//! project's `curr_bed_type` in `Metadata/project_settings.config`. [`BedType::from_slicer_name`]
//! maps the spelling, and a plate the file doesn't say anything known about has no bed type.
//!
//! **The front of the archive answers some parts on its own** (#770, `reference/02_ftps.md`,
//! "What else the front holds"). `Metadata/project_settings.config`, written before the G-code,
//! names the printer model (`printer_model`), which [`printer_model_id_for_slicer_name`] turns
//! into the id `slice_info.config` would carry, and lists every project filament's type, colour
//! and preset id. `Metadata/plate_<N>.json` lists the filaments and the bed type of the plate it
//! describes. A read that asks for [`sliced_for`](ProjectReadOptions::sliced_for),
//! [`plate_filaments`](ProjectReadOptions::plate_filaments) or the bed types stops at the first
//! G-code when the front answers them, and goes on to the members after the G-code only when it
//! doesn't: a model name no row knows, or a file with more than one plate, whose `plate_<N>.json`
//! filament lists BambuStudio's exporter doesn't keep reliable (`Plater::export_3mf` adds every
//! exported plate's filaments to the entry of the plate current at export).

#[cfg(not(feature = "std"))]
use alloc::borrow::Cow;
#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
use core::ops::Range;
#[cfg(feature = "std")]
use std::borrow::Cow;

use super::arena::Arena;
use super::scan::KeyScan;
use super::slice_info::parse_plate_bed_overrides;
use super::{
    PlateFilament, PlateFilaments, parse_filament_sequence, parse_slice_info, parse_sliced_for,
    violation,
};
use crate::error::Error;
use crate::mqtt::BedType;
use crate::quirks::printer_model_id_for_slicer_name;

/// The spelling of a plate's `bed_type` that means "follow the project's" (BambuStudio's `btDefault`, `s_keys_map_BedType`).
const DEFAULT_BED_NAME: &str = "Default Plate";

/// One of the images a sliced `.3mf` stores at its front for each plate.
///
/// All five are written stored (uncompressed) before the G-code
/// (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageKind {
    /// `Metadata/plate_<N>.png`.
    Plate,
    /// `Metadata/plate_<N>_small.png`, the 128×128 thumbnail.
    Small,
    /// `Metadata/plate_no_light_<N>.png`.
    NoLight,
    /// `Metadata/top_<N>.png`.
    Top,
    /// `Metadata/pick_<N>.png`; decode its pixels with [`pick_identify_id`](super::pick_identify_id).
    Pick,
}

impl ImageKind {
    /// Every kind, in the order the slicers list them.
    pub const ALL: [Self; 5] = [
        Self::Plate,
        Self::Small,
        Self::NoLight,
        Self::Top,
        Self::Pick,
    ];

    /// The archive member holding this kind of image for `plate`.
    #[must_use]
    pub fn member(self, plate: u32) -> String {
        match self {
            Self::Plate => format!("Metadata/plate_{plate}.png"),
            Self::Small => format!("Metadata/plate_{plate}_small.png"),
            Self::NoLight => format!("Metadata/plate_no_light_{plate}.png"),
            Self::Top => format!("Metadata/top_{plate}.png"),
            Self::Pick => format!("Metadata/pick_{plate}.png"),
        }
    }

    /// The kind and plate an archive member name is an image of, or `None`.
    pub(crate) fn of(name: &[u8]) -> Option<(Self, u32)> {
        let rest = name.strip_prefix(b"Metadata/")?;
        let numbered = |prefix: &[u8], suffix: &[u8]| -> Option<u32> {
            let digits = rest.strip_prefix(prefix)?.strip_suffix(suffix)?;
            if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
                return None;
            }
            core::str::from_utf8(digits)
                .ok()?
                .parse()
                .ok()
                .filter(|&plate| plate > 0)
        };
        numbered(b"plate_no_light_", b".png")
            .map(|plate| (Self::NoLight, plate))
            .or_else(|| numbered(b"plate_", b"_small.png").map(|plate| (Self::Small, plate)))
            .or_else(|| numbered(b"plate_", b".png").map(|plate| (Self::Plate, plate)))
            .or_else(|| numbered(b"top_", b".png").map(|plate| (Self::Top, plate)))
            .or_else(|| numbered(b"pick_", b".png").map(|plate| (Self::Pick, plate)))
    }

    /// This kind's bit in an [`ImageKinds`].
    const fn bit(self) -> u8 {
        match self {
            Self::Plate => 1,
            Self::Small => 2,
            Self::NoLight => 4,
            Self::Top => 8,
            Self::Pick => 16,
        }
    }
}

/// A set of [`ImageKind`]s, combined with `|`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ImageKinds(u8);

impl ImageKinds {
    /// No kind.
    pub const NONE: Self = Self(0);
    /// [`ImageKind::Plate`].
    pub const PLATE: Self = Self(ImageKind::Plate.bit());
    /// [`ImageKind::Small`].
    pub const SMALL: Self = Self(ImageKind::Small.bit());
    /// [`ImageKind::NoLight`].
    pub const NO_LIGHT: Self = Self(ImageKind::NoLight.bit());
    /// [`ImageKind::Top`].
    pub const TOP: Self = Self(ImageKind::Top.bit());
    /// [`ImageKind::Pick`].
    pub const PICK: Self = Self(ImageKind::Pick.bit());
    /// Every kind.
    pub const ALL: Self = Self(
        ImageKind::Plate.bit()
            | ImageKind::Small.bit()
            | ImageKind::NoLight.bit()
            | ImageKind::Top.bit()
            | ImageKind::Pick.bit(),
    );

    /// Whether `kind` is in the set.
    #[must_use]
    pub const fn contains(self, kind: ImageKind) -> bool {
        self.0 & kind.bit() != 0
    }

    /// The kinds in either set, usable in a `const`; `a | b` is the same.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The kinds in the set, in [`ImageKind::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = ImageKind> {
        ImageKind::ALL
            .into_iter()
            .filter(move |kind| self.contains(*kind))
    }
}

impl core::ops::BitOr for ImageKinds {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// Which plates' images a read keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlateSelection {
    /// Every plate the file has images for.
    All,
    /// Only these plates, 1-based.
    Only(Vec<u32>),
}

impl PlateSelection {
    /// Whether `plate` is selected.
    pub(crate) fn includes(&self, plate: u32) -> bool {
        match self {
            Self::All => true,
            Self::Only(plates) => plates.contains(&plate),
        }
    }
}

/// What [`PrinterClient::read_project`](crate::client::PrinterClient::read_project) and [`read_project`](super::read_project) read of a `.3mf`; the default asks for nothing.
///
/// Built by chaining: `ProjectReadOptions::default().gcode_plates().slice_info()`.
/// [`print_dialog`](Self::print_dialog) is what a print dialog needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectReadOptions {
    pub(crate) gcode_plates: bool,
    pub(crate) slice_info: bool,
    pub(crate) sliced_for: bool,
    pub(crate) plate_filaments: bool,
    pub(crate) bed_types: bool,
    pub(crate) filament_sequence: bool,
    pub(crate) images: Option<(PlateSelection, ImageKinds)>,
    /// Whether the printer has more than one nozzle, so plate filaments must come from `slice_info.config`.
    ///
    /// The front has no `filament_maps`, nozzle groups or `<nozzle>` elements, which a dual-nozzle
    /// or rack printer's mapping needs. `PrinterClient::read_project` sets it from the model.
    pub(crate) multi_nozzle: bool,
}

impl ProjectReadOptions {
    /// Wants the plates the file holds G-code for ([`ProjectRead::gcode_plates`]).
    #[must_use]
    pub fn gcode_plates(mut self) -> Self {
        self.gcode_plates = true;
        self
    }

    /// Wants `Metadata/slice_info.config` itself ([`ProjectRead::slice_info_text`]), which is after the G-code.
    ///
    /// A file without it is [`Error::NotSliced`]. For the model or a plate's filaments alone,
    /// [`sliced_for`](Self::sliced_for) and [`plate_filaments`](Self::plate_filaments) can stop at
    /// the front of the file instead.
    #[must_use]
    pub fn slice_info(mut self) -> Self {
        self.slice_info = true;
        self
    }

    /// Wants the printer type id the file was sliced for ([`ProjectRead::sliced_for`]).
    ///
    /// Taken from `project_settings.config`'s `printer_model` when a supported model carries that
    /// name, which needs only the front of the file; otherwise from `slice_info.config`, after the
    /// G-code. A file with neither is [`Error::NotSliced`].
    #[must_use]
    pub fn sliced_for(mut self) -> Self {
        self.sliced_for = true;
        self
    }

    /// Wants each plate's filaments ([`ProjectRead::plate_filaments`]).
    ///
    /// For a file with one plate of G-code they come from the front: that plate's
    /// `plate_<N>.json` and `project_settings.config`. A file with several plates, or a front that
    /// doesn't list them, is read on to `slice_info.config`. A file with neither is
    /// [`Error::NotSliced`].
    #[must_use]
    pub fn plate_filaments(mut self) -> Self {
        self.plate_filaments = true;
        self
    }

    /// Wants what the file records of each plate's bed type ([`ProjectRead::bed_type`]).
    ///
    /// For a file with one plate of G-code, that plate's `Metadata/plate_<N>.json` gives it, at the
    /// front of the file. Otherwise the read goes on to `Metadata/model_settings.config` and uses
    /// `Metadata/project_settings.config` with it. A file lacking them is not an error: the plates
    /// it can't say anything about have no bed type.
    ///
    /// **Memory:** `model_settings.config` (about 16 KB), when read, is kept whole in the buffer.
    /// `project_settings.config` (about 64 KB inflated) and `plate_<N>.json` are never kept: the
    /// keys wanted are scanned out as they inflate, in a 32 KiB window borrowed from the end of the
    /// buffer (the caller's slice, or a `Vec` grown for the read) and released when the member
    /// ends. So the bed types cost a transient 32 KiB, plus 16 KB kept for a multi-plate file.
    #[must_use]
    pub fn bed_types(mut self) -> Self {
        self.bed_types = true;
        self
    }

    /// Wants each plate's filament change order ([`ProjectRead::filament_sequence`]), from `Metadata/filament_sequence.json`.
    ///
    /// The ids are the order the slice changes to filaments, **1-based as the file writes them**,
    /// which is what
    /// [`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping)
    /// takes. BambuStudio reads a plate's list from the key `filament_sequence` and falls back to
    /// `sequence`. A file with no such member is not an error: the plate's sequence is empty,
    /// which is what BambuStudio then sends the printer.
    ///
    /// The member sits after the G-code, so over FTPS this alone reads about a whole download, and
    /// it is known absent only at the central directory. Over the file tunnel it is one `SUB_FILE`
    /// request, and from a local file one central directory lookup. A kept member is held whole in
    /// the buffer (a few KB).
    #[must_use]
    pub fn filament_sequence(mut self) -> Self {
        self.filament_sequence = true;
        self
    }

    /// Wants the front-section images of `kinds` for the selected plates, replacing an earlier call.
    #[must_use]
    pub fn images(mut self, plates: PlateSelection, kinds: ImageKinds) -> Self {
        self.images = Some((plates, kinds));
        self
    }

    /// What a print dialog needs: the G-code plates, the model the file was sliced for, each plate's filaments, the bed types, and every plate's `plate_<N>_small.png`.
    ///
    /// For a file with one plate of G-code whose model a supported row names, all of it comes from
    /// the front of the file, a few hundred KB however long the G-code is. A file with several
    /// plates is read on to `slice_info.config` and `model_settings.config`, after the G-code.
    /// [`ProjectRead::slice_info_text`] is `None` unless that happened; chain
    /// [`slice_info`](Self::slice_info) to always have it.
    ///
    /// The images default to the 128×128 thumbnail ([`ImageKinds::SMALL`]), about 3 KB a plate
    /// against about 15 KB for the 512×512 `plate_<N>.png`: a C6 with MQTT and FTPS open had
    /// about 85 KB to spare for a 3-plate file's whole read, which the larger kind doesn't fit
    /// (sizes from the offsets in `reference/02_ftps.md` [REF-FTPS-3MF-FRONT]: `plate_1.png` at
    /// 286, `plate_1_small.png` at 14924, `plate_no_light_1.png` at 17986).
    ///
    /// To ask for other kinds, chain [`images`](Self::images) onto it, which replaces this
    /// call's choice: `ProjectReadOptions::print_dialog().images(PlateSelection::All,
    /// ImageKinds::PLATE)`. `ImageKinds::NONE` asks for no images.
    #[must_use]
    pub fn print_dialog() -> Self {
        Self::default()
            .gcode_plates()
            .sliced_for()
            .plate_filaments()
            .bed_types()
            .images(PlateSelection::All, ImageKinds::SMALL)
    }

    /// Whether the options ask for nothing, so a read has nothing to do.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.gcode_plates
            && !self.slice_info
            && !self.sliced_for
            && !self.plate_filaments
            && !self.bed_types
            && !self.filament_sequence
            && self.images.as_ref().is_none_or(|(plates, kinds)| {
                *kinds == ImageKinds::NONE || *plates == PlateSelection::Only(Vec::new())
            })
    }
}

/// Where a kept member sits in the read's arena.
pub(crate) type Span = Range<usize>;

/// The members one read kept, as places in its arena, before they are parsed.
#[derive(Debug, Default)]
pub(crate) struct ProjectParts {
    /// The plates with G-code in archive order; `Some` when the read wanted them.
    pub(crate) gcode_plates: Option<Vec<u32>>,
    /// `Metadata/slice_info.config`, inflated.
    pub(crate) slice_info: Option<Span>,
    /// `Metadata/model_settings.config`, inflated.
    pub(crate) model_settings: Option<Span>,
    /// `Metadata/filament_sequence.json`, inflated; `None` when it wasn't read or the file has none.
    pub(crate) filament_sequence: Option<Span>,
    /// What `Metadata/project_settings.config` says: `Some` once the member has passed.
    ///
    /// The member itself is never kept (see [`KeyScan`]).
    pub(crate) project: Option<ProjectSettings>,
    /// What each `Metadata/plate_<N>.json` that passed says, by plate.
    pub(crate) plate_fronts: Vec<(u32, PlateFront)>,
    /// The images kept.
    pub(crate) images: Vec<(u32, ImageKind, Span)>,
    /// How many bytes of the arena the kept members fill; the next member starts here.
    pub(crate) used: usize,
}

impl ProjectParts {
    /// Nothing kept yet, with the G-code list open when `options` wants it or needs it to judge the front.
    pub(crate) fn new(options: &ProjectReadOptions) -> Self {
        Self {
            gcode_plates: (options.gcode_plates || options.plate_filaments || options.bed_types)
                .then(Vec::new),
            ..Self::default()
        }
    }

    /// The plate when the file holds G-code for exactly one.
    fn single_plate(&self) -> Option<u32> {
        match self.gcode_plates.as_deref()? {
            [plate] => Some(*plate),
            _ => None,
        }
    }

    /// The printer type id the front names, when a supported model carries `project_settings.config`'s `printer_model`.
    pub(crate) fn front_sliced_for(&self) -> Option<&'static str> {
        self.project.as_ref()?.printer_model_id()
    }

    /// The plate's filaments from the front, for a file with one plate of G-code (complete only once the G-code list is).
    pub(crate) fn front_filaments(&self, options: &ProjectReadOptions) -> Option<PlateFilaments> {
        if options.multi_nozzle {
            return None;
        }
        let plate = self.single_plate()?;
        front_plate_filaments(self.project.as_ref()?, &self.plate_fronts, plate)
    }

    /// The plate's bed type from its `plate_<N>.json`, for a file with one plate of G-code.
    pub(crate) fn front_bed(&self) -> Option<(u32, BedType)> {
        let plate = self.single_plate()?;
        let (_, front) = self.plate_fronts.iter().find(|(p, _)| *p == plate)?;
        Some((plate, front.bed?))
    }

    /// Where the image of `kind` for `plate` was kept, if it was.
    pub(crate) fn image(&self, plate: u32, kind: ImageKind) -> Option<&Span> {
        self.images
            .iter()
            .find(|(p, k, _)| *p == plate && *k == kind)
            .map(|(_, _, span)| span)
    }

    /// Copies `bytes`, a member that arrived whole, into `arena` after what is kept, and returns where it landed.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] naming `member` and its size when the arena has no room left.
    pub(crate) fn keep<'b, A: Arena<'b>>(
        &mut self,
        arena: &mut A,
        member: &str,
        bytes: &[u8],
    ) -> Result<Span, Error> {
        let start = self.used;
        let end = start.saturating_add(bytes.len());
        arena.ensure(end, end).map_err(|_| {
            Error::InvalidArgument(
                format!(
                    "{member} ({} bytes) doesn't fit: {} of the {}-byte buffer are left",
                    group_digits(bytes.len() as u64),
                    group_digits(arena.limit().saturating_sub(start) as u64),
                    group_digits(arena.limit() as u64)
                )
                .into(),
            )
        })?;
        arena.bytes_mut()[start..end].copy_from_slice(bytes);
        self.used = end;
        Ok(start..end)
    }
}

/// What the file records about bed types, resolved per plate.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BedTypes {
    /// The plates `model_settings.config` lists, with the bed type each resolves to.
    plates: Vec<(u32, Option<BedType>)>,
    /// The bed type of a plate that list doesn't name.
    unlisted: Option<BedType>,
}

/// The `project_settings.config` keys a read takes, in [`ProjectSettings::from_scan`]'s order.
pub(crate) const PROJECT_KEYS: &[&str] = &[
    "curr_bed_type",
    "printer_model",
    "filament_type",
    "filament_colour",
    "filament_ids",
    "filament_is_support",
];

/// The `plate_<N>.json` keys a read takes, in [`PlateFront::from_scan`]'s order.
///
/// BambuStudio's `PlateBBoxData::to_json` (`libslic3r/GCode/ThumbnailData.hpp`).
pub(crate) const PLATE_JSON_KEYS: &[&str] = &[
    "filament_ids",
    "filament_colors",
    "bed_type",
    "nozzle_diameter",
];

/// What `project_settings.config` says that a read uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ProjectSettings {
    /// `curr_bed_type`, when [`BedType::from_slicer_name`] knows it.
    pub(crate) bed: Option<BedType>,
    /// `printer_model`, such as `"Bambu Lab P1S"`.
    pub(crate) printer_model: Option<String>,
    /// Every project filament, 0-based as `plate_<N>.json` numbers them; `None` without `filament_type`.
    pub(crate) slots: Option<Vec<ProjectSlot>>,
}

/// One project filament, as `project_settings.config` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectSlot {
    /// The material as `slice_info.config` would name it (see [`slice_type`]).
    pub(crate) filament_type: String,
    /// `filament_colour`, `"#RRGGBB"`.
    pub(crate) colour: String,
    /// `filament_ids`: the preset id BambuStudio also writes as `slice_info.config`'s `tray_info_idx`.
    pub(crate) preset_id: String,
}

impl ProjectSettings {
    /// Reads the scan of [`PROJECT_KEYS`].
    pub(crate) fn from_scan(scan: &KeyScan) -> Self {
        let text = |index: usize, slot: usize| {
            scan.list(index)
                .and_then(|items| items.get(slot))
                .cloned()
                .unwrap_or_default()
        };
        let slots = scan.list(2).map(|types| {
            types
                .iter()
                .enumerate()
                .map(|(slot, raw)| ProjectSlot {
                    filament_type: slice_type(raw, text(5, slot) == "1"),
                    colour: text(3, slot),
                    preset_id: text(4, slot),
                })
                .collect()
        });
        Self {
            bed: scan
                .scalar(0)
                .and_then(|name| BedType::from_slicer_name(name.trim())),
            printer_model: scan.scalar(1).map(String::from),
            slots,
        }
    }

    /// The printer type id `printer_model` stands for, when a supported model carries that name.
    pub(crate) fn printer_model_id(&self) -> Option<&'static str> {
        printer_model_id_for_slicer_name(self.printer_model.as_deref()?)
    }
}

/// A filament's material as `slice_info.config` writes it: a support filament of PLA, PA or ABS is `PLA-S`, `PA-S` or `ABS-S`.
///
/// BambuStudio's `DynamicPrintConfig::get_filament_type` (`PrintConfig.cpp`), on a config with no
/// `filament_id` key (`project_settings.config` has `filament_ids` instead). That function's other
/// branch names a support filament by its `GFS00`/`GFS01` preset; with no such key it isn't taken.
fn slice_type(filament_type: &str, support: bool) -> String {
    let support_type = match filament_type {
        "PLA" => "PLA-S",
        "PA" => "PA-S",
        "ABS" => "ABS-S",
        other => other,
    };
    String::from(if support { support_type } else { filament_type })
}

/// What one `plate_<N>.json` says that a read uses.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PlateFront {
    /// The project filaments the plate prints with, 0-based; `None` when absent or one isn't a number.
    pub(crate) filament_ids: Option<Vec<u32>>,
    /// Their colours, in the same order.
    pub(crate) filament_colors: Vec<String>,
    /// The plate's effective bed type, when [`BedType::from_plate_name`] knows it.
    pub(crate) bed: Option<BedType>,
    /// The nozzle diameter the plate was sliced for, when above zero.
    pub(crate) nozzle_diameter: Option<f32>,
}

impl PlateFront {
    /// Reads the scan of [`PLATE_JSON_KEYS`].
    pub(crate) fn from_scan(scan: &KeyScan) -> Self {
        Self {
            filament_ids: scan.list(0).and_then(|ids| {
                ids.iter()
                    .map(|id| id.trim().parse::<u32>().ok())
                    .collect::<Option<Vec<u32>>>()
            }),
            filament_colors: scan.list(1).map(<[String]>::to_vec).unwrap_or_default(),
            bed: scan
                .scalar(2)
                .and_then(|name| BedType::from_plate_name(name.trim())),
            nozzle_diameter: scan
                .scalar(3)
                .and_then(|d| d.trim().parse::<f32>().ok())
                .filter(|d| *d > 0.0),
        }
    }
}

/// Plate `plate`'s filaments from the front, or `None` when the front doesn't list them all.
///
/// Built as `slice_info.config` would list them for a single-nozzle printer: `id` is the
/// 0-based project filament plus one, the type is [`ProjectSlot::filament_type`], the colour the
/// plate's own, `tray_info_idx` the preset id. A list naming a filament twice is not trusted: it
/// is the mark of BambuStudio's exporter adding several plates' filaments to one entry. No
/// `filament_maps`, nozzle groups or `<nozzle>` elements: the front doesn't record them, so a
/// read for a printer with more than one nozzle never takes this path
/// (`ProjectReadOptions::multi_nozzle`).
fn front_plate_filaments(
    project: &ProjectSettings,
    fronts: &[(u32, PlateFront)],
    plate: u32,
) -> Option<PlateFilaments> {
    let (_, front) = fronts.iter().find(|(p, _)| *p == plate)?;
    let ids = front.filament_ids.as_ref()?;
    let slots = project.slots.as_ref()?;
    if ids.is_empty() || ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id)) {
        return None;
    }
    let filaments = ids
        .iter()
        .enumerate()
        .map(|(at, &id)| {
            let slot = slots.get(usize::try_from(id).ok()?)?;
            Some(PlateFilament {
                id: id.checked_add(1)?,
                filament_type: slot.filament_type.clone(),
                color: front
                    .filament_colors
                    .get(at)
                    .cloned()
                    .unwrap_or_else(|| slot.colour.clone()),
                tray_info_idx: slot.preset_id.clone(),
                nozzle_diameter: front.nozzle_diameter,
                nozzle_volume_type: None,
                nozzle_groups: Vec::new(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(PlateFilaments {
        plate,
        filaments,
        filament_maps: None,
        printer_model_id: project.printer_model_id().map(String::from),
        dynamic_nozzle_map: false,
        nozzles: Vec::new(),
    })
}

/// Writes `n` with a space between thousands (`36 864`), for a message.
pub(crate) fn group_digits(n: u64) -> String {
    let digits = format!("{n}");
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// What one read of a `.3mf` returned: the parts [`ProjectReadOptions`] asked for.
///
/// Borrows the buffer the read was given, which holds every member the read kept
/// (`slice_info.config`, `model_settings.config` and the images, one after another); a part that
/// wasn't asked for is simply absent (`None`, or an error from the method that needs it).
/// [`into_owned`](Self::into_owned) copies what is kept out of the buffer so the result outlives it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectRead<'b> {
    /// The plates the file holds G-code for, in archive order.
    ///
    /// `Some` when [`gcode_plates`](ProjectReadOptions::gcode_plates) was asked for, or the read
    /// needed it to judge the front ([`plate_filaments`](ProjectReadOptions::plate_filaments),
    /// [`bed_types`](ProjectReadOptions::bed_types)), and then possibly empty.
    ///
    /// Exactly one plate is the plate a print of this file runs; with several the file can't say
    /// which (`.claude/rules/job-plate-resolution.md`).
    pub gcode_plates: Option<Vec<u32>>,
    data: Cow<'b, [u8]>,
    slice_info: Option<Span>,
    /// `Some` when the filament sequence was asked for; its inner `None` is a file with no such member.
    filament_sequence: Option<Option<Span>>,
    beds: Option<BedTypes>,
    images: Vec<(u32, ImageKind, Span)>,
    /// The id the front names, when [`sliced_for`](ProjectReadOptions::sliced_for) was asked for.
    front_sliced_for: Option<&'static str>,
    /// The single plate's filaments from the front, when they were asked for and `slice_info.config` wasn't read.
    front_filaments: Option<PlateFilaments>,
}

impl<'b> ProjectRead<'b> {
    /// Builds the result from what the read kept in `arena`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidProjectFile`] for a `slice_info.config` that isn't UTF-8.
    pub(crate) fn from_parts<A: Arena<'b>>(
        options: &ProjectReadOptions,
        parts: ProjectParts,
        arena: A,
    ) -> Result<Self, Error> {
        let data = arena.into_bytes(parts.used);
        if let Some(span) = &parts.slice_info {
            core::str::from_utf8(&data[span.clone()])
                .map_err(|_| violation("slice_info.config is not valid UTF-8"))?;
        }
        if let Some(span) = &parts.filament_sequence {
            core::str::from_utf8(&data[span.clone()])
                .map_err(|_| violation("filament_sequence.json is not valid UTF-8"))?;
        }
        let project_bed = parts.project.as_ref().and_then(|p| p.bed);
        let beds = options
            .bed_types
            .then(|| match (&parts.model_settings, parts.front_bed()) {
                // One plate and no model_settings.config: the plate's own record of its bed.
                (None, Some((plate, bed))) => BedTypes {
                    plates: vec![(plate, Some(bed))],
                    unlisted: None,
                },
                (model, _) => resolve_bed_types(model.clone().map(|span| &data[span]), project_bed),
            });
        let front_sliced_for = options
            .sliced_for
            .then(|| parts.front_sliced_for())
            .flatten();
        let front_filaments = (options.plate_filaments && parts.slice_info.is_none())
            .then(|| parts.front_filaments(options))
            .flatten();
        Ok(Self {
            gcode_plates: parts.gcode_plates,
            slice_info: parts.slice_info,
            filament_sequence: options.filament_sequence.then_some(parts.filament_sequence),
            beds,
            images: parts.images,
            data,
            front_sliced_for,
            front_filaments,
        })
    }

    /// A result for a read that asked for nothing.
    pub(crate) fn empty() -> Self {
        Self::default()
    }

    /// The same result with what it kept copied out of the buffer, for a caller that keeps it past the buffer's life.
    ///
    /// Copies every member the read kept, `model_settings.config` included.
    #[must_use]
    pub fn into_owned(self) -> ProjectRead<'static> {
        ProjectRead {
            gcode_plates: self.gcode_plates,
            data: Cow::Owned(self.data.into_owned()),
            slice_info: self.slice_info,
            filament_sequence: self.filament_sequence,
            beds: self.beds,
            images: self.images,
            front_sliced_for: self.front_sliced_for,
            front_filaments: self.front_filaments,
        }
    }

    /// The text of `Metadata/slice_info.config`, or `None` when the read didn't reach it.
    ///
    /// Always there when [`slice_info`](ProjectReadOptions::slice_info) was asked for; a read that
    /// asked only for what the front can answer has it only when the front couldn't. What
    /// [`parse_slice_info`] and [`parse_sliced_for`] take.
    #[must_use]
    pub fn slice_info_text(&self) -> Option<&str> {
        let span = self.slice_info.clone()?;
        // Checked as UTF-8 when the result was built.
        core::str::from_utf8(&self.data[span]).ok()
    }

    /// Plate `plate`'s filaments: from `slice_info.config` ([`parse_slice_info`]) when the read reached it, else from the front.
    ///
    /// The front gives them for a file with one plate of G-code
    /// ([`plate_filaments`](ProjectReadOptions::plate_filaments)). They then carry no nozzle
    /// groups, `filament_maps` or `<nozzle>` elements, and `tray_info_idx` is the project's preset
    /// id: BambuStudio writes the same value to `slice_info.config`, while OrcaSlicer writes its
    /// own preset ids to the project and a `GF…` id to `slice_info.config`, so for an OrcaSlicer
    /// file the AMS match falls back from preset class to colour within the material.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when neither source is in this read (nothing asked for the
    /// filaments, or `plate` isn't the single plate the front answered for), or the file lists
    /// plates but not `plate`; [`Error::NotSliced`] when it lists no plate;
    /// [`Error::InvalidProjectFile`] for markup [`parse_slice_info`] can't read.
    pub fn plate_filaments(&self, plate: u32) -> Result<PlateFilaments, Error> {
        if let Some(text) = self.slice_info_text() {
            return parse_slice_info(text, plate);
        }
        match &self.front_filaments {
            Some(front) if front.plate == plate => Ok(front.clone()),
            _ => Err(not_in_read(
                "plate filaments",
                "ProjectReadOptions::plate_filaments",
            )),
        }
    }

    /// The printer type id the file was sliced for: from `slice_info.config` ([`parse_sliced_for`]) when the read reached it, else from the front's `printer_model`.
    ///
    /// Pass it to [`PrintJobConfig::sliced_for`](crate::mqtt::PrintJobConfig::sliced_for).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when neither [`sliced_for`](ProjectReadOptions::sliced_for)
    /// nor [`slice_info`](ProjectReadOptions::slice_info) was asked for;
    /// [`Error::NotSliced`] when the file lists no sliced plate;
    /// [`Error::InvalidProjectFile`] when two plates name different ids.
    pub fn sliced_for(&self) -> Result<Option<String>, Error> {
        if let Some(text) = self.slice_info_text() {
            return parse_sliced_for(text);
        }
        self.front_sliced_for
            .map(|id| Some(String::from(id)))
            .ok_or_else(|| not_in_read("the sliced-for model", "ProjectReadOptions::sliced_for"))
    }

    /// Plate `plate`'s filament change order: the filament ids in the order the slice changes to them, **1-based as the file writes them**.
    ///
    /// This is what
    /// [`PrinterClient::get_auto_nozzle_mapping`](crate::client::PrinterClient::get_auto_nozzle_mapping)
    /// takes. The member is `Metadata/filament_sequence.json`, `{"plate_N": {"filament_sequence":
    /// [1, 2, ...]}}`, and BambuStudio falls back to the key `"sequence"` when a plate has no
    /// `"filament_sequence"` (`_BBS_3MF_Importer`, `bbs_3mf.cpp`; [`parse_filament_sequence`]).
    /// A file with no such member, or none for `plate`, gives an empty list: BambuStudio then
    /// sends the printer an empty filament sequence.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when [`filament_sequence`](ProjectReadOptions::filament_sequence)
    /// wasn't asked for; [`Error::InvalidProjectFile`] when the member isn't JSON this reader
    /// follows.
    pub fn filament_sequence(&self, plate: u32) -> Result<Vec<u32>, Error> {
        let Some(member) = &self.filament_sequence else {
            return Err(not_in_read(
                "the filament sequence",
                "ProjectReadOptions::filament_sequence",
            ));
        };
        let Some(span) = member else {
            return Ok(Vec::new());
        };
        // Checked as UTF-8 when the result was built.
        let text = core::str::from_utf8(&self.data[span.clone()])
            .map_err(|_| violation("filament_sequence.json is not valid UTF-8"))?;
        parse_filament_sequence(text, plate)
    }

    /// The bed type the file records for `plate`, or `None`.
    ///
    /// `None` when [`bed_types`](ProjectReadOptions::bed_types) wasn't asked for, and when the
    /// file says nothing known about the plate: neither a plate override nor a project value
    /// that [`BedType::from_slicer_name`] knows. A plate's own override
    /// (`Metadata/model_settings.config`) wins, unless it is `"Default Plate"`, which follows
    /// the project's (`Metadata/project_settings.config`, `curr_bed_type`). An override this
    /// crate doesn't know is `None`, not the project's. **What the firmware does with each
    /// value is not verified on hardware**; see [`PrintJobConfig::bed_type`](crate::mqtt::PrintJobConfig::bed_type).
    #[must_use]
    pub fn bed_type(&self, plate: u32) -> Option<BedType> {
        let beds = self.beds.as_ref()?;
        beds.plates
            .iter()
            .find(|(p, _)| *p == plate)
            .map_or(beds.unlisted, |(_, bed)| *bed)
    }

    /// The image of `kind` for `plate`, or `None` when it wasn't asked for or the file has none.
    #[must_use]
    pub fn image(&self, plate: u32, kind: ImageKind) -> Option<&[u8]> {
        self.images
            .iter()
            .find(|(p, k, _)| *p == plate && *k == kind)
            .map(|(_, _, span)| &self.data[span.clone()])
    }

    /// Every image kept, as `(plate, kind, bytes)`, in no specified order.
    ///
    /// Use [`image`](Self::image) to get a particular plate's image.
    pub fn images(&self) -> impl Iterator<Item = (u32, ImageKind, &[u8])> {
        self.images
            .iter()
            .map(|(plate, kind, span)| (*plate, *kind, &self.data[span.clone()]))
    }

    /// The `slice_info.config` text, borrowed from the caller's buffer for the buffer's whole lifetime.
    ///
    /// `None` when it wasn't asked for, or the result owns its data.
    pub(crate) fn borrowed_slice_info(&self) -> Option<&'b str> {
        let Cow::Borrowed(data) = &self.data else {
            return None;
        };
        core::str::from_utf8(&data[self.slice_info.clone()?]).ok()
    }

    /// The image of `kind` for `plate`, borrowed from the caller's buffer for the buffer's whole lifetime.
    ///
    /// `None` when there is no such image, or the result owns its data.
    pub(crate) fn borrowed_image(&self, plate: u32, kind: ImageKind) -> Option<&'b [u8]> {
        let Cow::Borrowed(data) = &self.data else {
            return None;
        };
        let (_, _, span) = self
            .images
            .iter()
            .find(|(p, k, _)| *p == plate && *k == kind)?;
        Some(&data[span.clone()])
    }
}

/// The error for a part a read didn't take, naming the option that asks for it.
fn not_in_read(part: &str, option: &str) -> Error {
    Error::InvalidArgument(format!("{part}: not part of this read; ask with {option}").into())
}

/// Resolves each plate's bed type from the two config members, whichever of them the file had.
fn resolve_bed_types(model_settings: Option<&[u8]>, project: Option<BedType>) -> BedTypes {
    let Some(model_settings) = model_settings else {
        return BedTypes {
            plates: Vec::new(),
            unlisted: project,
        };
    };
    let overrides = core::str::from_utf8(model_settings)
        .map_err(|_| violation("model_settings.config is not valid UTF-8"))
        .and_then(parse_plate_bed_overrides);
    match overrides {
        Ok(overrides) => BedTypes {
            plates: overrides
                .into_iter()
                .map(|(plate, name)| {
                    let bed = match name.as_deref().map(str::trim) {
                        None | Some(DEFAULT_BED_NAME) => project,
                        Some(name) => BedType::from_slicer_name(name),
                    };
                    (plate, bed)
                })
                .collect(),
            unlisted: project,
        },
        Err(e) => {
            // A plate may override the project, and this file's overrides can't be read, so the
            // project's value would be a guess for any plate.
            log::debug!("model_settings.config is unreadable, so no plate has a bed type: {e}");
            BedTypes {
                plates: Vec::new(),
                unlisted: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "std"))]
    use alloc::vec;
    #[cfg(not(feature = "std"))]
    use alloc::vec::Vec;

    use super::super::arena::VecArena;
    use super::*;

    const MODEL_SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n  \
        <object id=\"2\">\n    <metadata key=\"name\" value=\"cube\"/>\n  </object>\n  \
        <plate>\n    <metadata key=\"plater_id\" value=\"1\"/>\n    \
        <metadata key=\"plater_name\" value=\"\"/>\n    \
        <model_instance>\n      <metadata key=\"object_id\" value=\"2\"/>\n    </model_instance>\n  </plate>\n  \
        <plate>\n    <metadata key=\"plater_id\" value=\"2\"/>\n    \
        <metadata key=\"bed_type\" value=\"Textured PEI Plate\"/>\n  </plate>\n  \
        <plate>\n    <metadata key=\"plater_id\" value=\"3\"/>\n    \
        <metadata key=\"bed_type\" value=\"Default Plate\"/>\n  </plate>\n  \
        <plate>\n    <metadata key=\"plater_id\" value=\"4\"/>\n    \
        <metadata key=\"bed_type\" value=\"Mystery Plate\"/>\n  </plate>\n</config>\n";
    const PROJECT_SETTINGS: &str = r#"{"curr_bed_type": "Cool Plate", "other": [1, {"x": 2}]}"#;

    fn beds(model: Option<&str>, project: Option<&str>) -> ProjectRead<'static> {
        let options = ProjectReadOptions::default().bed_types();
        let mut parts = ProjectParts::new(&options);
        let mut arena = VecArena::unbounded();
        parts.model_settings =
            model.map(|m| parts.keep(&mut arena, "model", m.as_bytes()).unwrap());
        parts.project = project.map(settings);
        ProjectRead::from_parts(&options, parts, arena).unwrap()
    }

    fn settings(text: &str) -> ProjectSettings {
        let mut scan = KeyScan::new(PROJECT_KEYS);
        scan.feed(text.as_bytes());
        ProjectSettings::from_scan(&scan)
    }

    #[test]
    fn test_bed_type_plate_override_beats_the_project() {
        let read = beds(Some(MODEL_SETTINGS), Some(PROJECT_SETTINGS));
        // No override: the project's. Override: its own. "Default Plate": the project's.
        assert_eq!(read.bed_type(1), Some(BedType::CoolPlate));
        assert_eq!(read.bed_type(2), Some(BedType::TexturedPeiPlate));
        assert_eq!(read.bed_type(3), Some(BedType::CoolPlate));
        // An override spelling this crate doesn't know is not the project's.
        assert_eq!(read.bed_type(4), None);
        // A plate the list doesn't name follows the project.
        assert_eq!(read.bed_type(9), Some(BedType::CoolPlate));
    }

    #[test]
    fn test_bed_type_with_a_member_missing() {
        // No model_settings: the project's for every plate.
        let read = beds(None, Some(PROJECT_SETTINGS));
        assert_eq!(read.bed_type(1), Some(BedType::CoolPlate));
        // No project_settings: only a plate's own override is known.
        let read = beds(Some(MODEL_SETTINGS), None);
        assert_eq!(read.bed_type(1), None);
        assert_eq!(read.bed_type(2), Some(BedType::TexturedPeiPlate));
        assert_eq!(read.bed_type(3), None);
        // Neither.
        assert_eq!(beds(None, None).bed_type(1), None);
        // An unknown project spelling, a missing key and broken JSON are all "unknown".
        for project in [r#"{"curr_bed_type": "Nope"}"#, "{}", "not json"] {
            assert_eq!(beds(None, Some(project)).bed_type(1), None, "{project}");
        }
    }

    #[test]
    fn test_bed_type_with_unreadable_model_settings_is_unknown() {
        let read = beds(Some("<config><plate"), Some(PROJECT_SETTINGS));
        assert_eq!(read.bed_type(1), None);
    }

    #[test]
    fn test_bed_type_without_asking_is_none() {
        let options = ProjectReadOptions::default().gcode_plates();
        let read =
            ProjectRead::from_parts(&options, ProjectParts::new(&options), VecArena::unbounded())
                .unwrap();
        assert_eq!(read.bed_type(1), None);
        assert!(matches!(read.sliced_for(), Err(Error::InvalidArgument(_))));
        assert_eq!(read.gcode_plates, Some(Vec::new()));
    }

    #[test]
    fn test_image_names() {
        let cases = [
            ("Metadata/plate_2.png", Some((ImageKind::Plate, 2))),
            ("Metadata/plate_12_small.png", Some((ImageKind::Small, 12))),
            (
                "Metadata/plate_no_light_3.png",
                Some((ImageKind::NoLight, 3)),
            ),
            ("Metadata/top_1.png", Some((ImageKind::Top, 1))),
            ("Metadata/pick_1.png", Some((ImageKind::Pick, 1))),
            ("Metadata/plate_0.png", None),
            ("Metadata/plate_.png", None),
            ("Metadata/plate_1.json", None),
            ("Metadata/plate_1.gcode", None),
            ("plate_1.png", None),
            ("Metadata/plate_x_small.png", None),
        ];
        for (name, want) in cases {
            assert_eq!(ImageKind::of(name.as_bytes()), want, "{name}");
        }
        for kind in ImageKind::ALL {
            assert_eq!(
                ImageKind::of(kind.member(7).as_bytes()),
                Some((kind, 7)),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn test_options_and_kinds() {
        assert!(ProjectReadOptions::default().is_empty());
        assert!(
            ProjectReadOptions::default()
                .images(PlateSelection::All, ImageKinds::NONE)
                .is_empty()
        );
        assert!(
            ProjectReadOptions::default()
                .images(PlateSelection::Only(vec![]), ImageKinds::PLATE)
                .is_empty()
        );
        assert!(!ProjectReadOptions::print_dialog().is_empty());
        let kinds = ImageKinds::PLATE | ImageKinds::PICK;
        assert_eq!(
            kinds.iter().collect::<Vec<_>>(),
            vec![ImageKind::Plate, ImageKind::Pick]
        );
        assert!(!kinds.contains(ImageKind::Top));
        assert_eq!(ImageKinds::ALL.iter().count(), 5);
        // The dialog's default image is the small thumbnail; `images` replaces it.
        let dialog = ProjectReadOptions::print_dialog();
        assert_eq!(
            dialog.images,
            Some((PlateSelection::All, ImageKinds::SMALL))
        );
        let plates = dialog.images(PlateSelection::All, ImageKinds::PLATE);
        assert_eq!(
            plates.images,
            Some((PlateSelection::All, ImageKinds::PLATE))
        );
    }

    /// The bed type a scan finds after being fed `text` in `chunk`-byte pieces.
    fn scanned(text: &[u8], chunk: usize) -> Option<BedType> {
        let mut scan = KeyScan::new(PROJECT_KEYS);
        for piece in text.chunks(chunk) {
            scan.feed(piece);
        }
        ProjectSettings::from_scan(&scan).bed
    }

    #[test]
    fn test_bed_scan_without_a_usable_value_is_none() {
        for text in [
            &br#"{"other": "Cool Plate"}"#[..],
            br#"{"curr_bed_type": "Nope"}"#,
            br#"{"curr_bed_type": null}"#,
            br#"{"curr_bed_type": 3}"#,
            // An escape makes the value unknown.
            br#"{"curr_bed_type": "Cool\\u0020Plate"}"#,
            b"",
            // Cut off inside the value.
            br#"{"curr_bed_type": "Cool Pla"#,
        ] {
            assert_eq!(scanned(text, 1), None, "{}", String::from_utf8_lossy(text));
        }
        // A value too long to keep is unknown, and the first match wins over a later good one.
        let long = format!(
            r#"{{"curr_bed_type": "{}", "curr_bed_type": "Cool Plate"}}"#,
            "x".repeat(super::super::scan::SCAN_VALUE_MAX + 1)
        );
        assert_eq!(scanned(long.as_bytes(), 5), None);
        let first = br#"{"curr_bed_type": "Nope", "curr_bed_type": "Cool Plate"}"#;
        assert_eq!(scanned(first, 5), None);
    }
}
