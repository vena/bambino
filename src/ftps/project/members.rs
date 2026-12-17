//! # Reading a `.3mf` the caller holds, and the member phase every route shares
//!
//! A read of a `.3mf` has two phases, whichever route reaches the file. The **front phase**
//! streams the first part of the file into a [`ProjectStream`] for what only the front can
//! answer: the plates that hold G-code, and the images of [`PlateSelection::All`]. The **member
//! phase** then reads each named member alone: the images of [`PlateSelection::Only`],
//! `slice_info.config`, the bed-type members, and `filament_sequence.json`. The front phase is
//! route-specific (the file tunnel's download, or [`read_project`] over an [`UploadSource`]); the
//! member phase is [`read_members`], generic over a [`MemberSource`] that reads one member by
//! name: the file tunnel's `SUB_FILE` for a file on a printer, and the ZIP central directory for
//! a file the caller holds.
//!
//! Over FTPS there are no named reads (no `REST`), so that route streams the whole file through
//! one [`ProjectStream`] instead and never comes here.

use core::ops::ControlFlow;

#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::arena::{Arena, SliceArena};
use super::read::{
    ImageKinds, PROJECT_KEYS, PlateSelection, ProjectParts, ProjectRead, ProjectReadOptions,
    ProjectSettings,
};
use super::scan::KeyScan;
use super::slice_info::{
    FILAMENT_SEQUENCE_MAX_BYTES, FILAMENT_SEQUENCE_MEMBER, MODEL_SETTINGS_MAX_BYTES,
    MODEL_SETTINGS_MEMBER, PROJECT_IMAGE_MAX_BYTES, PROJECT_SETTINGS_MAX_BYTES,
    PROJECT_SETTINGS_MEMBER, ProjectStream, SLICE_INFO_MAX_BYTES, SLICE_INFO_MEMBER, no_slice_info,
    read_member_opt,
};
use crate::error::Error;
use crate::upload::{UploadSource, read_next};

/// Bytes read from a local source at a time while the front phase streams it.
///
/// The parser's state is independent of chunking, so this only trades stack against the number
/// of reads an SD card driver serves.
const LOCAL_FRONT_CHUNK: usize = 4096;

/// Reads one named member of a `.3mf`, whichever way the file is reached.
pub(crate) trait MemberSource {
    /// The bytes of member `name` (inflated, CRC-checked where the route can), or `None` when the file has no such member.
    ///
    /// # Errors
    ///
    /// Whatever the route's own read fails with, and [`Error::ProtocolViolation`] for a member
    /// over `max`.
    async fn read_member(&mut self, name: &str, max: usize) -> Result<Option<Vec<u8>>, Error>;

    /// The most one image member may be, for a route that holds images to less than [`PROJECT_IMAGE_MAX_BYTES`].
    fn image_max(&self) -> usize {
        PROJECT_IMAGE_MAX_BYTES
    }
}

/// The `progress` of a project read its caller can't stop.
pub(crate) fn no_progress(_read: u64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// A project read's sink: feeds `chunk` to `stream`, then reports the file's bytes read so far, `read`, to `progress`.
///
/// The stream's own stop, once every wanted part is settled, comes first. A stop from
/// `progress` is [`Error::Cancelled`], which ends the transfer the way any sink error does.
pub(crate) fn project_sink<'b, A: Arena<'b>>(
    stream: &mut ProjectStream<A>,
    read: &mut u64,
    progress: &mut impl FnMut(u64) -> ControlFlow<()>,
    chunk: &[u8],
) -> Result<(), Error> {
    stream.sink(chunk)?;
    *read += chunk.len() as u64;
    match progress(*read) {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(Error::Cancelled),
    }
}

/// The options for the front phase of a read of `options`, or `None` when nothing needs the front.
///
/// The G-code plate list and the images of every plate have no named-member source, so they come
/// from streaming the file's front.
pub(crate) fn front_options(options: &ProjectReadOptions) -> Option<ProjectReadOptions> {
    let all_images =
        matches!(&options.images, Some((PlateSelection::All, kinds)) if *kinds != ImageKinds::NONE);
    (options.gcode_plates || all_images).then(|| ProjectReadOptions {
        gcode_plates: options.gcode_plates,
        images: options.images.clone().filter(|_| all_images),
        ..ProjectReadOptions::default()
    })
}

/// What a read that has no front phase starts its member phase with.
pub(crate) fn unfronted_parts(options: &ProjectReadOptions) -> ProjectParts {
    let mut parts = ProjectParts::new(options);
    // No stream ran, so no G-code list was read: an empty one would claim the file holds none.
    parts.gcode_plates = None;
    parts
}

/// The member phase: reads what `options` still needs from `members`, into `arena` after what the front phase kept in `parts`.
///
/// Named images and each config member are one read each, copied into `arena`. A member the file
/// lacks is absent, except `slice_info.config` when `options` asked for it (or for what it
/// answers), which is [`Error::NotSliced`]. Always reading `slice_info.config` for `sliced_for`
/// and `plate_filaments` is why this phase needs no `multi_nozzle` input: it never answers them
/// from the front's stand-ins.
///
/// # Errors
///
/// Whatever `members` fails with; [`Error::NotSliced`] as above; [`Error::InvalidArgument`] for a
/// member that doesn't fit `arena`; [`Error::ProtocolViolation`] for a member that isn't UTF-8
/// where it must be.
pub(crate) async fn read_members<'b, A: Arena<'b>>(
    members: &mut impl MemberSource,
    options: &ProjectReadOptions,
    mut parts: ProjectParts,
    mut arena: A,
) -> Result<ProjectRead<'b>, Error> {
    if let Some((PlateSelection::Only(plates), kinds)) = &options.images {
        let max = members.image_max();
        for &plate in plates {
            for kind in kinds.iter() {
                if parts.image(plate, kind).is_some() {
                    continue;
                }
                let member = kind.member(plate);
                if let Some(bytes) = members.read_member(&member, max).await? {
                    let span = parts.keep(&mut arena, &member, &bytes)?;
                    parts.images.push((plate, kind, span));
                }
            }
        }
    }
    if options.slice_info || options.sliced_for || options.plate_filaments {
        let bytes = members
            .read_member(SLICE_INFO_MEMBER, SLICE_INFO_MAX_BYTES)
            .await?
            .ok_or_else(no_slice_info)?;
        parts.slice_info = Some(parts.keep(&mut arena, SLICE_INFO_MEMBER, &bytes)?);
    }
    if options.bed_types {
        if let Some(bytes) = members
            .read_member(MODEL_SETTINGS_MEMBER, MODEL_SETTINGS_MAX_BYTES)
            .await?
        {
            parts.model_settings = Some(parts.keep(&mut arena, MODEL_SETTINGS_MEMBER, &bytes)?);
        }
        if let Some(bytes) = members
            .read_member(PROJECT_SETTINGS_MEMBER, PROJECT_SETTINGS_MAX_BYTES)
            .await?
        {
            // Scanned, not kept: like an FTPS read, the member never takes room in the arena.
            let mut scan = KeyScan::new(PROJECT_KEYS);
            scan.feed(&bytes);
            parts.project = Some(ProjectSettings::from_scan(&scan));
        }
    }
    if options.filament_sequence {
        // A file with no such member has an empty sequence, so absent is not an error.
        if let Some(bytes) = members
            .read_member(FILAMENT_SEQUENCE_MEMBER, FILAMENT_SEQUENCE_MAX_BYTES)
            .await?
        {
            parts.filament_sequence =
                Some(parts.keep(&mut arena, FILAMENT_SEQUENCE_MEMBER, &bytes)?);
        }
    }
    ProjectRead::from_parts(options, parts, arena)
}

/// Members read from a `.3mf` the caller holds, through its ZIP central directory.
struct ArchiveMembers<S>(S);

impl<S: UploadSource> MemberSource for ArchiveMembers<S> {
    async fn read_member(&mut self, name: &str, max: usize) -> Result<Option<Vec<u8>>, Error> {
        read_member_opt(&mut self.0, name, max).await
    }
}

/// Reads the parts `options` asks for of the `.3mf` in `source`, keeping them in `buf`.
///
/// This is [`PrinterClient::read_project`](crate::client::PrinterClient::read_project) for a file
/// the caller holds itself (a card, a desktop file, a buffer), with the same
/// [`ProjectReadOptions`], the same [`ProjectRead`] and the error kinds of its file tunnel route:
/// a member over its read cap is [`Error::ProtocolViolation`], where an FTPS read reports
/// [`Error::InvalidArgument`]. Size `buf` as that method documents. Options that ask for nothing return an empty result without a read.
///
/// **What it costs.** A read that wants the G-code plates, or the images of every plate
/// ([`PlateSelection::All`]), first streams the front of the file, which stops at the first plate
/// G-code (a few hundred KB however long the G-code is), or at the first member the slicers write
/// after it. Then each member that is read by name costs one central directory lookup: the
/// file's last 4 KiB (64 KiB only for an archive with a long comment), the central directory in
/// 4 KiB pieces, and the member's own bytes. `slice_info.config` is always read by name, for
/// `sliced_for` and `plate_filaments` alike (so no printer's nozzle count is needed), and
/// `project_settings.config` is scanned for its keys and not kept.
///
/// # Errors
///
/// - [`Error::InvalidArgument`] for a member over its cap or what is left of `buf` (the message
///   names it and its size), a plate's filaments the file doesn't list, and a `source` that ends
///   before its own length.
/// - [`Error::NotSliced`] for an archive with no `slice_info.config` when it was asked for.
/// - [`Error::ProtocolViolation`] for bytes that aren't a `.3mf` this reader follows (no end of
///   central directory, a Zip64 or multi-disk archive, an encrypted member, a method other than
///   stored or deflate, a failed inflate or CRC-32), a member over its read cap, or a
///   `slice_info.config` or `filament_sequence.json` that isn't UTF-8.
///
/// Whatever `source`'s own read fails with.
pub async fn read_project<'b>(
    source: impl UploadSource,
    options: &ProjectReadOptions,
    buf: &'b mut [u8],
) -> Result<ProjectRead<'b>, Error> {
    read_project_into(source, options, SliceArena::new(buf), &mut no_progress).await
}

/// [`read_project`] that reports how far the front phase has got, and that its caller can stop.
///
/// `progress` is called with the bytes of the file the front phase has read so far, after each
/// chunk. It runs on the reading task between chunks, so a caller updates a progress bar or
/// checks a Cancel flag there. Return [`ControlFlow::Break`] to stop: the read returns
/// [`Error::Cancelled`] and keeps nothing. The members read by name are quick and are not
/// reported, and a read with no front phase never calls `progress`. The cost is that of
/// [`read_project`].
///
/// # Errors
///
/// As [`read_project`], and [`Error::Cancelled`] when `progress` stopped it.
pub async fn read_project_with_progress<'b>(
    source: impl UploadSource,
    options: &ProjectReadOptions,
    buf: &'b mut [u8],
    mut progress: impl FnMut(u64) -> ControlFlow<()>,
) -> Result<ProjectRead<'b>, Error> {
    read_project_into(source, options, SliceArena::new(buf), &mut progress).await
}

/// [`read_project`] keeping the members in any [`Arena`], reporting to `progress` as [`read_project_with_progress`] does.
pub(crate) async fn read_project_into<'b, A: Arena<'b>>(
    mut source: impl UploadSource,
    options: &ProjectReadOptions,
    arena: A,
    progress: &mut impl FnMut(u64) -> ControlFlow<()>,
) -> Result<ProjectRead<'b>, Error> {
    if options.is_empty() {
        return Ok(ProjectRead::empty());
    }
    let (parts, arena) = match front_options(options) {
        Some(front) => {
            let mut stream = ProjectStream::new(&front, arena);
            let len = source.len();
            let mut fed = 0u64;
            let mut chunk = [0u8; LOCAL_FRONT_CHUNK];
            while fed < len {
                let n = read_next(&mut source, fed, &mut chunk).await?;
                match project_sink(&mut stream, &mut fed, progress, &chunk[..n]) {
                    Ok(()) => {}
                    // The sink's stop once the front is settled is the success path.
                    Err(_) if stream.is_complete() => break,
                    Err(e) => return Err(e),
                }
            }
            stream.finish()?
        }
        None => (unfronted_parts(options), arena),
    };
    read_members(&mut ArchiveMembers(source), options, parts, arena).await
}
