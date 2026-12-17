//! # Reading members of a `.3mf` as it downloads
//!
//! A printer without the file tunnel (P1 and A1) can't serve one archive member, and FTPS has no
//! `REST`, so the only way to a member near the end of the file, such as `slice_info.config`, is
//! to read the file from the front. The slicers write those members after the G-code, in a file
//! that can be tens of MB, so [`ProjectStream`] takes the download chunk by chunk and never holds
//! the file: it parses ZIP **local** file headers as they pass (the central directory sits after
//! the members and isn't needed), skips every member's data except the ones a
//! [`ProjectReadOptions`] asks for, and keeps those (a stored member copied, a deflated one
//! inflated with `miniz_oxide`'s non-wrapping core) one after another into an [`Arena`]: a slice
//! the caller owns, or a `Vec` that grows to what the members need.
//!
//! **`project_settings.config` and `plate_<N>.json` are not kept.** The first is about 64 KB
//! inflated and only a few of its keys are wanted, so each is inflated in `miniz_oxide`'s wrapping mode
//! (no `TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF`; the output slice is a power of two,
//! `TINFL_LZ_DICT_SIZE` = 32 KiB, which `decompress` wraps `out_pos` within, `inflate/core.rs`)
//! in a window the [`Arena`] lends from its end, and each inflated byte goes straight to a
//! [`KeyScan`] and the running CRC-32. The window is released when the member ends, so the
//! members after it reuse the space. Its size and CRC-32 are checked like a kept member's.
//!
//! One pass serves every part of a read: the plates that hold G-code (from the names of the
//! `Metadata/plate_<N>.gcode.md5` entries as they pass), `slice_info.config`, the two bed-type
//! members, `filament_sequence.json`, and plate images. The stream is [`Flow::Done`] once every wanted part is
//! **settled**: captured, or known absent. The slicers write the front of the file in a fixed
//! order (`[Content_Types].xml`, the images, `plate_<N>.json`, then the model or G-code), so
//! the parts in the front are known absent early:
//!
//! - **Images** at the first entry that is neither in `Metadata/` nor the leading
//!   `[Content_Types].xml` (`3D/3dmodel.model`, in an unsliced project), at the first plate
//!   G-code, or at the central directory. An image-only read of a project with no G-code stops
//!   before its meshes, which can be tens of MB.
//! - **The G-code list** at the first `Metadata/plate_<N>.gcode`, at the first member the
//!   slicers write only after the G-code (`Metadata/model_settings.config` in every file), or at
//!   the central directory. A file with no G-code settles it only past its meshes, which come
//!   first. The two early ends hold only while every non-empty entry carries the
//!   slicers' data-descriptor flag: a file another tool rewrote (bambuddy's `merge_plate_3mfs` appends
//!   other plates' G-code at the end) settles the list at the central directory, and its front
//!   answers nothing.
//!
//! Every other part, `filament_sequence.json` included, is known absent only at the central
//! directory: no early end is claimed for it.
//!
//! Peak memory is the caller's chunk, the parser's fixed state (a header, a bounded entry name,
//! 64 bytes of extra field, a 28-byte scan window and a descriptor), the inflater, and the
//! arena. An entry whose name is longer than [`NAME_KEEP`] is skipped: nothing wanted has a name
//! that long.
//!
//! **Skipping a member.** Both slicers set general-purpose flag bit 3 on every entry
//! (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]), so a local header carries
//! no sizes and a member's length can't be read off it. The stream finds the end the way
//! `walk_front` does for a deflated entry: the data descriptor after it states a compressed size
//! equal to the bytes passed, and a ZIP header follows. Here that is a sliding scan over a
//! 28-byte window, for stored and deflated entries alike, so no PNG chunk walk and no inflating
//! of a skipped member. An entry without bit 3 is skipped by the size in its header, which is
//! read from the Zip64 extra field when the 32-bit field is `0xFFFFFFFF`.
//!
//! **Zip64 limits:** the Zip64 extra field is found only within the first 64 bytes of a header's
//! extra data.

#[cfg(not(feature = "std"))]
use alloc::boxed::Box;
#[cfg(not(feature = "std"))]
use alloc::format;

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

use super::super::arena::INFLATE_WINDOW;
use super::super::read::group_digits;
use super::{
    FILAMENT_SEQUENCE_MAX_BYTES, FILAMENT_SEQUENCE_MEMBER, MODEL_SETTINGS_MAX_BYTES,
    MODEL_SETTINGS_MEMBER, PROJECT_IMAGE_MAX_BYTES, PROJECT_SETTINGS_MAX_BYTES,
    PROJECT_SETTINGS_MEMBER, SLICE_INFO_MAX_BYTES, SLICE_INFO_MEMBER, ZIP_EOCD_SIG,
    member_violation, no_slice_info,
};
use crate::error::Error;
use crate::ftps::project::{
    Arena, ImageKind, KeyScan, OutputFull, PLATE_GCODE_MD5_SUFFIX, PLATE_GCODE_SUFFIX,
    PLATE_JSON_KEYS, PLATE_JSON_SUFFIX, PROJECT_KEYS, PlateFront, PlateSelection, ProjectParts,
    ProjectReadOptions, ProjectSettings, ZIP_CENTRAL_HEADER_SIG, ZIP_DESCRIPTOR_SIG,
    ZIP_FLAG_DATA_DESCRIPTOR, ZIP_FLAG_ENCRYPTED, ZIP_LOCAL_HEADER_LEN, ZIP_LOCAL_HEADER_SIG,
    ZIP_METHOD_DEFLATE, ZIP_METHOD_STORED, ZIP64_EXTRA_ID, ZIP64_SIZE_MARKER, crc32, crc32_extend,
    find_extra, le_u16, le_u32, le_u64, plate_of, push_plate, slicer_written, violation,
    written_after_gcode,
};

/// How much of a local header's extra field is kept, to find the Zip64 record in.
const EXTRA_KEEP: usize = 64;
/// How much of an entry's name is kept to classify it; the longest wanted name is about 32 bytes.
const NAME_KEEP: usize = 64;
/// Longest data descriptor: signature, CRC-32, and two 8-byte Zip64 sizes.
const DESCRIPTOR_MAX: usize = 24;
/// Bytes a scan holds back so a descriptor and the header after it are seen whole.
///
/// The longest descriptor with its signature (24) plus the next header's signature (4), less the
/// one byte a candidate needs to exist.
const SCAN_HOLD: usize = DESCRIPTOR_MAX + 4;
/// The directory the slicers keep a front section's members in.
const METADATA_PREFIX: &[u8] = b"Metadata/";
/// The member the slicers write first.
const CONTENT_TYPES_NAME: &[u8] = b"[Content_Types].xml";

/// The most each kind of kept member may inflate to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MemberCaps {
    pub(crate) slice_info: usize,
    pub(crate) model_settings: usize,
    pub(crate) project_settings: usize,
    pub(crate) image: usize,
    pub(crate) filament_sequence: usize,
}

impl Default for MemberCaps {
    fn default() -> Self {
        Self {
            slice_info: SLICE_INFO_MAX_BYTES,
            model_settings: MODEL_SETTINGS_MAX_BYTES,
            project_settings: PROJECT_SETTINGS_MAX_BYTES,
            image: PROJECT_IMAGE_MAX_BYTES,
            filament_sequence: FILAMENT_SEQUENCE_MAX_BYTES,
        }
    }
}

/// What a chunk did to the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// A wanted part isn't settled; feed the next chunk.
    More,
    /// Every wanted part is settled; the rest of the file isn't needed.
    Done,
}

/// A part the read keeps while it passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    SliceInfo,
    ModelSettings,
    ProjectSettings,
    /// `Metadata/filament_sequence.json`, kept whole.
    FilamentSequence,
    /// `Metadata/plate_<N>.json`, scanned like `project_settings.config`.
    PlateJson(u32),
    Image(ImageKind, u32),
}

/// Parts of the local header being read, and the member it describes.
#[derive(Default)]
struct Entry {
    flags: u16,
    method: u16,
    crc: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    descriptor: bool,
    zip64: bool,
    /// The part this entry is, when the read keeps it.
    slot: Option<Slot>,
    name_len: usize,
    extra_len: usize,
}

/// Where the parser is in the archive.
#[derive(Clone, Copy)]
enum State {
    /// Collecting the fixed 30 bytes of a local header; `have` are in.
    Fixed { have: usize },
    /// Reading the name into the name buffer.
    Name { left: usize, at: usize },
    /// Reading the extra field.
    Extra { left: usize },
    /// Skipping data whose length the header gave.
    Skip { left: u64 },
    /// Copying a stored kept member whose length the header gave.
    Stored { left: u64 },
    /// Looking for the data descriptor that ends an entry with bit 3 set.
    Scan,
    /// Inflating a kept member.
    Inflate,
    /// Reading the data descriptor after an inflated kept member.
    Descriptor { have: usize },
    /// Every wanted part is settled.
    Done,
    /// The central directory came: no part that hasn't been seen is in the archive.
    Absent,
}

/// The scan's held-back bytes and how much data came before them.
struct Scan {
    held: [u8; SCAN_HOLD],
    held_len: usize,
    before: u64,
}

/// Reads the members a [`ProjectReadOptions`] asks for out of a `.3mf` fed to it in chunks, keeping only those.
///
/// Feed every chunk to [`feed`](Self::feed) (or [`sink`](Self::sink) for a download's callback)
/// until it says [`Flow::Done`]; if the transfer ends first, call [`finish`](Self::finish) for
/// the verdict.
pub(crate) struct ProjectStream<A> {
    options: ProjectReadOptions,
    caps: MemberCaps,
    arena: A,
    /// The most the member being kept may inflate to, by its kind.
    member_cap: usize,
    /// How much of the member being kept is written, counted from where it starts (`parts.used`).
    out_pos: usize,
    /// The CRC-32 of the member's bytes so far, for a member that is scanned instead of kept.
    out_crc: u32,
    /// Where the next inflated byte lands in the scanned member's wrapping window.
    win_pos: usize,
    /// Takes the wanted keys out of the member being scanned.
    key_scan: KeyScan,
    state: State,
    hdr: [u8; ZIP_LOCAL_HEADER_LEN],
    name: [u8; NAME_KEEP],
    extra: [u8; EXTRA_KEEP],
    extra_kept: usize,
    entry: Entry,
    inflater: Option<Box<DecompressorOxide>>,
    in_total: u64,
    scan: Scan,
    desc: [u8; DESCRIPTOR_MAX],
    /// Whether the first `Metadata/plate_<N>.gcode` has started in slicer order: the G-code list is complete, and the front's answers count.
    front_ended: bool,
    /// Whether the G-code list is complete: the front has ended, or a member the slicers write only after the G-code came first.
    gcode_listed: bool,
    /// Whether every entry so far carries the slicers' data-descriptor flag, so their member order holds.
    slicer_order: bool,
    /// Whether the images are settled: the front section's images are all behind us.
    images_settled: bool,
    /// Whether the next entry is the archive's first.
    first_entry: bool,
    parts: ProjectParts,
}

impl<'b, A: Arena<'b>> ProjectStream<A> {
    /// A stream that keeps what `options` asks for in `arena`, each kind of member up to its default cap.
    pub(crate) fn new(options: &ProjectReadOptions, arena: A) -> Self {
        Self::with_caps(options, MemberCaps::default(), arena)
    }

    /// A stream with its own member caps.
    pub(crate) fn with_caps(options: &ProjectReadOptions, caps: MemberCaps, arena: A) -> Self {
        let mut stream = Self {
            options: options.clone(),
            caps,
            arena,
            member_cap: 0,
            out_pos: 0,
            out_crc: 0,
            win_pos: 0,
            key_scan: KeyScan::new(&[]),
            state: State::Fixed { have: 0 },
            hdr: [0; ZIP_LOCAL_HEADER_LEN],
            name: [0; NAME_KEEP],
            extra: [0; EXTRA_KEEP],
            extra_kept: 0,
            entry: Entry::default(),
            inflater: None,
            in_total: 0,
            scan: Scan {
                held: [0; SCAN_HOLD],
                held_len: 0,
                before: 0,
            },
            desc: [0; DESCRIPTOR_MAX],
            front_ended: false,
            gcode_listed: false,
            slicer_order: true,
            images_settled: false,
            first_entry: true,
            parts: ProjectParts::new(options),
        };
        if stream.settled() {
            stream.state = State::Done;
        }
        stream
    }

    /// Whether every wanted part is settled.
    pub(crate) fn is_complete(&self) -> bool {
        matches!(self.state, State::Done)
    }

    /// Ends the stream after a transfer that ran to its end or was stopped, giving what it kept and the arena it kept it in.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidArgument`] when the archive reached its central directory without a
    ///   `slice_info.config` the read asked for.
    /// - [`Error::InvalidProjectFile`] when the bytes stopped inside an entry, or before the
    ///   central directory.
    pub(crate) fn finish(self) -> Result<(ProjectParts, A), Error> {
        match self.state {
            State::Done => Ok((self.parts, self.arena)),
            State::Absent if self.needs_slice_info() && self.parts.slice_info.is_none() => {
                Err(no_slice_info())
            }
            State::Absent => Ok((self.parts, self.arena)),
            _ => Err(violation(
                "the .3mf ended before its central directory: truncated or not a ZIP archive",
            )),
        }
    }

    /// [`feed`](Self::feed) as a download sink: [`Flow::Done`] becomes an error that stops the transfer.
    ///
    /// The caller tells that error from a failure with [`is_complete`](Self::is_complete).
    pub(crate) fn sink(&mut self, chunk: &[u8]) -> Result<(), Error> {
        match self.feed(chunk)? {
            Flow::More => Ok(()),
            Flow::Done => Err(Error::InvalidArgument(
                "project read: stop the transfer".into(),
            )),
        }
    }

    /// Whether the read needs `slice_info.config`: asked for itself, or for a part the front didn't answer.
    ///
    /// The front answers only once it has ended at the first plate G-code: `project_settings.config`,
    /// every `plate_<N>.json` and the G-code list come before it, and a file with no G-code is
    /// unsliced however its project reads.
    fn needs_slice_info(&self) -> bool {
        let options = &self.options;
        let front = |answered: bool| self.front_ended && answered;
        options.slice_info
            || (options.sliced_for && !front(self.parts.front_sliced_for().is_some()))
            || (options.plate_filaments && !front(self.parts.front_filaments(options).is_some()))
    }

    /// Whether the bed types are settled: from the single plate's own record, or the two config members.
    fn beds_settled(&self) -> bool {
        let parts = &self.parts;
        (self.front_ended && parts.front_bed().is_some())
            || (parts.model_settings.is_some() && parts.project.is_some())
    }

    /// Whether every part the read asked for is captured, or known absent so far.
    fn settled(&self) -> bool {
        let options = &self.options;
        let parts = &self.parts;
        // The front's answers count only once the front has ended: before the first plate
        // G-code a second plate may still be listed.
        let slice_info_wanted = options.slice_info || options.sliced_for || options.plate_filaments;
        let slice_info_settled =
            !slice_info_wanted || parts.slice_info.is_some() || !self.needs_slice_info();
        (!options.gcode_plates || self.gcode_listed)
            && slice_info_settled
            && (!options.bed_types || self.beds_settled())
            // Not in the front: known absent only at the central directory.
            && (!options.filament_sequence || parts.filament_sequence.is_some())
            && options.images.as_ref().is_none_or(|(plates, kinds)| {
                self.images_settled
                    || match plates {
                        PlateSelection::All => false,
                        PlateSelection::Only(only) => only.iter().all(|&plate| {
                            kinds.iter().all(|kind| parts.image(plate, kind).is_some())
                        }),
                    }
            })
    }

    /// Takes the next bytes of the file.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidProjectFile`] for an archive this reader can't follow or a kept member
    /// that fails its size or CRC-32 or is over its own cap, and [`Error::InvalidArgument`] when a
    /// kept member doesn't fit what is left of the arena.
    pub(crate) fn feed(&mut self, mut data: &[u8]) -> Result<Flow, Error> {
        loop {
            self.settle()?;
            if data.is_empty() || matches!(self.state, State::Done | State::Absent) {
                break;
            }
            match self.state {
                State::Fixed { have } => {
                    let take = (ZIP_LOCAL_HEADER_LEN - have).min(data.len());
                    self.hdr[have..have + take].copy_from_slice(&data[..take]);
                    data = &data[take..];
                    let have = have + take;
                    self.state = State::Fixed { have };
                    if have >= 4 {
                        self.check_signature()?;
                    }
                }
                State::Name { left, at } => {
                    let take = left.min(data.len());
                    let keep = take.min(NAME_KEEP.saturating_sub(at));
                    if keep > 0 {
                        self.name[at..at + keep].copy_from_slice(&data[..keep]);
                    }
                    data = &data[take..];
                    self.state = State::Name {
                        left: left - take,
                        at: at + take,
                    };
                }
                State::Extra { left } => {
                    let take = left.min(data.len());
                    let keep = take.min(EXTRA_KEEP - self.extra_kept);
                    self.extra[self.extra_kept..self.extra_kept + keep]
                        .copy_from_slice(&data[..keep]);
                    self.extra_kept += keep;
                    data = &data[take..];
                    self.state = State::Extra { left: left - take };
                }
                State::Skip { left } => {
                    let take = usize::try_from(left).map_or(data.len(), |l| l.min(data.len()));
                    data = &data[take..];
                    self.state = State::Skip {
                        left: left - take as u64,
                    };
                }
                State::Stored { left } => {
                    let take = usize::try_from(left).map_or(data.len(), |l| l.min(data.len()));
                    self.append_output(&data[..take])?;
                    data = &data[take..];
                    self.state = State::Stored {
                        left: left - take as u64,
                    };
                }
                State::Scan => data = self.scan(data)?,
                State::Inflate => {
                    let (used, done) = self.inflate(data)?;
                    data = &data[used..];
                    if done {
                        self.inflate_done()?;
                    }
                }
                State::Descriptor { have } => {
                    // Take only the descriptor itself: the next entry's header follows it.
                    let want = self.descriptor_len(have).unwrap_or(4);
                    let take = want.saturating_sub(have).min(data.len());
                    self.desc[have..have + take].copy_from_slice(&data[..take]);
                    data = &data[take..];
                    self.state = State::Descriptor { have: have + take };
                    self.check_descriptor()?;
                }
                State::Done | State::Absent => break,
            }
        }
        Ok(if self.is_complete() {
            Flow::Done
        } else {
            Flow::More
        })
    }

    /// Takes the transitions that consume no bytes: a header that is whole, an empty name or extra field, an entry that is over.
    fn settle(&mut self) -> Result<(), Error> {
        loop {
            match self.state {
                State::Fixed { have } if have == ZIP_LOCAL_HEADER_LEN => self.parse_fixed(),
                State::Name { left: 0, .. } => {
                    self.classify();
                    if self.is_complete() {
                        return Ok(());
                    }
                    self.state = State::Extra {
                        left: self.entry.extra_len,
                    };
                }
                State::Extra { left: 0 } => self.begin_entry()?,
                State::Skip { left: 0 } => self.state = State::Fixed { have: 0 },
                State::Stored { left: 0 } => self.stored_done()?,
                _ => return Ok(()),
            }
        }
    }

    /// Checks the four bytes that open an entry: a local header, or the end of the entries.
    fn check_signature(&mut self) -> Result<(), Error> {
        let sig = &self.hdr[..4];
        if sig == ZIP_LOCAL_HEADER_SIG {
            Ok(())
        } else if sig == ZIP_CENTRAL_HEADER_SIG || sig == ZIP_EOCD_SIG {
            self.state = State::Absent;
            Ok(())
        } else {
            Err(violation(
                "no ZIP local header where an entry is due: not a .3mf archive",
            ))
        }
    }

    /// Reads the fixed part of a local header.
    fn parse_fixed(&mut self) {
        let h = &self.hdr;
        let flags = le_u16(h, 6);
        let name_len = usize::from(le_u16(h, 26));
        self.entry = Entry {
            flags,
            method: le_u16(h, 8),
            crc: le_u32(h, 14),
            compressed_size: u64::from(le_u32(h, 18)),
            uncompressed_size: u64::from(le_u32(h, 22)),
            descriptor: flags & ZIP_FLAG_DATA_DESCRIPTOR != 0,
            zip64: false,
            slot: None,
            name_len,
            extra_len: usize::from(le_u16(h, 28)),
        };
        self.extra_kept = 0;
        self.state = State::Name {
            left: name_len,
            at: 0,
        };
    }

    /// The name is whole: note what it settles, and decide whether the read keeps the entry.
    ///
    /// The G-code list is the `.gcode.md5` names before the first `.gcode` (both slicers write
    /// them in one loop before any G-code, `_save_model_to_file`), as `walk_gcode_plates` reads
    /// it. The first `.gcode` completes the list, ends the front and settles the images too. A
    /// member the slicers write only after the G-code ([`written_after_gcode`]) completes the list
    /// with no G-code, but doesn't end the front: a file with no G-code is unsliced however its
    /// front reads. Both rely on the slicers' order, so once a non-empty entry lacks their
    /// data-descriptor flag, the list is every checksum and G-code name up to the central directory, and the
    /// front never ends. The images are also settled by the first entry outside the front
    /// section: neither in `Metadata/` nor the leading `[Content_Types].xml`, as `walk_front`
    /// ends it.
    fn classify(&mut self) {
        self.entry.slot = None;
        let first = core::mem::replace(&mut self.first_entry, false);
        let name_buf = self.name;
        let seen = &name_buf[..self.entry.name_len.min(NAME_KEEP)];
        if !self.images_settled {
            let in_front = seen.starts_with(METADATA_PREFIX)
                || (first
                    && self.entry.name_len == CONTENT_TYPES_NAME.len()
                    && seen == CONTENT_TYPES_NAME);
            if !in_front {
                self.images_settled = true;
                if self.settled() {
                    self.state = State::Done;
                    return;
                }
            }
        }
        self.slicer_order &= slicer_written(self.entry.flags, self.entry.compressed_size);
        let whole = self.entry.name_len <= NAME_KEEP;
        if !self.gcode_listed {
            let named = |suffix| if whole { plate_of(seen, suffix) } else { None };
            let gcode = named(PLATE_GCODE_SUFFIX);
            if self.slicer_order && (gcode.is_some() || written_after_gcode(seen)) {
                self.gcode_listed = true;
                if gcode.is_some() {
                    self.front_ended = true;
                    self.images_settled = true;
                }
                if self.settled() {
                    self.state = State::Done;
                    return;
                }
            } else if let Some(plate) = named(PLATE_GCODE_MD5_SUFFIX).or(gcode) {
                if let Some(plates) = self.parts.gcode_plates.as_mut() {
                    push_plate(plates, plate);
                }
            }
        }
        if !whole {
            return;
        }
        self.entry.slot = self.slot_for(seen);
    }

    /// The part a member named `name` is, when the read wants it and hasn't got it.
    fn slot_for(&self, name: &[u8]) -> Option<Slot> {
        let options = &self.options;
        let parts = &self.parts;
        let is = |member: &str| name.eq_ignore_ascii_case(member.as_bytes());
        // Past the front, a member is wanted only for what the front left unanswered.
        if parts.slice_info.is_none() && is(SLICE_INFO_MEMBER) && self.needs_slice_info() {
            return Some(Slot::SliceInfo);
        }
        if options.bed_types && parts.model_settings.is_none() && is(MODEL_SETTINGS_MEMBER) {
            return Some(Slot::ModelSettings);
        }
        if options.filament_sequence
            && parts.filament_sequence.is_none()
            && is(FILAMENT_SEQUENCE_MEMBER)
        {
            return Some(Slot::FilamentSequence);
        }
        let fronts = options.bed_types || options.sliced_for || options.plate_filaments;
        if fronts && parts.project.is_none() && is(PROJECT_SETTINGS_MEMBER) {
            return Some(Slot::ProjectSettings);
        }
        if (options.bed_types || options.plate_filaments) && !self.front_ended {
            if let Some(plate) = plate_of(name, PLATE_JSON_SUFFIX) {
                if parts.plate_fronts.iter().all(|(p, _)| *p != plate) {
                    return Some(Slot::PlateJson(plate));
                }
            }
        }
        let (plates, kinds) = options.images.as_ref()?;
        let (kind, plate) = ImageKind::of(name)?;
        (kinds.contains(kind) && plates.includes(plate) && parts.image(plate, kind).is_none())
            .then_some(Slot::Image(kind, plate))
    }

    /// The most the kept member may inflate to.
    fn cap_of(&self, slot: Slot) -> usize {
        match slot {
            Slot::SliceInfo => self.caps.slice_info,
            Slot::ModelSettings => self.caps.model_settings,
            Slot::ProjectSettings | Slot::PlateJson(_) => self.caps.project_settings,
            Slot::Image(..) => self.caps.image,
            Slot::FilamentSequence => self.caps.filament_sequence,
        }
    }

    /// The name of the entry being read, for an error message.
    fn member(&self) -> &str {
        core::str::from_utf8(&self.name[..self.entry.name_len.min(NAME_KEEP)])
            .unwrap_or("a member of the .3mf")
    }

    /// The header is whole: decide what to do with the entry's data.
    fn begin_entry(&mut self) -> Result<(), Error> {
        let entry = &mut self.entry;
        let zip64_field = find_extra(&self.extra[..self.extra_kept], ZIP64_EXTRA_ID);
        entry.zip64 = zip64_field.is_some();
        // The Zip64 record holds only the sizes whose 32-bit field is the marker, uncompressed
        // first. An entry with a data descriptor leaves them in the descriptor.
        let mut at = 0;
        let marker = u64::from(ZIP64_SIZE_MARKER);
        let (mut uncompressed, mut compressed) = (entry.uncompressed_size, entry.compressed_size);
        for (size, is_marker) in [
            (&mut uncompressed, entry.uncompressed_size == marker),
            (&mut compressed, entry.compressed_size == marker),
        ] {
            if is_marker {
                match zip64_field.and_then(|z| z.get(at..at + 8)) {
                    Some(field) => *size = le_u64(field, 0),
                    None if entry.descriptor => {}
                    None => {
                        return Err(violation("Zip64 size marker without a Zip64 extra field"));
                    }
                }
                at += 8;
            }
        }
        entry.uncompressed_size = uncompressed;
        entry.compressed_size = compressed;
        let Some(slot) = entry.slot else {
            self.state = if entry.descriptor {
                self.scan.held_len = 0;
                self.scan.before = 0;
                State::Scan
            } else {
                State::Skip {
                    left: entry.compressed_size,
                }
            };
            return Ok(());
        };
        if entry.flags & ZIP_FLAG_ENCRYPTED != 0 {
            return Err(member_violation(self.member(), "is encrypted"));
        }
        self.member_cap = self.cap_of(slot);
        self.out_pos = 0;
        self.out_crc = 0;
        self.win_pos = 0;
        self.key_scan = KeyScan::new(match slot {
            Slot::ProjectSettings => PROJECT_KEYS,
            Slot::PlateJson(_) => PLATE_JSON_KEYS,
            _ => &[],
        });
        self.in_total = 0;
        self.inflater = None;
        let scanned = self.scanned();
        if !self.entry.descriptor {
            let size = self.entry.uncompressed_size;
            if usize::try_from(size).map_or(true, |s| s > self.out_capacity()) {
                return Err(self.too_large(Some(size)));
            }
            if !scanned {
                let end = self.parts.used + size as usize;
                // Within `out_capacity`, so the arena has the room.
                self.arena
                    .ensure(end, end)
                    .map_err(|OutputFull| self.too_large(Some(size)))?;
            }
        }
        if scanned && self.entry.method == ZIP_METHOD_DEFLATE {
            let used = self.parts.used;
            self.arena.lend_window(used).map_err(|OutputFull| {
                let total = self.arena.limit();
                Error::InvalidArgument(
                    format!(
                        "{} needs a {} KiB inflate window to be scanned, \
                         but only {} of the {}-byte buffer are left",
                        self.member(),
                        INFLATE_WINDOW / 1024,
                        group_digits(total.saturating_sub(used) as u64),
                        group_digits(total as u64),
                    )
                    .into(),
                )
            })?;
        }
        let entry = &self.entry;
        match entry.method {
            ZIP_METHOD_DEFLATE => self.state = State::Inflate,
            ZIP_METHOD_STORED if !entry.descriptor => {
                if entry.compressed_size != entry.uncompressed_size {
                    return Err(member_violation(
                        self.member(),
                        "is stored with two different sizes",
                    ));
                }
                self.state = State::Stored {
                    left: entry.compressed_size,
                };
            }
            ZIP_METHOD_STORED => {
                self.scan.held_len = 0;
                self.scan.before = 0;
                self.state = State::Scan;
            }
            _ => {
                return Err(member_violation(
                    self.member(),
                    "uses a compression method other than stored or deflate",
                ));
            }
        }
        Ok(())
    }

    /// Whether the member being read is scanned as it passes rather than kept.
    fn scanned(&self) -> bool {
        matches!(
            self.entry.slot,
            Some(Slot::ProjectSettings | Slot::PlateJson(_))
        )
    }

    /// The CRC-32 of the member's bytes: the running one for a scanned member, else computed over its output.
    fn member_crc(&mut self) -> u32 {
        if self.scanned() {
            return self.out_crc;
        }
        let pos = self.out_pos;
        crc32(&self.out_bytes()[..pos])
    }

    /// The error for the member being read not fitting its cap or what is left of the arena, with its size when known.
    fn too_large(&self, size: Option<u64>) -> Error {
        let total = self.arena.limit();
        // A scanned member takes none of the room.
        let room = if self.scanned() {
            usize::MAX
        } else {
            total.saturating_sub(self.parts.used)
        };
        too_large(
            self.member(),
            self.entry.method == ZIP_METHOD_STORED,
            size,
            Room {
                left: room,
                total,
                cap: self.member_cap,
            },
        )
    }

    /// Writes stored kept-member bytes to the output, or scans them for a member that isn't kept.
    fn append_output(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.is_empty() {
            return Ok(());
        }
        if self.scanned() {
            self.key_scan.feed(bytes);
            self.out_crc = crc32_extend(self.out_crc, bytes);
            self.out_pos += bytes.len();
            if self.out_pos > self.member_cap {
                return Err(self.too_large(self.known_size()));
            }
            return Ok(());
        }
        let end = self.out_pos + bytes.len();
        self.room(end)
            .map_err(|OutputFull| self.too_large(self.known_size()))?;
        let pos = self.out_pos;
        self.out_bytes()[pos..end].copy_from_slice(bytes);
        self.out_pos = end;
        Ok(())
    }

    /// The most the member being kept can hold: its cap, or what is left of the arena.
    fn out_capacity(&self) -> usize {
        if self.scanned() {
            return self.member_cap;
        }
        self.member_cap
            .min(self.arena.limit().saturating_sub(self.parts.used))
    }

    /// Makes the member's output at least `end` bytes long, or says it can't be.
    fn room(&mut self, end: usize) -> Result<(), OutputFull> {
        if end > self.member_cap {
            return Err(OutputFull);
        }
        let start = self.parts.used;
        self.arena.ensure(start + end, start + self.member_cap)
    }

    /// The member being kept's output: the arena after the members kept so far, up to its cap.
    ///
    /// The inflater uses it as its own history, so the member stays contiguous.
    fn out_bytes(&mut self) -> &mut [u8] {
        let (start, cap) = (self.parts.used, self.member_cap);
        let bytes = &mut self.arena.bytes_mut()[start..];
        let len = bytes.len().min(cap);
        &mut bytes[..len]
    }

    /// The member's inflated size when its header gave one.
    fn known_size(&self) -> Option<u64> {
        (!self.entry.descriptor).then_some(self.entry.uncompressed_size)
    }

    /// The kept member is complete and checked: file it, and go on to the next entry unless every wanted part is settled.
    fn member_done(&mut self) {
        // A scanned member leaves nothing in the arena.
        let kept = if self.scanned() { 0 } else { self.out_pos };
        let span = self.parts.used..self.parts.used + kept;
        self.parts.used = span.end;
        self.out_pos = 0;
        match self.entry.slot.take() {
            Some(Slot::SliceInfo) => self.parts.slice_info = Some(span),
            Some(Slot::ModelSettings) => self.parts.model_settings = Some(span),
            Some(Slot::FilamentSequence) => self.parts.filament_sequence = Some(span),
            Some(Slot::ProjectSettings) => {
                self.parts.project = Some(ProjectSettings::from_scan(&self.key_scan));
                self.arena.return_window(self.parts.used);
            }
            Some(Slot::PlateJson(plate)) => {
                let front = PlateFront::from_scan(&self.key_scan);
                self.parts.plate_fronts.push((plate, front));
                self.arena.return_window(self.parts.used);
            }
            Some(Slot::Image(kind, plate)) => self.parts.images.push((plate, kind, span)),
            None => {}
        }
        self.state = if self.settled() {
            State::Done
        } else {
            State::Fixed { have: 0 }
        };
    }

    /// Checks a stored kept member of known size once all of it has passed.
    fn stored_done(&mut self) -> Result<(), Error> {
        if self.member_crc() != self.entry.crc {
            return Err(member_violation(self.member(), "fails its CRC-32"));
        }
        self.member_done();
        Ok(())
    }

    /// Inflates `data`, returning how much of it the deflate stream used and whether the stream ended.
    fn inflate(&mut self, data: &[u8]) -> Result<(usize, bool), Error> {
        if self.scanned() {
            return self.inflate_scanned(data);
        }
        const FLAGS: u32 = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF
            | inflate_flags::TINFL_FLAG_HAS_MORE_INPUT;
        let mut inflater = self.inflater.take().unwrap_or_default();
        let mut used_total = 0;
        loop {
            let out_pos = self.out_pos;
            let (status, used, wrote) = decompress(
                &mut inflater,
                &data[used_total..],
                self.out_bytes(),
                out_pos,
                FLAGS,
            );
            used_total += used;
            self.in_total += used as u64;
            self.out_pos += wrote;
            match status {
                TINFLStatus::Done => return Ok((used_total, true)),
                TINFLStatus::NeedsMoreInput => {
                    self.inflater = Some(inflater);
                    return Ok((used_total, false));
                }
                // The output is full. `miniz_oxide` also says this when the stream merely
                // needs more input and the output happens to be full, as it is when the member
                // exactly fits: with no input left that case waits for the next chunk, and
                // anything still pending shows as unconsumed input then.
                TINFLStatus::HasMoreOutput => {
                    if self.room(self.out_pos + 1).is_err() {
                        if used_total == data.len() {
                            self.inflater = Some(inflater);
                            return Ok((used_total, false));
                        }
                        return Err(self.too_large(self.known_size()));
                    }
                }
                _ => return Err(member_violation(self.member(), "fails to inflate")),
            }
        }
    }

    /// Inflates `data` of a scanned member through the arena's wrapping window, feeding each byte to the scan.
    ///
    /// `decompress` without `TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF` takes the window as a
    /// power-of-two ring (`INFLATE_WINDOW`) and writes `out[out_pos..out_pos + wrote]`; it stops
    /// with `HasMoreOutput` when `out_pos` reaches the end, and the caller wraps `out_pos` to 0.
    fn inflate_scanned(&mut self, data: &[u8]) -> Result<(usize, bool), Error> {
        const FLAGS: u32 = inflate_flags::TINFL_FLAG_HAS_MORE_INPUT;
        let mut inflater = self.inflater.take().unwrap_or_default();
        let mut used_total = 0;
        loop {
            let pos = self.win_pos;
            let window = self.arena.window(self.parts.used);
            let (status, used, wrote) =
                decompress(&mut inflater, &data[used_total..], window, pos, FLAGS);
            let fresh = &window[pos..pos + wrote];
            self.key_scan.feed(fresh);
            self.out_crc = crc32_extend(self.out_crc, fresh);
            used_total += used;
            self.in_total += used as u64;
            self.out_pos += wrote;
            self.win_pos = (pos + wrote) & (INFLATE_WINDOW - 1);
            if self.out_pos > self.member_cap {
                return Err(self.too_large(self.known_size()));
            }
            match status {
                TINFLStatus::Done => return Ok((used_total, true)),
                TINFLStatus::NeedsMoreInput => {
                    self.inflater = Some(inflater);
                    return Ok((used_total, false));
                }
                // The window filled and wrapped; as above, a full output with no input left
                // waits for the next chunk.
                TINFLStatus::HasMoreOutput => {
                    if used == 0 && wrote == 0 && used_total == data.len() {
                        self.inflater = Some(inflater);
                        return Ok((used_total, false));
                    }
                }
                _ => return Err(member_violation(self.member(), "fails to inflate")),
            }
        }
    }

    /// The deflate stream ended: check it against the header, or wait for the descriptor.
    fn inflate_done(&mut self) -> Result<(), Error> {
        self.out_crc = self.member_crc();
        if self.entry.descriptor {
            self.state = State::Descriptor { have: 0 };
            return Ok(());
        }
        if self.out_pos as u64 != self.entry.uncompressed_size
            || self.in_total != self.entry.compressed_size
            || self.out_crc != self.entry.crc
        {
            return Err(member_violation(self.member(), "fails its size or CRC-32"));
        }
        self.member_done();
        Ok(())
    }

    /// Whether the data descriptor opens with its optional signature, once its first four bytes are in.
    ///
    /// The CRC-32 is known, which tells the signature apart from a CRC equal to it.
    fn descriptor_signed(&self) -> bool {
        self.desc[..4] == ZIP_DESCRIPTOR_SIG && le_u32(&self.desc, 0) != self.out_crc
    }

    /// How long the data descriptor is, once its first four bytes are in (`have`), or `None` before.
    fn descriptor_len(&self, have: usize) -> Option<usize> {
        if have < 4 {
            return None;
        }
        let width = if self.entry.zip64 { 8 } else { 4 };
        Some(if self.descriptor_signed() { 4 } else { 0 } + 4 + 2 * width)
    }

    /// Checks the data descriptor once it is whole.
    fn check_descriptor(&mut self) -> Result<(), Error> {
        let State::Descriptor { have } = self.state else {
            return Ok(());
        };
        let Some(len) = self.descriptor_len(have) else {
            return Ok(());
        };
        if have < len {
            return Ok(());
        }
        let at = if self.descriptor_signed() { 4 } else { 0 };
        let width = if self.entry.zip64 { 8 } else { 4 };
        let size = |off: usize| {
            if width == 8 {
                le_u64(&self.desc, off)
            } else {
                u64::from(le_u32(&self.desc, off))
            }
        };
        if le_u32(&self.desc, at) != self.out_crc
            || size(at + 4) != self.in_total
            || size(at + 4 + width) != self.out_pos as u64
        {
            return Err(member_violation(
                self.member(),
                "disagrees with its data descriptor (CRC-32 or size)",
            ));
        }
        self.member_done();
        Ok(())
    }

    /// Looks through `data` for the descriptor that ends the current entry, and returns what is left after it.
    ///
    /// The entry's bytes before the descriptor go to the output when it is a kept member. Up to
    /// `SCAN_HOLD - 1` bytes are held back for the next call, because a descriptor and the
    /// header after it must be seen whole.
    fn scan<'d>(&mut self, data: &'d [u8]) -> Result<&'d [u8], Error> {
        let sizes = if self.entry.zip64 { 16 } else { 8 };
        let need = 12 + sizes;
        let held = self.scan.held;
        let held_len = self.scan.held_len;
        let before = self.scan.before;
        let total = held_len + data.len();
        let at = |i: usize| -> u8 {
            if i < held_len {
                held[i]
            } else {
                data[i - held_len]
            }
        };
        let mut p = 0;
        let mut found = None;
        while p + need <= total {
            if let Some(hit) = descriptor_at(&at, p, before + p as u64, sizes) {
                found = Some(hit);
                break;
            }
            p += 1;
        }

        // Everything before `p` is the entry's data.
        let kept = self.entry.slot.is_some();
        if kept {
            if p <= held_len {
                self.append_output(&held[..p])?;
            } else {
                self.append_output(&held[..held_len])?;
                self.append_output(&data[..p - held_len])?;
            }
        }

        let Some((desc_len, crc_at)) = found else {
            let mut new_held = [0u8; SCAN_HOLD];
            for (k, slot) in new_held.iter_mut().enumerate().take(total - p) {
                *slot = at(p + k);
            }
            self.scan = Scan {
                held: new_held,
                held_len: total - p,
                before: before + p as u64,
            };
            return Ok(&[]);
        };

        if kept {
            let crc =
                u32::from_le_bytes([at(crc_at), at(crc_at + 1), at(crc_at + 2), at(crc_at + 3)]);
            if self.member_crc() != crc {
                return Err(member_violation(
                    self.member(),
                    "disagrees with its data descriptor (CRC-32 or size)",
                ));
            }
            self.member_done();
        } else {
            self.state = State::Fixed { have: 0 };
        }

        // The next header starts right after the descriptor, partly in the held bytes perhaps.
        let end = p + desc_len;
        if matches!(self.state, State::Fixed { .. }) && end < held_len {
            let mut replay = [0u8; SCAN_HOLD];
            let n = held_len - end;
            replay[..n].copy_from_slice(&held[end..held_len]);
            self.feed(&replay[..n])?;
        }
        Ok(&data[end.saturating_sub(held_len)..])
    }
}

/// Whether a data descriptor starts at `p` of the scanned bytes, after `before_p` bytes of the entry's data.
///
/// A descriptor states the compressed size, which must equal the data before it, and a ZIP
/// header must follow (`walk_front`'s test for a deflated entry's end). Returns its length and
/// where its CRC-32 sits.
fn descriptor_at(
    at: &impl Fn(usize) -> u8,
    p: usize,
    data_len: u64,
    sizes: usize,
) -> Option<(usize, usize)> {
    let width = sizes / 2;
    let size = |i: usize| {
        (0..width)
            .rev()
            .fold(0u64, |acc, k| (acc << 8) | u64::from(at(i + k)))
    };
    let header_follows = |i: usize| {
        let sig = [at(i), at(i + 1), at(i + 2), at(i + 3)];
        sig == ZIP_LOCAL_HEADER_SIG || sig == ZIP_CENTRAL_HEADER_SIG
    };
    if at(p) == ZIP_DESCRIPTOR_SIG[0]
        && [at(p), at(p + 1), at(p + 2), at(p + 3)] == ZIP_DESCRIPTOR_SIG
        && size(p + 8) == data_len
        && header_follows(p + 8 + sizes)
    {
        return Some((8 + sizes, p + 4));
    }
    if at(p + 4) == data_len.to_le_bytes()[0]
        && size(p + 4) == data_len
        && header_follows(p + 4 + sizes)
    {
        return Some((4 + sizes, p));
    }
    None
}

/// What limits a kept member: the arena's room, and the member's own cap.
struct Room {
    /// Bytes of the arena not yet taken by kept members.
    left: usize,
    /// The arena's whole size.
    total: usize,
    /// The most the member may inflate to.
    cap: usize,
}

/// The error for a member that doesn't fit its cap or what is left of the arena.
///
/// Names the member, whether it is `stored` or inflated, its size when the header gave one, and
/// the room left out of the whole buffer: [`Error::InvalidArgument`]. When the member's own cap is
/// what stops it and the buffer has room, it says so instead: [`Error::InvalidProjectFile`].
fn too_large(member: &str, stored: bool, size: Option<u64>, room: Room) -> Error {
    let how = if stored { "stored" } else { "inflated" };
    let g = |n: usize| group_digits(n as u64);
    let message = if room.cap < room.left {
        match size {
            Some(size) => format!(
                "{member} ({how}, {} bytes) is over its {}-byte limit",
                group_digits(size),
                g(room.cap)
            ),
            None if stored => {
                format!("{member} (stored) is over its {}-byte limit", g(room.cap))
            }
            None => format!("{member} inflates past its {}-byte limit", g(room.cap)),
        }
    } else {
        match size {
            Some(size) => format!(
                "{member} ({how}, {} bytes) doesn't fit: {} of the {}-byte buffer are left",
                group_digits(size),
                g(room.left),
                g(room.total)
            ),
            None if stored => format!(
                "{member} (stored) doesn't fit: {} of the {}-byte buffer are left",
                g(room.left),
                g(room.total)
            ),
            None => format!(
                "{member} inflates past the {} bytes left of the {}-byte buffer",
                g(room.left),
                g(room.total)
            ),
        }
    };
    // A member over its own cap is the file's fault; one the caller's buffer can't hold is the
    // caller's sizing.
    if room.cap < room.left {
        Error::InvalidProjectFile(message.into())
    } else {
        Error::InvalidArgument(message.into())
    }
}

#[cfg(test)]
mod tests;
