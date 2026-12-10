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
    /// A file without it is [`Error::NotSliced`].
    #[must_use]
    pub fn slice_info(mut self) -> Self {
        self.slice_info = true;
        self
    }

    /// Wants what the file records of each plate's bed type ([`ProjectRead::bed_type`]).
    ///
    /// Reads `Metadata/model_settings.config` and `Metadata/project_settings.config`. A file
    /// lacking either is not an error: the plates it can't say anything about have no bed type.
    ///
    /// **Memory:** `model_settings.config` (about 16 KB) is kept whole in the buffer.
    /// `project_settings.config` (about 64 KB inflated) is never kept: its one key,
    /// `curr_bed_type`, is scanned out as it inflates, in a 32 KiB window borrowed from the end of
    /// the buffer (the caller's slice, or a `Vec` grown for the read) and released when the member
    /// ends. So the bed types cost a transient 32 KiB plus the 16 KB kept.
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

    /// What a print dialog needs: the G-code plates, `slice_info.config`, the bed types, and every plate's `plate_<N>_small.png`.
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
            .slice_info()
            .bed_types()
            .images(PlateSelection::All, ImageKinds::SMALL)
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
    /// What `Metadata/project_settings.config` says: `Some` once the member has passed, holding its `curr_bed_type` when it names a known one.
    ///
    /// The member itself is never kept (see [`BedScan`]).
    pub(crate) project_bed: Option<Option<BedType>>,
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

/// The key whose string value is the project's bed type, quotes included.
const BED_KEY: &[u8] = b"\"curr_bed_type\"";
/// The longest `curr_bed_type` value kept; the longest slicer spelling is under 30 bytes.
const BED_VALUE_MAX: usize = 64;

/// Where a [`BedScan`] is in `"curr_bed_type" : "<value>"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanState {
    /// Matching the key; this many of its bytes are in.
    Key(usize),
    /// The key is whole: waiting for the `:`.
    Colon,
    /// The colon is in: waiting for the value's opening quote.
    Quote,
    /// Collecting the value up to its closing quote.
    Value,
    /// The first match is settled; `true` when it left a usable value.
    Done(bool),
}

/// Finds the `curr_bed_type` string in `project_settings.config` as its bytes pass, keeping nothing else.
///
/// A byte-wise state machine, so chunk and window boundaries don't matter. The first match
/// wins. A value with an escape, or longer than 64 bytes, or one that isn't a string, is
/// unknown ([`bed_type`](Self::bed_type) is `None`); a key not followed by `:` was text inside
/// a string, and the scan goes on.
#[derive(Debug, Clone)]
pub(crate) struct BedScan {
    state: ScanState,
    value: [u8; BED_VALUE_MAX],
    len: usize,
}

impl BedScan {
    /// A scan that has seen nothing.
    pub(crate) fn new() -> Self {
        Self {
            state: ScanState::Key(0),
            value: [0; BED_VALUE_MAX],
            len: 0,
        }
    }

    /// Takes the next bytes of the member.
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if matches!(self.state, ScanState::Done(_)) {
                return;
            }
            self.step(byte);
        }
    }

    fn step(&mut self, byte: u8) {
        let blank = matches!(byte, b' ' | b'\t' | b'\r' | b'\n');
        self.state = match self.state {
            ScanState::Key(at) if byte == BED_KEY[at] => {
                if at + 1 == BED_KEY.len() {
                    ScanState::Colon
                } else {
                    ScanState::Key(at + 1)
                }
            }
            // The key's only other quote is its last byte, so a mismatch restarts at 1 on a quote, else 0.
            ScanState::Key(_) => ScanState::Key(usize::from(byte == b'"')),
            ScanState::Colon if blank => ScanState::Colon,
            ScanState::Colon if byte == b':' => ScanState::Quote,
            ScanState::Colon => ScanState::Key(usize::from(byte == b'"')),
            ScanState::Quote if blank => ScanState::Quote,
            ScanState::Quote if byte == b'"' => ScanState::Value,
            ScanState::Quote => ScanState::Done(false),
            ScanState::Value if byte == b'"' => ScanState::Done(true),
            ScanState::Value if byte == b'\\' || self.len == BED_VALUE_MAX => {
                ScanState::Done(false)
            }
            ScanState::Value => {
                self.value[self.len] = byte;
                self.len += 1;
                ScanState::Value
            }
            done @ ScanState::Done(_) => done,
        };
    }

    /// The project's bed type: the value of the first `curr_bed_type`, when it is a plain string [`BedType::from_slicer_name`] knows.
    pub(crate) fn bed_type(&self) -> Option<BedType> {
        if self.state != ScanState::Done(true) {
            return None;
        }
        let name = core::str::from_utf8(&self.value[..self.len]).ok()?;
        BedType::from_slicer_name(name.trim())
    }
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
                parts.project_bed.flatten(),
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
    /// Copies every member the read kept, `model_settings.config` included.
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
    /// asked for, or the file lists plates but not `plate`; [`Error::NotSliced`] when it lists
    /// no plate; [`Error::ProtocolViolation`] for markup [`parse_slice_info`] can't read.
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
    /// asked for; [`Error::NotSliced`] when the file lists no sliced plate;
    /// [`Error::ProtocolViolation`] when two plates name different ids.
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
        parts.project_bed = project.map(|p| {
            let mut scan = BedScan::new();
            scan.feed(p.as_bytes());
            scan.bed_type()
        });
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
        let mut scan = BedScan::new();
        for piece in text.chunks(chunk) {
            scan.feed(piece);
        }
        scan.bed_type()
    }

    #[test]
    fn test_bed_scan_finds_the_key_at_any_chunking() {
        let text = br#"{"a": "curr_bed_type", "curr_bed_type" :
            "Textured PEI Plate", "curr_bed_type": "Cool Plate"}"#;
        for chunk in [1, 2, 3, 7, 64, text.len()] {
            assert_eq!(
                scanned(text, chunk),
                Some(BedType::TexturedPeiPlate),
                "chunk {chunk}"
            );
        }
        // A key quote inside the partial match doesn't lose the real key.
        assert_eq!(
            scanned(br#"{"curr"curr_bed_type": "Cool Plate"}"#, 1),
            Some(BedType::CoolPlate)
        );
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
        // Over 64 bytes is unknown, and the first match wins over a later good one.
        let long = format!(
            r#"{{"curr_bed_type": "{}", "curr_bed_type": "Cool Plate"}}"#,
            "x".repeat(65)
        );
        assert_eq!(scanned(long.as_bytes(), 5), None);
        let first = br#"{"curr_bed_type": "Nope", "curr_bed_type": "Cool Plate"}"#;
        assert_eq!(scanned(first, 5), None);
    }

    #[test]
    fn test_group_digits() {
        for (n, want) in [(0, "0"), (233, "233"), (1000, "1 000"), (36_864, "36 864")] {
            assert_eq!(group_digits(n), want);
        }
        assert_eq!(group_digits(1_234_567), "1 234 567");
    }
}
