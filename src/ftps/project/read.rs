//! # What one read of a `.3mf` asks for, and what it returns
//!
//! [`ProjectReadOptions`] names the parts of a sliced `.3mf` a caller wants (the plates that hold
//! G-code, `slice_info.config`, the bed types, plate images), and
//! [`PrinterClient::read_project`](crate::client::PrinterClient::read_project) reads the file once
//! and returns them as a [`ProjectRead`]. The transfer stops as soon as the last wanted part is
//! settled, so a read that wants only plates and images ends in the file's front section, and
//! anything from `slice_info.config` costs about a whole download (the slicers write it after
//! the G-code: `reference/02_ftps.md` [REF-FTPS-3MF-FRONT]).
//!
//! **Bed type** is read the way BambuStudio records it (`_add_model_config_file_to_archive` and
//! `_save_model_to_file`, `bbs_3mf.cpp`): a plate's own `bed_type` in
//! `Metadata/model_settings.config`, written only when the plate overrides the project, else the
//! project's `curr_bed_type` in `Metadata/project_settings.config`. [`BedType::from_slicer_name`]
//! maps the spelling, and a plate the file doesn't say anything known about has no bed type.

#[cfg(not(feature = "std"))]
use alloc::borrow::Cow;
#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
use core::ops::Range;
#[cfg(feature = "std")]
use std::borrow::Cow;

use serde::Deserialize;

use super::arena::Arena;
use super::slice_info::parse_plate_bed_overrides;
use super::{PlateFilaments, parse_slice_info, parse_sliced_for, violation};
use crate::error::Error;
use crate::mqtt::BedType;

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

/// What [`PrinterClient::read_project`](crate::client::PrinterClient::read_project) reads of a `.3mf`; the default asks for nothing.
///
/// Built by chaining: `ProjectReadOptions::default().gcode_plates().slice_info()`.
/// [`print_dialog`](Self::print_dialog) is what a print dialog needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectReadOptions {
    pub(crate) gcode_plates: bool,
    pub(crate) slice_info: bool,
    pub(crate) bed_types: bool,
    pub(crate) images: Option<(PlateSelection, ImageKinds)>,
}

impl ProjectReadOptions {
    /// Wants the plates the file holds G-code for ([`ProjectRead::gcode_plates`]).
    #[must_use]
    pub fn gcode_plates(mut self) -> Self {
        self.gcode_plates = true;
        self
    }

    /// Wants `Metadata/slice_info.config`: per-plate filaments and the printer model the file was sliced for.
    ///
    /// A file without it is an error: not a sliced file.
    #[must_use]
    pub fn slice_info(mut self) -> Self {
        self.slice_info = true;
        self
    }

    /// Wants what the file records of each plate's bed type ([`ProjectRead::bed_type`]).
    ///
    /// Reads `Metadata/model_settings.config` and `Metadata/project_settings.config`. A file
    /// lacking either is not an error: the plates it can't say anything about have no bed type.
    #[must_use]
    pub fn bed_types(mut self) -> Self {
        self.bed_types = true;
        self
    }

    /// Wants the front-section images of `kinds` for the selected plates, replacing an earlier call.
    #[must_use]
    pub fn images(mut self, plates: PlateSelection, kinds: ImageKinds) -> Self {
        self.images = Some((plates, kinds));
        self
    }

    /// What a print dialog needs: the G-code plates, `slice_info.config`, the bed types, and every plate's `plate_<N>.png`.
    #[must_use]
    pub fn print_dialog() -> Self {
        Self::default()
            .gcode_plates()
            .slice_info()
            .bed_types()
            .images(PlateSelection::All, ImageKinds::PLATE)
    }

    /// Whether the options ask for nothing, so a read has nothing to do.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.gcode_plates
            && !self.slice_info
            && !self.bed_types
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
    /// `Metadata/project_settings.config`, inflated.
    pub(crate) project_settings: Option<Span>,
    /// The images kept.
    pub(crate) images: Vec<(u32, ImageKind, Span)>,
    /// How many bytes of the arena the kept members fill; the next member starts here.
    pub(crate) used: usize,
}

impl ProjectParts {
    /// Nothing kept yet, with the G-code list open when `options` wants it.
    pub(crate) fn new(options: &ProjectReadOptions) -> Self {
        Self {
            gcode_plates: options.gcode_plates.then(Vec::new),
            ..Self::default()
        }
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
                    "{member} is {} bytes, but only {} bytes of the buffer are left",
                    bytes.len(),
                    arena.limit().saturating_sub(start)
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

/// The one field of `project_settings.config` the bed type needs; every other field is ignored.
#[derive(Deserialize)]
struct ProjectSettings {
    curr_bed_type: Option<String>,
}

/// What one read of a `.3mf` returned: the parts [`ProjectReadOptions`] asked for.
///
/// Borrows the buffer the read was given, which holds every member the read kept
/// (`slice_info.config`, the bed-type configs and the images, one after another); a part that
/// wasn't asked for is simply absent (`None`, or an error from the method that needs it).
/// [`into_owned`](Self::into_owned) copies what is kept out of the buffer so the result outlives it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectRead<'b> {
    /// The plates the file holds G-code for, in archive order.
    ///
    /// `Some` when [`gcode_plates`](ProjectReadOptions::gcode_plates) was asked for, and then
    /// possibly empty.
    ///
    /// Exactly one plate is the plate a print of this file runs; with several the file can't say
    /// which (`.claude/rules/job-plate-resolution.md`).
    pub gcode_plates: Option<Vec<u32>>,
    data: Cow<'b, [u8]>,
    slice_info: Option<Span>,
    beds: Option<BedTypes>,
    images: Vec<(u32, ImageKind, Span)>,
}

impl<'b> ProjectRead<'b> {
    /// Builds the result from what the read kept in `arena`.
    ///
    /// # Errors
    ///
    /// [`Error::ProtocolViolation`] for a `slice_info.config` that isn't UTF-8.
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
        let beds = options.bed_types.then(|| {
            resolve_bed_types(
                parts.model_settings.map(|span| &data[span]),
                parts.project_settings.map(|span| &data[span]),
            )
        });
        Ok(Self {
            gcode_plates: parts.gcode_plates,
            slice_info: parts.slice_info,
            beds,
            images: parts.images,
            data,
        })
    }

    /// A result for a read that asked for nothing.
    pub(crate) fn empty() -> Self {
        Self::default()
    }

    /// The same result with what it kept copied out of the buffer, for a caller that keeps it past the buffer's life.
    ///
    /// Copies every member the read kept, the bed-type configs included.
    #[must_use]
    pub fn into_owned(self) -> ProjectRead<'static> {
        ProjectRead {
            gcode_plates: self.gcode_plates,
            data: Cow::Owned(self.data.into_owned()),
            slice_info: self.slice_info,
            beds: self.beds,
            images: self.images,
        }
    }

    /// The text of `Metadata/slice_info.config`, or `None` when [`slice_info`](ProjectReadOptions::slice_info) wasn't asked for.
    ///
    /// What [`parse_slice_info`] and [`parse_sliced_for`] take.
    #[must_use]
    pub fn slice_info_text(&self) -> Option<&str> {
        let span = self.slice_info.clone()?;
        // Checked as UTF-8 when the result was built.
        core::str::from_utf8(&self.data[span]).ok()
    }

    /// Plate `plate`'s filaments, from `slice_info.config` ([`parse_slice_info`]).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when [`slice_info`](ProjectReadOptions::slice_info) wasn't
    /// asked for, or the file has no plate `plate`; [`Error::ProtocolViolation`] for markup
    /// [`parse_slice_info`] can't read.
    pub fn plate_filaments(&self, plate: u32) -> Result<PlateFilaments, Error> {
        parse_slice_info(self.slice_info_asked()?, plate)
    }

    /// The printer type id the file was sliced for, from `slice_info.config` ([`parse_sliced_for`]).
    ///
    /// Pass it to [`PrintJobConfig::sliced_for`](crate::mqtt::PrintJobConfig::sliced_for).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when [`slice_info`](ProjectReadOptions::slice_info) wasn't
    /// asked for, or the file lists no sliced plate; [`Error::ProtocolViolation`] when two
    /// plates name different ids.
    pub fn sliced_for(&self) -> Result<Option<String>, Error> {
        parse_sliced_for(self.slice_info_asked()?)
    }

    fn slice_info_asked(&self) -> Result<&str, Error> {
        self.slice_info_text().ok_or_else(|| {
            Error::InvalidArgument(
                "slice_info.config was not part of this read: ask for it with \
                 ProjectReadOptions::slice_info"
                    .into(),
            )
        })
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

    /// Every image kept, as `(plate, kind, bytes)`, in the order the file holds them.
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

/// Resolves each plate's bed type from the two config members, whichever of them the file had.
fn resolve_bed_types(model_settings: Option<&[u8]>, project_settings: Option<&[u8]>) -> BedTypes {
    let project =
        project_settings.and_then(
            |bytes| match serde_json::from_slice::<ProjectSettings>(bytes) {
                Ok(settings) => settings
                    .curr_bed_type
                    .as_deref()
                    .and_then(|name| BedType::from_slicer_name(name.trim())),
                Err(e) => {
                    log::debug!("project_settings.config has no readable curr_bed_type: {e}");
                    None
                }
            },
        );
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
        parts.project_settings =
            project.map(|p| parts.keep(&mut arena, "project", p.as_bytes()).unwrap());
        ProjectRead::from_parts(&options, parts, arena).unwrap()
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
    }
}
