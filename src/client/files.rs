//! Listing, uploading, downloading and deleting a printer's print files and timelapses, and reading timelapse covers and print files' plate images, whichever service holds them.
//!
//! **One service per printer, never merged** (BambuStudio's routing, `reference/08_file_service.md`
//! §8.6). A printer that serves the port-6000 file tunnel
//! ([`Capabilities::file_tunnel_support`](super::Capabilities::file_tunnel_support), with
//! [`.with_file_tunnel()`](PrinterClient::with_file_tunnel) configured) lists, reads, downloads
//! and deletes through it, on both storages; any other printer uses FTPS, which only reaches the
//! card. A tunnel that fails to *connect* sends that call to FTPS and is not retried until the
//! next MQTT connection; an error after a successful connect is returned. A [`PrinterFile`]
//! carries its own address, so a caller never sends one service's path to the other, and a file
//! found over the tunnel is read through the tunnel.
//!
//! A routed call leaves a working tunnel session open, as FTPS sessions stay open: close it with
//! [`disconnect_file_tunnel()`](PrinterClient::disconnect_file_tunnel). A session an error may
//! have poisoned is closed by the call itself.
//!
//! **The tunnel routes have not been run against a printer** (#637 still lists what is open).

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
use core::ops::ControlFlow;

use crate::error::Error;
use crate::file_tunnel::{FileKind, FileTunnel, TunnelFile};
use crate::ftps::client::PrinterClockProbe;
use crate::ftps::parser::{FTP_MAX_LISTING_ENTRIES, advance_timestamp};
use crate::ftps::project::{
    Arena, ImageKind, ImageKinds, KeyScan, MODEL_SETTINGS_MAX_BYTES, MODEL_SETTINGS_MEMBER,
    PROJECT_IMAGE_MAX_BYTES, PROJECT_KEYS, PROJECT_SETTINGS_MAX_BYTES, PROJECT_SETTINGS_MEMBER,
    PlateSelection, ProjectParts, ProjectRead, ProjectReadOptions, ProjectSettings, ProjectStream,
    SLICE_INFO_MAX_BYTES, SLICE_INFO_MEMBER, SliceArena, no_slice_info, read_sliced_for,
};
use crate::ftps::protocol::FTP_FILE_NOT_FOUND;
use crate::ftps::{CurrentDateTime, FtpFile, FtpTimestamp, FtpsClient};
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::JobFileLocation;
use crate::types::SdcardState;
use crate::upload::UploadSource;

use super::PrinterClient;
use super::print::refuse_unaccepted_model;
use super::transfer_keepalive::{MqttService, TransferHook};

/// The file tunnel's storage label for internal storage, the `emmc` in `brtc://emmc/<name>`.
///
/// Used for print files (`LIST_INFO` of [`FileKind::Model`], and every upload). The tunnel
/// lists a storage under whichever label the printer accepts, and an X2D lists `emmc` and
/// `internal` alike for models; for timelapses it answers `17` to `emmc` (`reference/08_file_service.md`
/// §8.4, "The labels don't select the storage their names suggest").
pub(crate) const INTERNAL_STORAGE_LABEL: &str = "emmc";
/// The file tunnel's storage label for internal storage when listing [`FileKind::Timelapse`] or [`FileKind::Video`].
///
/// This is the label BambuStudio's Internal tab sends. For `type:timelapse` an X2D answers `17`
/// to `emmc` but lists (an empty list) under `internal` (`reference/08_file_service.md` §8.4).
pub(crate) const INTERNAL_MEDIA_STORAGE_LABEL: &str = "internal";
/// The file tunnel `result` for a storage that isn't there: no stick in the port, or no internal storage (`STORAGE_UNAVAILABLE`).
///
/// An H2C on `01.02.00.00` with no stick answers it for every label, internal ones included.
pub(crate) const TUNNEL_STORAGE_UNAVAILABLE: i64 = 17;
/// The file tunnel `result` for a file that isn't there (`FILE_NO_EXIST`).
pub(crate) const TUNNEL_FILE_NO_EXIST: i64 = 10;
/// The `SUB_FILE` member naming a video's thumbnail, as BambuStudio's `UpdateFocusThumbnail2` asks for it.
const TUNNEL_THUMBNAIL_MEMBER: &str = "thumbnail";
/// The member every 3MF package holds, which proves a built tunnel path names an existing file.
///
/// OPC requires `[Content_Types].xml` in every package. The `SUB_FILE` reply details in
/// `reference/08_file_service.md` show that a missing file and a missing member both answer
/// `14`, so only a member every package has can tell "no such file" from "no such member".
const OPC_CONTENT_TYPES_MEMBER: &str = "[Content_Types].xml";
/// The most bytes of [`OPC_CONTENT_TYPES_MEMBER`] a probe accepts; the real member is a few hundred bytes.
const OPC_PROBE_MAX_BYTES: usize = 64 * 1024;
/// The largest raw `SUB_FILE` reply the printer answers, in bytes, reply JSON included.
///
/// A larger raw reply gets no answer and stalls the session for about 12 s
/// (`reference/08_file_service.md` §8.4, `SUB_FILE`).
pub(crate) const TUNNEL_SUB_FILE_MAX_BYTES: usize = 262_144;
/// The images [`PrinterClient::read_plate_images`] reads for a plate.
const PLATE_IMAGE_KINDS: ImageKinds = ImageKinds::PLATE
    .union(ImageKinds::SMALL)
    .union(ImageKinds::PICK);

/// Directories FTPS keeps timelapses in [REF-FTPS-OPS].
const TIMELAPSE_DIRS: &[&str] = &["/timelapse"];
/// Subdirectory of a timelapse's directory holding its cover, `<video name without extension>.jpg`.
const THUMBNAIL_SUBDIR: &str = "thumbnail";
/// Extension of a timelapse cover.
const THUMBNAIL_EXTENSION: &str = "jpg";
/// Directories FTPS keeps print files in, in listing order.
///
/// A slicer's LAN send puts a `.3mf` at the root, and `/cache` holds `.3mf` files too, the one
/// folder the printer's screen shows (P1S, 2026-10-16). ha-bambulab's
/// `Ftps990MediaSource.list_files` lists the same two.
const MODEL_DIRS: &[&str] = &["/cache", "/"];
/// Extension a listed print file must have, compared ignoring ASCII case.
const MODEL_EXTENSION: &[u8] = b".3mf";
/// The throwaway file the printer-clock probe uploads, reads the mtime of, and deletes.
const CLOCK_PROBE_PATH: &str = "/bambino_clock_probe.txt";
/// The probe file's contents.
const CLOCK_PROBE_PAYLOAD: &[u8] = b"bambino clock probe";
/// Earliest year a host clock is taken to be set; an embedded clock that never synced reads 1970.
#[cfg(feature = "std")]
const MIN_HOST_CLOCK_YEAR: i32 = 2000;
/// Reference for a listing with no clock: the last minute of a leap year.
///
/// No entry is later than it, so none rolls back a year, and a Feb 29 entry parses. The years
/// it supplies are never reported: those entries become [`FileTime::NoYear`].
const NO_REFERENCE: CurrentDateTime = CurrentDateTime::new(2024, 12, 31, 23, 59);

/// Where a [`PrinterFile`] is stored.
///
/// **Neither kind says which medium it is.** No upstream source tells a microSD card from a USB
/// stick, per model or in telemetry, so bambino can't either (`reference/08_file_service.md`,
/// "Naming storages to a user"). BambuStudio's send dialog calls the two "External" and
/// "Cache". Its file browser calls them "External" and "Internal".
///
/// Which storages a printer has is reported live: [`PrinterClient::upload_storages`] reads both.
/// For a printer not connected yet, the model's answer is
/// [`ModelQuirks::internal_storage_support`](crate::quirks::ModelQuirks::internal_storage_support)
/// and [`external_storage_support`](crate::quirks::ModelQuirks::external_storage_support), each
/// with its provenance.
///
/// - Internal storage exists when the file tunnel's storage list
///   ([`FileTunnel::media_ability`](crate::file_tunnel::FileTunnel::media_ability)) holds
///   `emmc`. BambuStudio builds its send dialog's targets from that list and shows every
///   other label as "External".
/// - External storage's state is [`PrinterClient::sdcard_status`]. An H2S has reported
///   `sdcard: true` for its eMMC, so on a printer whose list holds `emmc` the flag may not be
///   about a removable medium.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StorageKind {
    /// The removable card or USB stick: everything FTPS serves [REF-FTPS-OPS].
    ///
    /// bambino can't tell which of the two a printer has (see [`StorageKind`]).
    External,
    /// The printer's internal storage, which only the port-6000 file tunnel reaches.
    ///
    /// A listing returns it on a printer that serves the tunnel, and [`PrinterClient::upload_file`]
    /// sends to it over the tunnel. FTPS never reaches it.
    Internal,
}

/// The files [`PrinterClient::list_files`] found, and the storages that couldn't be listed.
///
/// An empty `files` with an empty `unavailable` means the printer has nothing of that kind. A
/// storage in `unavailable` isn't empty, it isn't there: the printer answered the file tunnel's
/// `STORAGE_UNAVAILABLE` (`17`), as an H2C does for every label with no USB stick in it.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileListing {
    /// The files found, external storage first.
    pub files: Vec<PrinterFile>,
    /// The storages the printer reported unavailable; the other storage is still listed.
    ///
    /// Always empty from an FTPS listing, which can't tell a missing card from an empty one.
    pub unavailable: Vec<StorageKind>,
}

/// A folder in an FTPS listing from [`PrinterClient::list_folder`].
///
/// Pass its [`path`](Self::path) back to [`PrinterClient::list_folder`] to open it.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtpsFolder {
    /// The folder name, without its parent directory.
    pub name: String,
    /// The folder's full card path, such as `/cache/sub`.
    pub path: String,
    /// Modification time, rebuilt like a file's from [`PrinterClient::list_folder`]'s clock reference.
    pub modified: FileTime,
}

/// One entry of an FTPS directory listing: a folder, or a file.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderEntry {
    /// A sub-directory.
    Folder(FtpsFolder),
    /// A file, always on [`StorageKind::External`] and addressed over FTPS.
    File(PrinterFile),
}

/// The entries [`PrinterClient::list_folder`] found in one directory.
///
/// An empty `entries` means the directory is empty.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderListing {
    /// The folders and files of the directory, in the order the printer listed them.
    pub entries: Vec<FolderEntry>,
}

/// The storages [`PrinterClient::upload_storages`] found, for offering a printer's upload targets.
///
/// Neither field names the medium: bambino can't tell a card from a USB stick (see
/// [`StorageKind`]).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadStorages {
    /// External storage's state, as [`PrinterClient::sdcard_status`] reports it; `None` until telemetry has carried it.
    ///
    /// An H2S has reported `sdcard: true` for its eMMC, so where [`internal`](Self::internal)
    /// is `true` this may describe internal storage instead.
    pub external: Option<SdcardState>,
    /// Whether the printer has internal storage: the file tunnel's storage list holds `emmc`.
    ///
    /// `false`, with nothing asked, on a printer that doesn't serve the file tunnel.
    pub internal: bool,
}

impl UploadStorages {
    /// Whether [`PrinterClient::upload_file`] can send to `storage` now, by BambuStudio's test.
    ///
    /// External storage must read [`SdcardState::Normal`]: BambuStudio's LAN `SendJob` sends to
    /// it only when `has_sdcard`, which is `HAS_SDCARD_NORMAL`, and otherwise stops with
    /// "Storage needs to be inserted". Its send dialog is looser, greying out the External
    /// target only for `NO_SDCARD`. Internal storage must be [`internal`](Self::internal).
    #[must_use]
    pub fn accepts(&self, storage: StorageKind) -> bool {
        match storage {
            StorageKind::External => self.external == Some(SdcardState::Normal),
            StorageKind::Internal => self.internal,
        }
    }
}

/// Whether [`PrinterClient::upload_file`] checks the model a `.3mf` was sliced for against the printer's.
///
/// A file's start G-code is written for the model it was sliced for, and a file for another model
/// can command moves past this printer's travel (#657); see [`SlicedFor`](crate::mqtt::SlicedFor).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelCheck {
    /// Refuse a file sliced for a model the printer doesn't accept, or that records none, before
    /// anything is sent. The default choice.
    #[default]
    Enforce,
    /// Send the file whatever it was sliced for. Don't add this casually; see
    /// [`PrintJobConfig::model_unchecked`](crate::mqtt::PrintJobConfig::model_unchecked).
    ///
    /// A file the reader can't parse (not a ZIP, or an unsliced project) is sent too, with no
    /// [`PrinterFile::sliced_for`].
    Skip,
}

/// When a [`PrinterFile`] was last modified, in the form the service that listed it gives.
///
/// Every form is the printer's own clock at the time it wrote the file, and Bambu printers in
/// LAN mode often run months behind real time (see [`CurrentDateTime`]).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTime {
    /// A calendar time from FTPS: a listing's, with no seconds, or an `MDTM` reply's, to the second.
    Calendar {
        /// The time. `hour` and `minute` are 0 when a listing gave a year instead of a time.
        at: FtpTimestamp,
        /// `true` when the listing left the year out and it was rebuilt against a reference clock.
        ///
        /// Always `false` from `MDTM`, which carries an explicit four-digit year.
        ///
        /// The default reference is the host's clock, which can put such a file in the wrong
        /// year. Turn on
        /// [`with_printer_clock_probe`](PrinterClient::with_printer_clock_probe) to rebuild it
        /// against the printer's clock instead.
        year_inferred: bool,
    },
    /// A calendar time from an FTPS listing that left the year out, with no reference clock to rebuild it.
    ///
    /// Happens without `std`, where there is no host clock, or with a host clock that was never
    /// set (one reading before 2000, as an embedded clock that never synced does). Turn on
    /// [`with_printer_clock_probe`](PrinterClient::with_printer_clock_probe) to get the year
    /// from the printer's clock.
    NoYear {
        /// Calendar month (1-12).
        month: u8,
        /// Day of month (1-31).
        day: u8,
        /// Hour (0-23).
        hour: u8,
        /// Minute (0-59).
        minute: u8,
    },
    /// Unix seconds, as the file tunnel reports them, or laid over an FTPS folder listing's entry by [`PrinterClient::list_folder`].
    Unix(u64),
    /// The listing gave no time.
    Unknown,
}

/// One file from [`PrinterClient::list_files`], [`PrinterClient::list_files_each`], [`PrinterClient::list_folder`], [`PrinterClient::list_folder_each`], [`PrinterClient::job_file`] or [`PrinterClient::upload_file`].
///
/// It carries no kind: the file's name and folder say what it is, and a caller of
/// [`PrinterClient::list_files`] already knows the kind it asked for.
///
/// Pass it back to [`PrinterClient::download_file`], [`PrinterClient::delete_file`],
/// [`PrinterClient::read_thumbnail`] or [`PrinterClient::read_plate_images`]. It can't be built
/// by hand: it carries the service and address it was listed from, which aren't
/// public, so a file is always reached the way it was found.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrinterFile {
    /// The file name, without its directory.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// Modification time.
    pub modified: FileTime,
    /// Where the file is stored.
    pub storage: StorageKind,
    /// The printer type id the file was sliced for, as [`PrinterClient::upload_file`] read it from
    /// the file it sent; `None` from a listing, which doesn't read the file, and for an upload
    /// whose file records none.
    ///
    /// Pass it to [`PrintJobConfig::sliced_for`](crate::mqtt::PrintJobConfig::sliced_for) so
    /// [`PrinterClient::start_print`] checks it.
    pub sliced_for: Option<String>,
    address: FileAddress,
}

/// How the service that listed a [`PrinterFile`] addresses it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FileAddress {
    /// A full card path over FTPS.
    Ftps { path: String },
    /// A file the port-6000 file tunnel listed (or uploaded), addressed by its `path` or, without one, its name.
    Tunnel { file: TunnelFile },
}

impl PrinterFile {
    /// The service's own path for the file, which tells apart two listed files with the same name.
    ///
    /// Over FTPS it is the full card path, such as `/cache/job.3mf`. Over the file tunnel it is
    /// the `path` the printer listed (`/media/usb0/...`, `/userdata/model/...`), or the file's
    /// name when the printer gave none. It is for display and comparison; pass the `PrinterFile`
    /// itself back to reach the file, or to [`PrintJobConfig::for_file`](crate::mqtt::PrintJobConfig::for_file) to print it.
    #[must_use]
    pub fn path(&self) -> &str {
        match &self.address {
            FileAddress::Ftps { path } => path,
            FileAddress::Tunnel { file } => file.path.as_deref().unwrap_or(&file.name),
        }
    }

    /// The `job_filename` and location [`PrintJobConfig::for_file`](crate::mqtt::PrintJobConfig::for_file) gives a job for this file.
    ///
    /// A card path over FTPS is that absolute path on [`JobFileLocation::CardPath`], which the
    /// start command sends under the model's card mount (`file:///sdcard/cache/x.3mf`, #765); a
    /// tunnel listing is its absolute `path` on [`JobFileLocation::DevicePath`]. Anything else is
    /// refused.
    pub(crate) fn job_target(&self) -> Result<(String, JobFileLocation), Error> {
        let refuse = |why: &str| {
            Error::InvalidArgument(
                format!(
                    "{:?} can't be started: {why}, so the crate can't vouch for its url",
                    self.name
                )
                .into(),
            )
        };
        if !is_model_file(&self.name) {
            return Err(refuse("it isn't a print file (.3mf)"));
        }
        match &self.address {
            FileAddress::Ftps { path } => {
                path.strip_prefix('/')
                    .filter(|rest| !rest.is_empty() && !rest.ends_with('/'))
                    .ok_or_else(|| refuse("its card path isn't an absolute file path"))?;
                Ok((path.clone(), JobFileLocation::CardPath))
            }
            FileAddress::Tunnel { file } => {
                let path = file
                    .path
                    .as_deref()
                    .filter(|p| p.starts_with('/') && !p.ends_with('/'))
                    .ok_or_else(|| refuse("the printer listed it with no absolute path"))?;
                Ok((
                    String::from(path),
                    JobFileLocation::DevicePath(self.storage),
                ))
            }
        }
    }

    /// A file the file tunnel listed on `storage`, its time in Unix seconds, or unknown when the printer gave `0`.
    fn from_tunnel(file: TunnelFile, storage: StorageKind) -> Self {
        let modified = if file.time == 0 {
            FileTime::Unknown
        } else {
            FileTime::Unix(file.time)
        };
        Self {
            name: file.name.clone(),
            size: file.size,
            modified,
            storage,
            sliced_for: None,
            address: FileAddress::Tunnel { file },
        }
    }

    /// An FTPS listing entry from `dir`, its year rebuilt only when `has_reference`.
    fn from_ftps(dir: &str, file: FtpFile, has_reference: bool) -> Self {
        let modified = ftps_file_time(&file, has_reference);
        let path = ftps_child_path(dir, &file.name);
        Self {
            name: file.name,
            size: file.size,
            modified,
            storage: StorageKind::External,
            sliced_for: None,
            address: FileAddress::Ftps { path },
        }
    }

    /// A file found at FTPS `path` without a listing, from its `SIZE` and `MDTM` answers.
    pub(super) fn from_ftps_path(path: String, size: u64, modified: FileTime) -> Self {
        Self {
            name: String::from(path.rsplit('/').next().unwrap_or(&path)),
            size,
            modified,
            storage: StorageKind::External,
            sliced_for: None,
            address: FileAddress::Ftps { path },
        }
    }
}

/// The printer's clock as the listing probe read it, to keep past its FTPS session and supply again.
///
/// Get one from [`PrinterClient::printer_clock_reading`] after a listing ran the probe
/// ([`with_printer_clock_probe`](PrinterClient::with_printer_clock_probe)), and hand it back with
/// [`PrinterClient::set_printer_clock_reading`] so later FTPS sessions list without probing, and
/// without writing to the card.
///
/// **Valid only until the printer's next reboot.** The printer's clock restarts from a fixed
/// base on every boot, so after one a kept reading puts files in the wrong year, with no sign
/// of it. bambino doesn't detect a reboot: clear the reading when you see one, by whatever
/// signal you have (an MQTT reconnect is one).
///
/// It is the printer's clock, not real time: in LAN mode it runs months behind (see
/// [`CurrentDateTime`]).
///
/// **Only for the client that read it.** `read_at_ms` is on that client's FTPS timer, whose
/// epoch is its own: `TokioTimer`'s starts when it is built, so a reading handed to another
/// client is advanced by the wrong amount. Giving the client a new FTPS timer
/// ([`with_ftps`](PrinterClient::with_ftps), [`with_attached_ftps`](PrinterClient::with_attached_ftps)
/// or [`attach_ftps`](PrinterClient::attach_ftps)) clears a supplied reading for the same reason.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrinterClockReading {
    /// The printer's date and time when it was read, to the second.
    pub at: FtpTimestamp,
    /// The client's FTPS timer ([`TimerProvider::now_millis`]) when `at` was read.
    pub read_at_ms: u64,
}

impl PrinterClockReading {
    /// The reading advanced to now on `timer`, or `None` when `timer` reads earlier than `read_at_ms`, so it isn't the timer the reading was taken on.
    ///
    /// A timer with no real clock ([`TimerProvider::has_real_clock`]) doesn't advance it.
    fn now<T: TimerProvider>(self, timer: &T) -> Option<CurrentDateTime> {
        let elapsed_secs = if timer.has_real_clock() {
            timer.now_millis().checked_sub(self.read_at_ms)? / 1000
        } else {
            0
        };
        Some(advance_timestamp(self.at, elapsed_secs).into())
    }
}

/// A plate's images from the front of a print file's `.3mf`, from [`PrinterClient::read_plate_images`], borrowed from the caller's buffer.
#[derive(Debug)]
pub struct PlateImages<'b> {
    /// The 1-based plate read, or `None` when none could be told, and then every image is `None`.
    pub plate: Option<u32>,
    /// `true` when `plate` came from the file's own G-code list rather than the argument.
    pub from_file: bool,
    /// `Metadata/plate_<N>.png`, or `None` when the file has none for this plate.
    pub plate_image: Option<&'b [u8]>,
    /// `Metadata/plate_<N>_small.png`, the 128×128 thumbnail a file browser shows, or `None`
    /// when the file has none for this plate.
    pub small_image: Option<&'b [u8]>,
    /// `Metadata/pick_<N>.png`, or `None` when the file has none for this plate. Decode its
    /// pixels with [`pick_identify_id`](crate::ftps::project::pick_identify_id).
    pub pick_image: Option<&'b [u8]>,
    /// The plates the file holds G-code for, in archive order, or `None` when the call didn't
    /// read the list (it was given a plate, or the file isn't a `.3mf`).
    ///
    /// `Some` on every call made with `plate: None`, including when the list holds no plate or
    /// several and so `plate` and the images are `None`. A print-start screen can call
    /// [`read_plate_images(file, None)`](PrinterClient::read_plate_images) once: one plate
    /// gives its images, several give this list to offer, and a second call with `Some(n)`
    /// reads that plate's images.
    pub gcode_plates: Option<Vec<u32>>,
}

impl PlateImages<'_> {
    /// No plate and no images, and no list read.
    const NONE: Self = Self {
        plate: None,
        from_file: false,
        plate_image: None,
        small_image: None,
        pick_image: None,
        gcode_plates: None,
    };
}

/// The storage label `LIST_INFO` carries for `storage` and `kind`, or `None` for external storage.
///
/// Studio's Internal tab sends `internal`, and its model reads send `emmc`
/// ([`INTERNAL_MEDIA_STORAGE_LABEL`], [`INTERNAL_STORAGE_LABEL`]); the card sends no label.
fn tunnel_storage_label(kind: FileKind, storage: StorageKind) -> Option<&'static str> {
    match (storage, kind) {
        (StorageKind::External, _) => None,
        (StorageKind::Internal, FileKind::Model) => Some(INTERNAL_STORAGE_LABEL),
        (StorageKind::Internal, FileKind::Timelapse | FileKind::Video) => {
            Some(INTERNAL_MEDIA_STORAGE_LABEL)
        }
    }
}

/// The `progress` of a project read its caller can't stop.
pub(super) fn no_progress(_read: u64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// A project read's sink: feeds `chunk` to `stream`, then reports the file's bytes read so far, `read`, to `progress`.
///
/// The stream's own stop, once every wanted part is settled, comes first. A stop from
/// `progress` is [`Error::Cancelled`], which ends the transfer the way any sink error does.
fn project_sink<'b, A: Arena<'b>>(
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

/// Reads the parts `options` asks for of the tunnel `.3mf` `file` into `arena`, over a connected tunnel.
///
/// The G-code plate list and the images of every plate have no `SUB_FILE` source, so they come
/// from the file's front: the download is fed chunk by chunk into the [`ProjectStream`] an FTPS
/// read uses, and cancelled (`TASK_CANCEL`) as soon as the stream settles them, with no fixed
/// buffer. `hook` runs between the download's fragments (`.claude/rules/transfer-keepalive.md`),
/// and `progress` after each fragment the stream took (see [`project_sink`]). Named images and each config member are one `SUB_FILE` request each, copied into `arena`:
/// never one multi-entry request, because a failing entry ends it. A member the file lacks is
/// absent, except `slice_info.config` when it was asked for.
pub(super) async fn project_over_tunnel<'b, S: AsyncIo, T: TimerProvider, A: Arena<'b>>(
    tunnel: &mut FileTunnel<'_, S, T>,
    file: &TunnelFile,
    options: &ProjectReadOptions,
    hook: &mut impl TransferHook,
    progress: &mut impl FnMut(u64) -> ControlFlow<()>,
    arena: A,
) -> Result<ProjectRead<'b>, Error> {
    let all_images =
        matches!(&options.images, Some((PlateSelection::All, kinds)) if *kinds != ImageKinds::NONE);
    let (mut parts, mut arena) = if options.gcode_plates || all_images {
        let front = ProjectReadOptions {
            gcode_plates: options.gcode_plates,
            images: options.images.clone().filter(|_| all_images),
            ..ProjectReadOptions::default()
        };
        let mut stream = ProjectStream::new(&front, arena);
        let mut fed = 0;
        let read = tunnel
            .client
            .download_with(
                tunnel.timer,
                file,
                |chunk| project_sink(&mut stream, &mut fed, progress, chunk),
                hook,
            )
            .await;
        match read {
            Ok(_) => {}
            // The sink's stop once the front is settled is the success path; the download
            // cancelled the rest of the transfer, which leaves the session working.
            Err(_) if stream.is_complete() => {}
            Err(e) => return Err(e),
        }
        stream.finish()?
    } else {
        let mut parts = ProjectParts::new(options);
        // No stream ran, so no G-code list was read: an empty one would claim the file holds none.
        parts.gcode_plates = None;
        (parts, arena)
    };
    if let Some((PlateSelection::Only(plates), kinds)) = &options.images {
        let max = PROJECT_IMAGE_MAX_BYTES.min(TUNNEL_SUB_FILE_MAX_BYTES);
        for &plate in plates {
            for kind in kinds.iter() {
                if parts.image(plate, kind).is_some() {
                    continue;
                }
                let member = kind.member(plate);
                if let Some(bytes) = tunnel.read_file_member(file, &member, max).await? {
                    let span = parts.keep(&mut arena, &member, &bytes)?;
                    parts.images.push((plate, kind, span));
                }
            }
        }
    }
    // One SUB_FILE request is cheap, so the tunnel reads slice_info.config for anything it holds
    // rather than the front's stand-ins.
    if options.slice_info || options.sliced_for || options.plate_filaments {
        let bytes = tunnel
            .read_file_member(file, SLICE_INFO_MEMBER, SLICE_INFO_MAX_BYTES)
            .await?
            .ok_or_else(no_slice_info)?;
        parts.slice_info = Some(parts.keep(&mut arena, SLICE_INFO_MEMBER, &bytes)?);
    }
    if options.bed_types {
        if let Some(bytes) = tunnel
            .read_file_member(file, MODEL_SETTINGS_MEMBER, MODEL_SETTINGS_MAX_BYTES)
            .await?
        {
            parts.model_settings = Some(parts.keep(&mut arena, MODEL_SETTINGS_MEMBER, &bytes)?);
        }
        if let Some(bytes) = tunnel
            .read_file_member(file, PROJECT_SETTINGS_MEMBER, PROJECT_SETTINGS_MAX_BYTES)
            .await?
        {
            // Scanned, not kept: like an FTPS read, the member never takes room in the arena.
            let mut scan = KeyScan::new(PROJECT_KEYS);
            scan.feed(&bytes);
            parts.project = Some(ProjectSettings::from_scan(&scan));
        }
    }
    ProjectRead::from_parts(options, parts, arena)
}

/// The FTPS path of a timelapse's cover: `<dir>/thumbnail/<name without extension>.jpg`.
fn ftps_thumbnail_path(video_path: &str) -> String {
    let (dir, name) = video_path.rsplit_once('/').unwrap_or(("", video_path));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    format!("{dir}/{THUMBNAIL_SUBDIR}/{stem}.{THUMBNAIL_EXTENSION}")
}

/// The modification time of an FTPS listing entry, its year rebuilt only when `has_reference`.
fn ftps_file_time(file: &FtpFile, has_reference: bool) -> FileTime {
    if file.year_is_inferred && !has_reference {
        FileTime::NoYear {
            month: file.modified.month,
            day: file.modified.day,
            hour: file.modified.hour,
            minute: file.modified.minute,
        }
    } else {
        FileTime::Calendar {
            at: file.modified,
            year_inferred: file.year_is_inferred,
        }
    }
}

/// The card path of the entry `name` listed in `dir`, with no doubled slash.
fn ftps_child_path(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// Whether `name` ends in `.3mf`, ignoring ASCII case.
fn is_model_file(name: &str) -> bool {
    let name = name.as_bytes();
    name.len() >= MODEL_EXTENSION.len()
        && name[name.len() - MODEL_EXTENSION.len()..].eq_ignore_ascii_case(MODEL_EXTENSION)
}

/// The host's clock as a listing reference, or `None` when it has none or it was never set.
#[cfg(feature = "std")]
fn host_clock() -> Option<CurrentDateTime> {
    let now = CurrentDateTime::now_utc();
    (now.year >= MIN_HOST_CLOCK_YEAR).then_some(now)
}

/// The host's clock as a listing reference: none without `std`.
#[cfg(not(feature = "std"))]
fn host_clock() -> Option<CurrentDateTime> {
    None
}

/// Reads the printer's clock: uploads [`CLOCK_PROBE_PATH`], reads its mtime with `MDTM`, then deletes it.
///
/// Never fails: a failure is logged and recorded as [`PrinterClockProbe::Failed`]. The delete is
/// attempted whenever the session is still usable, even after a failed upload, which may have
/// left a partial file.
async fn probe_printer_clock<RawIO, Tls, Factory, Timer>(
    ftps: &mut FtpsClient<RawIO, Tls, Factory, Timer>,
) -> PrinterClockProbe
where
    RawIO: AsyncIo,
    Tls: TlsConnector<RawIO>,
    Factory: RawStreamFactory<RawIO>,
    Timer: TimerProvider,
{
    let upload = ftps
        .upload_file(CLOCK_PROBE_PATH, CLOCK_PROBE_PAYLOAD)
        .await;
    let read_at_ms = ftps.timer().now_millis();
    let mdtm = match upload {
        Ok(()) => ftps.modification_time(CLOCK_PROBE_PATH).await,
        Err(e) => Err(e),
    };
    if !ftps.is_poisoned()
        && let Err(e) = ftps.delete_file(CLOCK_PROBE_PATH).await
    {
        log::warn!("Printer clock probe: could not delete {CLOCK_PROBE_PATH}: {e}");
    }
    match mdtm {
        Ok(Some(at)) => PrinterClockProbe::Read { at, read_at_ms },
        Ok(None) => {
            log::warn!(
                "Printer clock probe: this firmware has no MDTM; listing against the host clock"
            );
            PrinterClockProbe::Failed
        }
        Err(e) => {
            log::warn!("Printer clock probe failed ({e}); listing against the host clock");
            PrinterClockProbe::Failed
        }
    }
}

impl<
    MqttRawIO,
    MqttTls,
    MqttFactory,
    Timer,
    FtpsRawIO,
    FtpsTls,
    FtpsFactory,
    FtpsTimer,
    CameraRawIO,
    CameraTls,
    CameraFactory,
>
    PrinterClient<
        MqttRawIO,
        MqttTls,
        MqttFactory,
        Timer,
        FtpsRawIO,
        FtpsTls,
        FtpsFactory,
        FtpsTimer,
        CameraRawIO,
        CameraTls,
        CameraFactory,
    >
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    FtpsTimer: TimerProvider,
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
{
    /// Has [`list_files`](Self::list_files), [`list_files_each`](Self::list_files_each), [`list_folder`](Self::list_folder) and [`list_folder_each`](Self::list_folder_each) read the printer's clock before an FTPS listing, so rebuilt years are the printer's.
    ///
    /// An FTPS listing leaves the year out for recent files, and the year can only be rebuilt
    /// against the printer's clock, which in LAN mode runs months behind and restarts on every
    /// boot. By default a listing uses the host's clock and flags each rebuilt year
    /// ([`FileTime::Calendar`]'s `year_inferred`), or reports [`FileTime::NoYear`] without one.
    ///
    /// When on, the first listing of each FTPS session uploads a throwaway file
    /// (`/bambino_clock_probe.txt`), reads its mtime with `MDTM`, and deletes it. The reading is
    /// kept for that session, advanced by the time since, and dropped when the session ends,
    /// since a reboot both ends the session and resets the clock. If the probe fails (no `MDTM`,
    /// a full or read-only card, any error), that session uses the default and the failure is
    /// logged; the listing itself goes ahead.
    ///
    /// Off by default because it writes to the card as a side effect of a listing: the file is
    /// briefly visible on the printer's screen, and every new FTPS session probes again, including
    /// the one after a stopped download ends a session. It runs only inside those four listings,
    /// on the session the listing uses. To probe once and keep the reading
    /// across sessions, take it with [`printer_clock_reading`](Self::printer_clock_reading) and
    /// supply it with [`set_printer_clock_reading`](Self::set_printer_clock_reading), which takes
    /// precedence over this setting.
    ///
    /// A listing over the file tunnel needs no reference clock (its times are Unix seconds), so
    /// it never probes, and a supplied reading goes unused by it and stays set for the next FTPS
    /// listing. A folder listing still reads the clock for the entries the tunnel doesn't time
    /// (see [`list_folder`](Self::list_folder)).
    #[must_use]
    pub fn with_printer_clock_probe(mut self, enabled: bool) -> Self {
        self.core.ftps_clock_probe = enabled;
        self
    }

    /// Has reads of an FTPS-listed card file try the file tunnel first, which is hidden routing and off by default.
    ///
    /// Covers [`read_project`](Self::read_project) and what wraps it
    /// ([`read_print_dialog`](Self::read_print_dialog), [`read_slice_info`](Self::read_slice_info),
    /// [`read_gcode_plates`](Self::read_gcode_plates), [`read_plate_images`](Self::read_plate_images)),
    /// and [`read_thumbnail`](Self::read_thumbnail). **Not
    /// [`download_file`](Self::download_file):** a fallback after bytes reached the caller's sink
    /// would repeat them, and a download needs no member read.
    ///
    /// It applies to a [`PrinterFile`] addressed over FTPS when this is on, the model has a card
    /// mount ([`ModelQuirks::card_mount_path`](crate::quirks::ModelQuirks::card_mount_path)) and
    /// the file tunnel is usable (as for a routed listing). The tunnel path is the mount followed by
    /// the FTPS path (`/media/usb0` + `/cache/x.3mf`). That rule was measured on an H2D by
    /// bambuddy (`services/print_storage.py`, `_LOCAL_FILE_SCHEME`) and is unverified elsewhere; no
    /// tunnel printer is on the project (#637).
    ///
    /// **A wrong path can't give a wrong answer.** The tunnel answers `14` for a missing file and a
    /// missing member alike. So a project read first probes the built path with a `SUB_FILE` read
    /// of `[Content_Types].xml`, which every 3MF package holds, and reads through the tunnel only
    /// when that member comes back. A `14`, a refusal or any other error of the probe falls back
    /// to the FTPS read, which is right in every case. Once the probe has confirmed the file, an
    /// error of the tunnel read is returned, not retried over FTPS. A thumbnail read tries
    /// `#thumbnail` of the built path and falls back to the FTPS cover on `None` or any error, so
    /// a wrong path costs one request.
    ///
    /// The route taken is logged at `debug`.
    ///
    /// It helps because a `SUB_FILE` member read skips the whole-download cost of reaching
    /// `slice_info.config` over FTPS (#629, `reference/02_ftps.md`).
    #[must_use]
    pub fn with_tunnel_reads_of_card_files(mut self, enabled: bool) -> Self {
        self.core.tunnel_reads_of_card_files = enabled;
        self
    }

    /// The tunnel address of the FTPS-addressed `file` at `path`, or `None` when its reads stay on FTPS.
    ///
    /// Needs [`with_tunnel_reads_of_card_files`](Self::with_tunnel_reads_of_card_files), a card
    /// mount on the model and a tunnel that connects. The path is the mount and `path`
    /// concatenated, never split. It is unconfirmed: the caller probes it.
    async fn tunnel_address_of_card_file(
        &mut self,
        file: &PrinterFile,
        path: &str,
    ) -> Option<TunnelFile> {
        if !self.core.tunnel_reads_of_card_files {
            return None;
        }
        let mount = self.quirks().card_mount_path()?;
        if !self.route_through_file_tunnel().await {
            return None;
        }
        Some(TunnelFile {
            name: file.name.clone(),
            path: Some(format!("{mount}{path}")),
            time: 0,
            size: file.size,
            storage: None,
        })
    }

    /// Reads the cover of the FTPS-addressed `file` at `path` over the tunnel into `sink`, or `None` when the FTPS read should go ahead.
    ///
    /// `None` covers an option that doesn't apply, a missing member (`14`) and any tunnel error:
    /// the FTPS cover is right in every case, so a wrong path costs one request. Only an error
    /// from `sink` is returned, after the bytes arrived.
    async fn card_thumbnail_over_tunnel(
        &mut self,
        file: &PrinterFile,
        path: &str,
        sink: &mut impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<Option<u64>, Error> {
        let Some(built) = self.tunnel_address_of_card_file(file, path).await else {
            return Ok(None);
        };
        let read = match self.file_tunnel().await {
            Ok(mut tunnel) => {
                tunnel
                    .read_file_member(&built, TUNNEL_THUMBNAIL_MEMBER, TUNNEL_SUB_FILE_MAX_BYTES)
                    .await
            }
            Err(e) => Err(e),
        };
        self.settle_file_tunnel(&read).await;
        match read {
            Ok(Some(bytes)) => {
                log::debug!("thumbnail of {path} read over the tunnel");
                sink(&bytes)?;
                Ok(Some(bytes.len() as u64))
            }
            Ok(None) => {
                log::debug!("tunnel has no thumbnail of {:?}, using FTPS", built.path);
                Ok(None)
            }
            Err(e) => {
                log::debug!(
                    "tunnel thumbnail of {:?} failed, using FTPS: {e}",
                    built.path
                );
                Ok(None)
            }
        }
    }

    /// Whether `built` is a file on the printer, by reading its `[Content_Types].xml` over the tunnel; any failure is `false`.
    ///
    /// Reads into its own buffer, never the caller's arena. A session an error left unusable is
    /// closed (`settle_file_tunnel`); the caller then reads over FTPS.
    async fn card_file_exists_on_tunnel(&mut self, built: &TunnelFile) -> bool {
        let probe = match self.file_tunnel().await {
            Ok(mut tunnel) => {
                tunnel
                    .read_file_member(built, OPC_CONTENT_TYPES_MEMBER, OPC_PROBE_MAX_BYTES)
                    .await
            }
            Err(e) => Err(e),
        };
        self.settle_file_tunnel(&probe).await;
        match probe {
            Ok(Some(_)) => {
                log::debug!("tunnel read of card file: {:?} is there", built.path);
                true
            }
            Ok(None) => {
                log::debug!(
                    "tunnel read of card file: {:?} has no {OPC_CONTENT_TYPES_MEMBER}, using FTPS",
                    built.path
                );
                false
            }
            Err(e) => {
                log::debug!(
                    "tunnel read of card file: probe of {:?} failed, using FTPS: {e}",
                    built.path
                );
                false
            }
        }
    }

    /// Lists the printer's files of one kind, on both storages where the printer serves the file tunnel.
    ///
    /// **Over the file tunnel** (a printer that serves it, with
    /// [`.with_file_tunnel()`](Self::with_file_tunnel) configured, and no failed connect since
    /// the last MQTT connection) one `LIST_INFO` per storage lists external storage, then
    /// internal storage, whatever the kind: [`FileKind::Video`] is listed too. Each file has its
    /// storage, its Unix time ([`FileTime::Unix`], or [`FileTime::Unknown`] when the printer
    /// gave none) and the `path` the printer listed. A storage the printer answers `17`
    /// (`STORAGE_UNAVAILABLE`) is in [`FileListing::unavailable`] and the other is still listed:
    /// an H2C with no USB stick answers `17` for internal storage too. The file tunnel's
    /// listing reads no clock, so it never touches FTPS. The session is left open; see the
    /// module doc.
    ///
    /// **Over FTPS** (every other printer, and a tunnel that failed to connect) only external
    /// storage (card or USB stick) is listed, and `unavailable` is empty. One `LIST` per
    /// directory below, never recursive, so a file in a folder of your own isn't listed:
    ///
    /// - [`FileKind::Timelapse`]: the files in `/timelapse`, not its `thumbnail` covers; read a
    ///   cover with [`read_thumbnail`](Self::read_thumbnail).
    /// - [`FileKind::Model`]: the `.3mf` files in `/cache`, then at the card root. A name can
    ///   appear in both; [`PrinterFile::path`] tells them apart.
    /// - [`FileKind::Video`]: always empty. A P1S's `/ipcam` holds only an `index` file, and no
    ///   source shows recorded videos elsewhere on the card.
    ///
    /// **Which clock rebuilds a missing year.** A listing leaves the year out for recent files.
    /// By default it is rebuilt against the host's clock (with `std`) and flagged
    /// ([`FileTime::Calendar`]'s `year_inferred`); without `std`, or with a host clock that was
    /// never set (before 2000), it isn't rebuilt ([`FileTime::NoYear`]). The printer's clock is
    /// the right reference and the host's can put a file in the wrong year: turn on
    /// [`with_printer_clock_probe`](Self::with_printer_clock_probe) to read it, at the cost of an
    /// upload, an `MDTM` and a delete once per FTPS session, or supply a kept reading with
    /// [`set_printer_clock_reading`](Self::set_printer_clock_reading) to skip the probe.
    ///
    /// Returns at most [`FTP_MAX_LISTING_ENTRIES`] files across both storages. To place a
    /// listing's memory yourself, use [`list_files_each`](Self::list_files_each).
    ///
    /// # Errors
    ///
    /// [`Error::NotConfigured`] without FTPS on the FTPS route, and whatever
    /// [`FtpsClient::list_directory`] returns there. On the tunnel route, an error from the
    /// listing other than `17` (a [`Error::TunnelReply`] with another `result`, or a transport
    /// failure, which also closes the session).
    pub async fn list_files(&mut self, kind: FileKind) -> Result<FileListing, Error> {
        let mut files = Vec::new();
        let mut capped = false;
        let unavailable = self
            .list_files_each(kind, |file| {
                if files.len() < FTP_MAX_LISTING_ENTRIES {
                    files.push(file);
                } else if !capped {
                    capped = true;
                    log::warn!(
                        "more than {FTP_MAX_LISTING_ENTRIES} {kind:?} files; truncating the listing"
                    );
                }
            })
            .await?;
        Ok(FileListing { files, unavailable })
    }

    /// Lists the printer's files of one kind like [`list_files`](Self::list_files), handing each file to `on_file` as it is listed, and returns the storages that were unavailable.
    ///
    /// Nothing is collected, so the caller decides where files live, and can keep only the ones
    /// it needs. Routes, directories, filters, order and clock reference are `list_files`'. No
    /// entry cap applies; every listed file is delivered.
    ///
    /// # Errors
    ///
    /// As for `list_files`. **Files delivered before an error are not a complete listing;
    /// discard them.** That includes files from `/cache` when listing the card root then fails,
    /// for [`FileKind::Model`], and external files when the tunnel's internal listing then fails.
    pub async fn list_files_each(
        &mut self,
        kind: FileKind,
        mut on_file: impl FnMut(PrinterFile),
    ) -> Result<Vec<StorageKind>, Error> {
        if self.route_through_file_tunnel().await {
            return self.tunnel_list_each(kind, &mut on_file).await;
        }
        let (dirs, keep): (&[&str], fn(&FtpFile) -> bool) = match kind {
            FileKind::Timelapse => (TIMELAPSE_DIRS, |f| !f.is_dir),
            FileKind::Model => (MODEL_DIRS, |f| !f.is_dir && is_model_file(&f.name)),
            FileKind::Video => return Ok(Vec::new()),
        };
        let reference = self.listing_reference().await?;
        let ftps = self.ftps().await?;
        for &dir in dirs {
            ftps.list_directory_each(dir, reference.unwrap_or(NO_REFERENCE), |file| {
                if keep(&file) {
                    on_file(PrinterFile::from_ftps(dir, file, reference.is_some()));
                }
            })
            .await?;
        }
        Ok(Vec::new())
    }

    /// Lists one directory of the card as FTPS serves it, folders included, with no kind on its entries.
    ///
    /// One FTPS `LIST` of exactly `path`: never recursive, never merged with another directory,
    /// the entries always from FTPS (the file tunnel only supplies times, below), and nothing is
    /// filtered by extension. A folder is a
    /// [`FolderEntry::Folder`] with its card path; a file is a [`FolderEntry::File`] holding a
    /// [`PrinterFile`] on [`StorageKind::External`], addressed over FTPS. Pass a folder's
    /// [`path`](FtpsFolder::path) back to list inside it. This is the card as the printer's FTPS
    /// server shows it, not what the printer's screen shows: the screen opens `cache` as a folder
    /// and merges every other folder's files into its root list (`reference/02_ftps.md`
    /// [REF-FTPS-OPS]).
    ///
    /// Works on every model, over port 990, for external storage only; internal storage isn't
    /// served over FTPS. `path` is validated by [`FtpsClient`].
    ///
    /// **Which clock rebuilds a missing year.** As for [`list_files`](Self::list_files): the
    /// host's clock by default, the printer's with
    /// [`with_printer_clock_probe`](Self::with_printer_clock_probe), or a kept reading supplied
    /// with [`set_printer_clock_reading`](Self::set_printer_clock_reading).
    ///
    /// **Times from the file tunnel.** On a tunnel printer with a known card mount, a file the
    /// tunnel also lists gets its Unix-second time ([`FileTime::Unix`]), which supplies the year
    /// and seconds FTPS leaves out. Both are the printer's clock when the file was written, so
    /// this **can't correct a clock that was wrong then**. The tunnel lists only some folders (an
    /// X2D's `type:model` listing returned only `/media/usb0/cache/...`, open-bamboo-networking
    /// `research/09.06-commands.md` §9.6.1), so other files, and every folder, keep their FTPS
    /// time. Any tunnel failure falls back silently to FTPS times. The cost is up to two
    /// `LIST_INFO` requests before the `LIST`, and memory for up to [`FTP_MAX_LISTING_ENTRIES`]
    /// `(path, time)` pairs held during the listing, which is the one thing
    /// [`list_folder_each`](Self::list_folder_each) otherwise avoids.
    ///
    /// Returns at most [`FTP_MAX_LISTING_ENTRIES`] entries. To place a listing's memory yourself,
    /// use [`list_folder_each`](Self::list_folder_each).
    ///
    /// # Errors
    ///
    /// [`Error::NotConfigured`] without FTPS, otherwise whatever [`FtpsClient::list_directory`]
    /// returns, including [`Error::FtpReply`] with code `550` for a folder that isn't there.
    pub async fn list_folder(&mut self, path: &str) -> Result<FolderListing, Error> {
        let mut entries = Vec::new();
        let mut capped = false;
        self.list_folder_each(path, |entry| {
            if entries.len() < FTP_MAX_LISTING_ENTRIES {
                entries.push(entry);
            } else if !capped {
                capped = true;
                log::warn!(
                    "more than {FTP_MAX_LISTING_ENTRIES} entries in {path}; truncating the listing"
                );
            }
        })
        .await?;
        Ok(FolderListing { entries })
    }

    /// Lists one directory like [`list_folder`](Self::list_folder), handing each entry to `on_entry` as it is listed.
    ///
    /// Nothing is collected, so the caller decides where entries live, and can keep only the ones
    /// it needs. Route, clock reference and filters (none) are `list_folder`'s. No entry cap
    /// applies; every listed entry is delivered.
    ///
    /// # Errors
    ///
    /// As for `list_folder`. **Entries delivered before an error are not a complete listing;
    /// discard them.**
    pub async fn list_folder_each(
        &mut self,
        path: &str,
        mut on_entry: impl FnMut(FolderEntry),
    ) -> Result<(), Error> {
        let overlay = self.tunnel_card_times().await;
        let reference = self.listing_reference().await?;
        let has_reference = reference.is_some();
        let ftps = self.ftps().await?;
        ftps.list_directory_each(path, reference.unwrap_or(NO_REFERENCE), |entry| {
            if entry.name == "." || entry.name == ".." {
                return;
            }
            if entry.is_dir {
                on_entry(FolderEntry::Folder(FtpsFolder {
                    modified: ftps_file_time(&entry, has_reference),
                    path: ftps_child_path(path, &entry.name),
                    name: entry.name,
                }));
            } else {
                let mut file = PrinterFile::from_ftps(path, entry, has_reference);
                if let Some((mount, times)) = &overlay {
                    let built = format!("{mount}{}", file.path());
                    if let Ok(i) = times.binary_search_by(|(p, _)| p.as_str().cmp(&built)) {
                        file.modified = FileTime::Unix(times[i].1);
                    }
                }
                on_entry(FolderEntry::File(file));
            }
        })
        .await
    }

    /// The card mount and the tunnel's `(path, Unix time)` pairs for the card's files, sorted by path, or `None` when there is no overlay.
    ///
    /// `None` without a card mount on the model (no tunnel request, no dial) or when the tunnel
    /// isn't usable. Lists [`FileKind::Model`] then [`FileKind::Timelapse`] on external
    /// storage; each failure (a `17` included) is logged at `debug` and skipped, so a failure
    /// never reaches the listing. Files with no path or a time of `0` are left out, and at most
    /// [`FTP_MAX_LISTING_ENTRIES`] pairs are kept.
    async fn tunnel_card_times(&mut self) -> Option<(&'static str, Vec<(String, u64)>)> {
        let mount = self.quirks().card_mount_path()?;
        if !self.route_through_file_tunnel().await {
            return None;
        }
        let mut times: Vec<(String, u64)> = Vec::new();
        let mut capped = false;
        for kind in [FileKind::Model, FileKind::Timelapse] {
            let result = self
                .tunnel_list_files_each(kind, StorageKind::External, |file| {
                    let FileAddress::Tunnel { file } = file.address else {
                        return;
                    };
                    let Some(path) = file.path else { return };
                    if file.time == 0 {
                        return;
                    }
                    if times.len() < FTP_MAX_LISTING_ENTRIES {
                        times.push((path, file.time));
                    } else if !capped {
                        capped = true;
                        log::debug!(
                            "more than {FTP_MAX_LISTING_ENTRIES} tunnel times; ignoring the rest"
                        );
                    }
                })
                .await;
            if let Err(e) = result {
                log::debug!("tunnel {kind:?} times unavailable, using FTPS times: {e}");
            }
        }
        times.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Some((mount, times))
    }

    /// Lists one storage's files of one kind through the file tunnel, as the flat list the printer sent.
    ///
    /// One `LIST_INFO` for `storage`, with the storage label Studio sends for it (none for
    /// external storage, `emmc` for internal models, `internal` for internal timelapses and
    /// videos). `LIST_INFO` takes no path and returns a flat list per storage and type
    /// (BambuStudio `PrinterFileSystem::ListAllFiles`, ha-bambulab `Tcp6000MediaSource.list_files`,
    /// open-bamboo-networking `run_list_info`), so the listing is flat: bambino passes it on as
    /// the printer sent it and never builds folders from the entries' [`path`](PrinterFile::path)s.
    /// Internal storage (H2 series, P2S, X2D) is reachable only this way: FTPS "serves external
    /// storage only" (bambuddy `services/print_storage.py` module doc). Each file carries
    /// [`FileTime::Unix`], or [`FileTime::Unknown`] when the printer gave 0.
    ///
    /// This never falls back to FTPS, and it ignores the memory of an earlier failed tunnel
    /// connect: the call is explicit, so it dials. The session is left open; see the module doc.
    ///
    /// **A storage the printer answers `17` for isn't empty, it isn't there**, and is returned as
    /// [`Error::TunnelReply`] with `result` 17, never as an empty list. An H2C with no USB stick
    /// answers `17` for every label. Match on that error to tell a missing storage from an empty
    /// one; the session stays usable.
    ///
    /// Unverified on hardware: no tunnel printer is available to the project (#637).
    ///
    /// Returns at most [`FTP_MAX_LISTING_ENTRIES`] files. To place a listing's memory yourself,
    /// use [`tunnel_list_files_each`](Self::tunnel_list_files_each).
    ///
    /// # Errors
    ///
    /// - [`Error::ModelMismatch`], without dialing, on a printer that doesn't serve the tunnel
    ///   (see [`Capabilities::file_tunnel_support`](super::Capabilities::file_tunnel_support)).
    /// - [`Error::NotConfigured`] without [`.with_file_tunnel()`](Self::with_file_tunnel), or on a
    ///   client with no ip or access code.
    /// - The connect error, such as [`Error::Network`] or a handshake failure, when the tunnel
    ///   can't be opened.
    /// - [`Error::TunnelReply`] with `result` 17 for a missing storage, or with another `result`
    ///   for a refusal. Neither closes the session.
    /// - A transport failure or a malformed reply, which closes the session; the next tunnel call
    ///   redials.
    pub async fn tunnel_list_files(
        &mut self,
        kind: FileKind,
        storage: StorageKind,
    ) -> Result<Vec<PrinterFile>, Error> {
        let mut files = Vec::new();
        let mut capped = false;
        self.tunnel_list_files_each(kind, storage, |file| {
            if files.len() < FTP_MAX_LISTING_ENTRIES {
                files.push(file);
            } else if !capped {
                capped = true;
                log::warn!(
                    "more than {FTP_MAX_LISTING_ENTRIES} {kind:?} files on {storage:?}; truncating the listing"
                );
            }
        })
        .await?;
        Ok(files)
    }

    /// Lists one storage through the file tunnel like [`tunnel_list_files`](Self::tunnel_list_files), handing each file to `on_file` as it is listed.
    ///
    /// Nothing is collected, so the caller decides where files live, and can keep only the ones
    /// it needs. The request, the flat list, the `17` error and the never-FTPS rule are
    /// `tunnel_list_files`'. No entry cap applies; every listed file is delivered.
    ///
    /// # Errors
    ///
    /// As for `tunnel_list_files`. **Nothing is delivered before an error from the reply**, as
    /// the printer's whole listing arrives in one reply.
    pub async fn tunnel_list_files_each(
        &mut self,
        kind: FileKind,
        storage: StorageKind,
        mut on_file: impl FnMut(PrinterFile),
    ) -> Result<(), Error> {
        let label = tunnel_storage_label(kind, storage);
        let result = match self.file_tunnel().await {
            Ok(mut tunnel) => tunnel.list_files(kind, label).await.map(|files| {
                for file in files {
                    on_file(PrinterFile::from_tunnel(file, storage));
                }
            }),
            Err(e) => Err(e),
        };
        self.settle_file_tunnel(&result).await;
        result
    }

    /// Lists `kind` on the external then the internal storage through the file tunnel, which is already connected, and returns the storages answered `17`.
    pub(super) async fn tunnel_list_each(
        &mut self,
        kind: FileKind,
        on_file: &mut impl FnMut(PrinterFile),
    ) -> Result<Vec<StorageKind>, Error> {
        let mut unavailable = Vec::new();
        for storage in [StorageKind::External, StorageKind::Internal] {
            match self
                .tunnel_list_files_each(kind, storage, &mut *on_file)
                .await
            {
                Ok(()) => {}
                Err(Error::TunnelReply {
                    result: TUNNEL_STORAGE_UNAVAILABLE,
                    ..
                }) => {
                    log::debug!("file tunnel: {storage:?} storage is unavailable (17)");
                    unavailable.push(storage);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(unavailable)
    }

    /// Whether this call goes through the file tunnel, connecting it first; `false` sends it to FTPS.
    ///
    /// The tunnel is chosen when [`file_tunnel_worth_trying`](Self::file_tunnel_worth_trying)
    /// allows. A failed connect is logged, remembered until the next MQTT connection (so a
    /// printer that ignores the tunnel costs its handshake timeout once, not on every call),
    /// and answers `false`.
    pub(super) async fn route_through_file_tunnel(&mut self) -> bool {
        if !self.file_tunnel_worth_trying() {
            return false;
        }
        match self.ensure_file_tunnel().await {
            Ok(()) => true,
            Err(e) => {
                log::debug!("file tunnel unavailable, using FTPS: {e}");
                self.core.file_tunnel_failed_generation = Some(self.core.connection_generation);
                self.disconnect_file_tunnel().await;
                false
            }
        }
    }

    /// Closes the file tunnel session when `result` is an error that may have left it unusable.
    ///
    /// A [`Error::TunnelReply`] is a refusal the printer sent in full and leaves the session
    /// working, also as an [`Error::UploadIncomplete`]'s cause. An [`Error::Cancelled`] is the
    /// caller's stop, which the tunnel client turned into a `TASK_CANCEL` and poisoned itself
    /// only if that couldn't be sent (`ensure_file_tunnel` redials a poisoned one). Any other
    /// error is taken as poisoned, and the next tunnel call redials.
    pub(super) async fn settle_file_tunnel<R>(&mut self, result: &Result<R, Error>) {
        if let Err(e) = result
            && !matches!(
                e.upload_cause(),
                Error::TunnelReply { .. } | Error::Cancelled
            )
        {
            self.disconnect_file_tunnel().await;
        }
    }

    /// Downloads a listed file, passing each read to `sink` in order, and returns its size.
    ///
    /// Over FTPS it is checked against the printer's `SIZE` once the transfer ends. Over the file
    /// tunnel it is checked against the reply's `total` and the final frame's MD5. Either way,
    /// treat what `sink` received as provisional until this returns `Ok`. **An error from `sink`
    /// ends the FTPS session** (see [`FtpsClient::download_file_each`]); the next FTPS call
    /// reconnects. Over the tunnel the transfer is cancelled with `TASK_CANCEL` and the session
    /// is closed with the error, unless the error is [`Error::Cancelled`], which keeps it.
    ///
    /// **The MQTT session stays alive during the transfer.** Between reads this sends the MQTT
    /// keep-alive when one is due and reads the frames already waiting into the buffer
    /// [`poll_telemetry`](Self::poll_telemetry) drains, so telemetry that arrives meanwhile is
    /// delivered by later `poll_telemetry()` calls, in order. It needs a real clock
    /// ([`.with_timer()`](Self::with_timer)) and an MQTT session that is already connected (it
    /// never dials one). A failure of that servicing is logged and does not fail the transfer; a
    /// session it broke is redialed by the next command. Verified over FTPS from an ESP32-C6
    /// against a P1S (#716): a 100 s download kept its session at the control's throughput. The
    /// tunnel route is unverified (#637).
    pub async fn download_file(
        &mut self,
        file: &PrinterFile,
        sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        match &file.address {
            FileAddress::Ftps { path } => {
                self.ensure_ftps().await?;
                let mut hook = MqttService::new(self.mqtt.as_mut(), &self.timer);
                let ftps = self
                    .ftps
                    .as_mut()
                    .expect("ensure_ftps() just verified self.ftps is Some");
                ftps.download_file_each_with(path, sink, &mut hook).await
            }
            FileAddress::Tunnel { file } => {
                self.ensure_file_tunnel().await?;
                let mut hook = MqttService::new(self.mqtt.as_mut(), &self.timer);
                let tunnel = self
                    .file_tunnel
                    .as_mut()
                    .expect("ensure_file_tunnel() just connected the file tunnel");
                let result = tunnel
                    .download_with(&self.timer, file, sink, &mut hook)
                    .await;
                self.settle_file_tunnel(&result).await;
                result
            }
        }
    }

    /// Deletes a listed file. Deleting one that is already gone succeeds.
    ///
    /// Over the file tunnel the printer's `FILE_NO_EXIST` (`10`) counts as gone.
    pub async fn delete_file(&mut self, file: &PrinterFile) -> Result<(), Error> {
        match &file.address {
            FileAddress::Ftps { path } => self.ftps().await?.delete_file(path).await,
            FileAddress::Tunnel { file } => {
                let result = self.file_tunnel().await?.delete_file(file).await;
                self.settle_file_tunnel(&result).await;
                match result {
                    Err(Error::TunnelReply {
                        result: TUNNEL_FILE_NO_EXIST,
                        ..
                    }) => Ok(()),
                    other => other,
                }
            }
        }
    }

    /// Reports which storages the printer has, for offering only those as [`upload_file`](Self::upload_file) targets.
    ///
    /// Internal storage is read from the file tunnel's storage list (`REQUEST_MEDIA_ABILITY`),
    /// the list BambuStudio's send dialog builds its targets from, and is present when the list
    /// holds `emmc`. On a printer that doesn't serve the tunnel nothing is dialed and it is
    /// `false`. Otherwise the tunnel is connected, and the session is left open; see the module
    /// doc. External storage is the cached [`sdcard_status`](Self::sdcard_status); nothing is
    /// asked for it.
    ///
    /// **Nothing is cached here**: each call asks the printer for the storage list again. A
    /// caller that keeps the answer chooses how often to ask. BambuStudio's send dialog asks
    /// each time it opens or changes printer, and ha-bambulab keeps the answer for 300 s and
    /// asks again at the first media operation after that; neither asks on a timer
    /// (`reference/08_file_service.md`, `REQUEST_MEDIA_ABILITY`). The external half needs no
    /// request: it follows the reports [`poll_telemetry()`](Self::poll_telemetry) reads.
    ///
    /// # Errors
    ///
    /// On a printer that serves the file tunnel: [`Error::NotConfigured`] without
    /// [`.with_file_tunnel()`](Self::with_file_tunnel), the tunnel's connect error, and the
    /// storage list's error. There is no FTPS fallback, since FTPS can't see internal storage.
    pub async fn upload_storages(&mut self) -> Result<UploadStorages, Error> {
        let external = self.sdcard_status();
        if !self.capabilities().file_tunnel_support().is_supported() {
            return Ok(UploadStorages {
                external,
                internal: false,
            });
        }
        let labels = match self.file_tunnel().await {
            Ok(mut tunnel) => tunnel.media_ability().await,
            Err(e) => Err(e),
        };
        self.settle_file_tunnel(&labels).await;
        let internal = labels?.iter().any(|label| label == INTERNAL_STORAGE_LABEL);
        Ok(UploadStorages { external, internal })
    }

    /// Uploads a `.3mf` to the printer's storage and returns the file, ready for [`start_print`](Self::start_print).
    ///
    /// `source` is read a chunk at a time, so a file larger than RAM can be sent from a card or
    /// disk: pass a slice, or a file of your own as `&mut file` (see [`UploadSource`]).
    /// [`StorageKind::External`] sends it over FTPS to the card's root as `/<name>`, where Bambu
    /// Studio's LAN send puts it (`reference/02_ftps.md`), on every model.
    /// [`StorageKind::Internal`] sends it over the file tunnel (`FILE_UPLOAD`, storage label
    /// `emmc`), because FTPS can't reach internal storage; it needs
    /// [`.with_file_tunnel()`](Self::with_file_tunnel) and a printer that serves the tunnel
    /// (see [`Capabilities::file_tunnel_support`](super::Capabilities::file_tunnel_support)).
    /// A printer that doesn't, or a client without the tunnel configured, gets
    /// [`Error::NotConfigured`] with nothing dialed. A tunnel that fails to connect is returned
    /// as the error: there is no FTPS fallback for internal storage. The tunnel session is left
    /// open; see the module doc.
    ///
    /// **Internal storage keeps few files.** On an H2C and H2D the printer files an `emmc` upload
    /// in an 8-entry `history/` ring that silently evicts the oldest file when a ninth arrives,
    /// and cuts every path to its basename (`reference/08_file_service.md` §8.4, `FILE_UPLOAD`,
    /// single source). A printer with `fun2` bit 17 clear (an H2C) also can't read the file back
    /// (`FILE_DOWNLOAD` of it answers `2`), so a later
    /// [`read_plate_images`](Self::read_plate_images) or [`start_print`](Self::start_print)'s
    /// model lookup of it fails there; an X2D reads it back. Print it with
    /// [`PrintJobConfig::from_internal_storage`](crate::mqtt::PrintJobConfig::from_internal_storage).
    ///
    /// The returned internal file is found by listing the `emmc` models after the upload and
    /// matching `name`; with exactly one match it is that listing's entry (its `path`, Unix
    /// time and size). When the listing fails or doesn't name the file once, a warning is logged
    /// and the file is returned addressed by name alone, as Studio does without a path: its
    /// `size` is the source's length, its `modified` is [`FileTime::Unknown`], and
    /// [`read_plate_images`](Self::read_plate_images) of it fails (`SUB_FILE` needs a path).
    ///
    /// The FTPS route (external storage) has run against a P1S (#716); the tunnel route (internal
    /// storage) has not (#637).
    ///
    /// **The MQTT session stays alive during the transfer.** Between chunks this sends the MQTT
    /// keep-alive when one is due and reads the frames already waiting into the buffer
    /// [`poll_telemetry`](Self::poll_telemetry) drains, so telemetry that arrives meanwhile is
    /// delivered by later `poll_telemetry()` calls, in order. It needs a real clock
    /// ([`.with_timer()`](Self::with_timer)) and an MQTT session that is already connected (it
    /// never dials one). A failure of that servicing is logged and does not fail the transfer; a
    /// session it broke is redialed by the next command. The printer's wait for the final reply
    /// after the last chunk is not serviced, and neither is the transfer's own setup; on a P1S
    /// that wait took under 2 s. Verified over FTPS from an ESP32-C6 (#716): a 100 s upload kept
    /// its session at the control's throughput. The tunnel route is unverified (#637).
    ///
    /// `name` must be non-empty, hold no `/`, and end in `.3mf`, ignoring case. Only `.3mf`,
    /// because the returned file is a [`FileKind::Model`], which is what
    /// [`list_files`](Self::list_files)`(FileKind::Model)` lists. A name that fails is
    /// [`Error::InvalidArgument`], with nothing sent. The file is overwritten if it exists.
    ///
    /// **Nothing is ever deleted after a failure**, on either storage, as no upstream client
    /// does outside its own cancel (`reference/02_ftps.md` [REF-FTPS-PARTIAL-UPLOAD], #766). A
    /// failure after the printer accepted the upload is [`Error::UploadIncomplete`]: a file may
    /// remain under `name` (partial, or even complete when the final reply was lost), and
    /// `may_have_replaced` says whether an earlier file of that name may be gone. A cancel, by
    /// returning an error from [`UploadSource::read_at`], is one of these. To remove what is
    /// left, list the storage and call [`delete_file`](Self::delete_file). A failure before
    /// the printer accepted the upload is returned unwrapped, and its storage is unchanged.
    ///
    /// To print it, build a
    /// [`PrintJobConfig`](crate::mqtt::PrintJobConfig) whose `job_filename` is `file.name`
    /// (`PrintJobConfig::new`'s first argument; a card-root file is its bare name) and call
    /// [`start_print`](Self::start_print).
    ///
    /// The upload is checked against the printer's `SIZE` once it ends
    /// ([`FtpsClient::upload_from`]). The returned `modified` is the printer's `MDTM` reading, to
    /// the second, or [`FileTime::Unknown`] when the firmware has no `MDTM` or the query fails
    /// after the file was stored.
    ///
    /// **A source error ends the FTPS session**: the transfer is left half written, so the
    /// session is dropped, and the next FTPS call reconnects. A source that returns no bytes
    /// before its length is [`Error::InvalidArgument`], with the same effect.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for a bad `name`, or for an external upload whose source is over
    /// [`MAX_TRANSFER_BYTES`](crate::ftps::MAX_TRANSFER_BYTES), [`Error::NotConfigured`] for
    /// external storage without FTPS and for internal storage without a file tunnel to use
    /// (above), and whatever [`FtpsClient::upload_from`] (external) or
    /// [`FileTunnelClient::upload`](crate::file_tunnel::FileTunnelClient::upload) (internal)
    /// returns (wrapped in [`Error::UploadIncomplete`] once the printer accepted the upload;
    /// [`Error::upload_cause`] unwraps it), and the tunnel's connect error.
    ///
    /// [`Error::ModelMismatch`] under [`ModelCheck::Enforce`] when the file's `printer_model_id`
    /// isn't one this printer accepts
    /// ([`ModelQuirks::accepts_sliced_for`](crate::quirks::ModelQuirks::accepts_sliced_for)), or
    /// it records none. Nothing is sent. An A1 file started on a P1S drove the carriage into the
    /// frame (#657). [`Error::NotSliced`] under [`ModelCheck::Enforce`] for an unsliced project,
    /// with nothing sent. Other errors from reading the file's `slice_info.config`
    /// ([`read_sliced_for`]) also refuse the upload: a file that can't be read can't be checked.
    /// [`ModelCheck::Skip`] sends the file anyway.
    ///
    /// The file's id comes back as [`PrinterFile::sliced_for`]; pass it to
    /// [`PrintJobConfig::sliced_for`](crate::mqtt::PrintJobConfig::sliced_for).
    pub async fn upload_file(
        &mut self,
        storage: StorageKind,
        name: &str,
        mut source: impl UploadSource,
        model_check: ModelCheck,
    ) -> Result<PrinterFile, Error> {
        if name.is_empty() || name.contains('/') || !is_model_file(name) {
            return Err(Error::InvalidArgument(
                format!("upload name {name:?} must be a bare, non-empty .3mf file name").into(),
            ));
        }
        let sliced_for = match model_check {
            ModelCheck::Enforce => {
                let id = read_sliced_for(&mut source).await?;
                refuse_unaccepted_model(
                    self.core.identity.model,
                    id.as_deref(),
                    "ModelCheck::Skip",
                )?;
                id
            }
            ModelCheck::Skip => match read_sliced_for(&mut source).await {
                Ok(id) => id,
                Err(e) => {
                    log::debug!("upload_file: {name} sent unchecked and its model is unread: {e}");
                    None
                }
            },
        };
        let size = source.len();
        if storage == StorageKind::Internal {
            let mut file = self.upload_internal(name, size, source).await?;
            file.sliced_for = sliced_for;
            return Ok(file);
        }
        let path = format!("/{name}");
        self.ensure_ftps().await?;
        let ftps = self
            .ftps
            .as_mut()
            .expect("ensure_ftps() just verified self.ftps is Some");
        {
            let mut hook = MqttService::new(self.mqtt.as_mut(), &self.timer);
            ftps.upload_from_with(&path, source, &mut hook).await?;
        }
        let modified = match ftps.modification_time(&path).await {
            Ok(Some(at)) => FileTime::Calendar {
                at,
                year_inferred: false,
            },
            Ok(None) => FileTime::Unknown,
            Err(e) => {
                log::warn!("uploaded {path}, but its MDTM failed: {e}");
                FileTime::Unknown
            }
        };
        Ok(PrinterFile {
            name: String::from(name),
            size,
            modified,
            storage: StorageKind::External,
            sliced_for,
            address: FileAddress::Ftps { path },
        })
    }

    /// Uploads to internal storage over the file tunnel and finds the stored file, as [`upload_file`](Self::upload_file) describes.
    async fn upload_internal(
        &mut self,
        name: &str,
        size: u64,
        source: impl UploadSource,
    ) -> Result<PrinterFile, Error> {
        if !self.capabilities().file_tunnel_support().is_supported() {
            return Err(Error::NotConfigured(
                "this printer has no internal storage reachable over LAN: it doesn't serve the \
                 port-6000 file tunnel"
                    .into(),
            ));
        }
        let uploaded = match self.ensure_file_tunnel().await {
            Ok(()) => {
                let mut hook = MqttService::new(self.mqtt.as_mut(), &self.timer);
                let tunnel = self
                    .file_tunnel
                    .as_mut()
                    .expect("ensure_file_tunnel() just connected the file tunnel");
                tunnel
                    .upload_with(&self.timer, INTERNAL_STORAGE_LABEL, name, source, &mut hook)
                    .await
            }
            Err(e) => Err(e),
        };
        self.settle_file_tunnel(&uploaded).await;
        uploaded?;
        let listing = match self.file_tunnel().await {
            Ok(mut tunnel) => {
                tunnel
                    .list_files(FileKind::Model, Some(INTERNAL_STORAGE_LABEL))
                    .await
            }
            Err(e) => Err(e),
        };
        self.settle_file_tunnel(&listing).await;
        let found = match listing {
            Ok(files) => {
                let mut named = files.into_iter().filter(|f| f.name == name);
                match (named.next(), named.next()) {
                    (Some(file), None) => Some(file),
                    (found, _) => {
                        log::warn!(
                            "uploaded {name} to internal storage, but the listing {} it; \
                             returning it addressed by name",
                            if found.is_some() {
                                "names it more than once for"
                            } else {
                                "doesn't list"
                            }
                        );
                        None
                    }
                }
            }
            Err(e) => {
                log::warn!(
                    "uploaded {name} to internal storage, but listing it failed ({e}); \
                     returning it addressed by name"
                );
                None
            }
        };
        let file = found.unwrap_or_else(|| TunnelFile {
            name: String::from(name),
            path: None,
            time: 0,
            size,
            storage: Some(String::from(INTERNAL_STORAGE_LABEL)),
        });
        Ok(PrinterFile::from_tunnel(file, StorageKind::Internal))
    }

    /// Reads a listed file's cover image, passing each read to `sink`, and returns its size, or `None` when it has none.
    ///
    /// Over FTPS the cover is `thumbnail/<video name without extension>.jpg` beside the video,
    /// as ha-bambulab's `_download_timelapse_thumbnail` reads it (P1S: one `.jpg` per `.avi`).
    /// Over the file tunnel it is the video's `#thumbnail` member, one `SUB_FILE` request as
    /// BambuStudio's `UpdateFocusThumbnail2` reads it, so it needs the `path` the listing gave;
    /// any file but a `.3mf` can have one. A file is tried by its name alone, so a file with no
    /// cover is a request that answers `None`. A `.3mf` returns `None` without a request: a
    /// print file's images are inside it.
    ///
    /// Over FTPS, a cover the printer refuses with `550` before sending anything is `None`; FTPS
    /// can't tell a missing file from an unreadable one. A `550` after bytes reached `sink`
    /// (from the closing `SIZE` check) is an error, not `None`. The read and its `sink` behave as
    /// [`download_file`](Self::download_file)'s. Over the tunnel the member is read whole (the
    /// printer answers no raw reply over 262 144 bytes) and handed to `sink` in one piece; a
    /// missing member is `None`, and an error from `sink` is returned with the session left
    /// working.
    pub async fn read_thumbnail(
        &mut self,
        file: &PrinterFile,
        mut sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<Option<u64>, Error> {
        if is_model_file(&file.name) {
            return Ok(None);
        }
        match &file.address {
            FileAddress::Tunnel { file: tunnel_file } => {
                let read = match self.file_tunnel().await {
                    Ok(mut tunnel) => {
                        tunnel
                            .read_file_member(
                                tunnel_file,
                                TUNNEL_THUMBNAIL_MEMBER,
                                TUNNEL_SUB_FILE_MAX_BYTES,
                            )
                            .await
                    }
                    Err(e) => Err(e),
                };
                self.settle_file_tunnel(&read).await;
                match read? {
                    None => Ok(None),
                    Some(bytes) => {
                        sink(&bytes)?;
                        Ok(Some(bytes.len() as u64))
                    }
                }
            }
            FileAddress::Ftps { path } => {
                if let Some(size) = self
                    .card_thumbnail_over_tunnel(file, path, &mut sink)
                    .await?
                {
                    return Ok(Some(size));
                }
                let cover = ftps_thumbnail_path(path);
                let mut delivered = false;
                let read = self
                    .ftps()
                    .await?
                    .download_file_each(&cover, |chunk| {
                        delivered = true;
                        sink(chunk)
                    })
                    .await;
                match read {
                    Ok(size) => Ok(Some(size)),
                    Err(Error::FtpReply {
                        code: FTP_FILE_NOT_FOUND,
                        ..
                    }) if !delivered => Ok(None),
                    Err(e) => Err(e),
                }
            }
        }
    }

    /// Reads a print file's `.3mf` once and returns the parts `options` asks for, keeping them in `buf`.
    ///
    /// One call replaces the separate reads a print dialog would make: the plates that hold
    /// G-code, each plate's filaments and the model the file was sliced for
    /// ([`ProjectRead::plate_filaments`], [`ProjectRead::sliced_for`]), each plate's bed type
    /// ([`ProjectRead::bed_type`]) and plate images ([`ProjectRead::image`]). See
    /// [`ProjectReadOptions`] and [`read_print_dialog`](Self::read_print_dialog). Only a
    /// `.3mf` file (by name) has them; any other file is [`Error::InvalidArgument`], and
    /// options that ask for nothing return an empty result without a request.
    ///
    /// **`buf` is the caller's memory for everything this keeps.** Each kept member
    /// (`slice_info.config`, `model_settings.config` for the bed types, every image) is written
    /// into it one after another, each contiguous, and the returned [`ProjectRead`] borrows
    /// them; the small G-code plate list is the only part held on the heap. Size it from what
    /// the members measured (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]):
    ///
    /// - **Bed types** cost `model_settings.config` (about 16 KB, kept) and a transient 32 KiB.
    ///   `project_settings.config` (about 64 KB inflated) is not kept: its `curr_bed_type` is
    ///   scanned out as it inflates, in a 32 KiB window borrowed from the end of `buf` and
    ///   released when the member ends, so the members after it reuse the space. `buf` must be
    ///   able to hold that window beside what is kept so far, or the read is
    ///   [`Error::InvalidArgument`] naming `Metadata/project_settings.config`.
    /// - **`slice_info.config`** a few KB per plate.
    /// - **Images**, per kind and plate: `plate_<N>.png` (512×512) about 15 KB,
    ///   `plate_<N>_small.png` (128×128) about 3 KB, from the measured offsets (`plate_1.png` at
    ///   286, `plate_1_small.png` at 14924, `plate_no_light_1.png` at 17986). All of a plate's
    ///   front images come to 35 to 40 KB.
    ///
    /// A member that doesn't fit what is left of `buf` is [`Error::InvalidArgument`] naming it,
    /// whether it is stored or inflated, its size when known, and the room left out of the
    /// whole buffer. Each member also has its own cap: 2 MiB for `slice_info.config`, 1 MiB for
    /// each of the others. [`ProjectRead::into_owned`] copies the result out of `buf` for a
    /// caller that keeps it.
    ///
    /// **Over FTPS the file is read once, from the front, and the transfer stops as soon as the
    /// last wanted part is settled** (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]). A read of
    /// plates and images alone stops in the file's front section, about 50 KB. Images are
    /// settled at the first entry that isn't in the front section, so a project with no G-code
    /// stops before its meshes; **the G-code list is settled only at the first plate G-code, or
    /// at the first member the slicers write after the G-code step** (`model_settings.config`),
    /// so a file that holds none is read past its meshes, which come first: about the whole
    /// file (#775). A file another tool rewrote is read to its end for the list (#776). The
    /// sliced-for model, and for a file with one
    /// plate of G-code its filaments and bed type, are answered by members before the G-code
    /// ([`ProjectReadOptions::sliced_for`], [`ProjectReadOptions::plate_filaments`],
    /// [`ProjectReadOptions::bed_types`]), so such a read also stops at the first G-code. Anything
    /// the front can't answer, and `slice_info.config` itself, costs about a whole download of a
    /// file that is mostly G-code, because the slicers write those members after it and FTPS has
    /// no `REST`. On a printer with more than one nozzle the plate filaments always come from
    /// `slice_info.config`, which alone records their nozzle assignment. The bytes are parsed as they arrive
    /// and only the wanted members are kept. The MQTT session stays alive meanwhile, as in
    /// [`download_file`](Self::download_file) (`.claude/rules/transfer-keepalive.md`). **Once the
    /// last wanted part is in, the transfer is stopped, which ends the FTPS session** (see
    /// [`FtpsClient::download_file_each`]); the next FTPS call reconnects. A read that runs to
    /// the end of the file keeps the session.
    ///
    /// **Over the file tunnel** each named member is read alone with `SUB_FILE`, one request per
    /// member (a failing entry ends a multi-entry request), so it is quick. The list of plates
    /// with G-code, and images of every plate, have no `SUB_FILE` source: the file is
    /// downloaded from the start into the same parser an FTPS read uses, and the rest is
    /// cancelled (`TASK_CANCEL`, which leaves the session working) once they are settled, on
    /// the rules above. The MQTT session is serviced between fragments. The file must carry the
    /// `path` its listing gave. The session is settled as for other tunnel calls. **The tunnel
    /// routes are unverified on hardware (#637).**
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidArgument`] for a file that isn't a [`FileKind::Model`], or a member
    ///   over its cap or what is left of `buf` (the message names it and its size when the
    ///   header gives one).
    /// - [`Error::NotSliced`] for an archive with no `slice_info.config` when it was asked for.
    /// - [`Error::ProtocolViolation`] for bytes that aren't a `.3mf` this reader follows, a
    ///   member that fails its size or CRC-32, or a `slice_info.config` that isn't UTF-8.
    /// - Whatever connecting FTPS returns, and the transfer's own errors.
    pub async fn read_project<'b>(
        &mut self,
        file: &PrinterFile,
        options: &ProjectReadOptions,
        buf: &'b mut [u8],
    ) -> Result<ProjectRead<'b>, Error> {
        self.read_project_into(file, options, SliceArena::new(buf), &mut no_progress)
            .await
    }

    /// [`read_project`](Self::read_project) that reports how far the read has got, and that its caller can stop.
    ///
    /// `progress` is called with the bytes of the file read so far after each chunk of the
    /// transfer: each read over FTPS, each fragment of the file tunnel's front download. It runs
    /// on the reading task between chunks, so it is also where a caller on that task updates an
    /// elapsed time or a progress bar, or checks a Cancel flag another task sets. Return
    /// [`ControlFlow::Break`] to stop. Over the file tunnel the members read alone with
    /// `SUB_FILE` are quick and are not reported. A read that needs no transfer never calls it.
    ///
    /// **A stopped read returns [`Error::Cancelled`], and the client stays usable.** Over FTPS
    /// the transfer is stopped with an RST, as when the read settles early, which ends the FTPS
    /// session: the next FTPS call reconnects (`src/ftps/CLAUDE.md`). Over the file tunnel the
    /// rest of the download is cancelled with `TASK_CANCEL`, which leaves the session working.
    /// Nothing is kept.
    ///
    /// **Stop a read this way, not by dropping its future.** A future dropped mid-transfer can
    /// leave the FTPS session waiting for a reply it will misread, or the tunnel with frames
    /// of the abandoned download in flight, and neither is recorded for the next call to
    /// recover from.
    ///
    /// # Errors
    ///
    /// As [`read_project`](Self::read_project), and [`Error::Cancelled`] when `progress` stopped it.
    pub async fn read_project_with_progress<'b>(
        &mut self,
        file: &PrinterFile,
        options: &ProjectReadOptions,
        buf: &'b mut [u8],
        mut progress: impl FnMut(u64) -> ControlFlow<()>,
    ) -> Result<ProjectRead<'b>, Error> {
        self.read_project_into(file, options, SliceArena::new(buf), &mut progress)
            .await
    }

    /// [`read_project`](Self::read_project) keeping the members in any [`Arena`], reporting to `progress` as [`read_project_with_progress`](Self::read_project_with_progress) does.
    pub(super) async fn read_project_into<'b, A: Arena<'b>>(
        &mut self,
        file: &PrinterFile,
        options: &ProjectReadOptions,
        arena: A,
        progress: &mut impl FnMut(u64) -> ControlFlow<()>,
    ) -> Result<ProjectRead<'b>, Error> {
        if !is_model_file(&file.name) {
            return Err(Error::InvalidArgument(
                "read_project reads a print file (a .3mf name)".into(),
            ));
        }
        if options.is_empty() {
            return Ok(ProjectRead::empty());
        }
        // The front lists no filament_maps or nozzle groups, which a printer with two nozzles or
        // a rack needs for its mapping, so its plate filaments come from slice_info.config.
        let options = &ProjectReadOptions {
            multi_nozzle: self.quirks().physical_nozzle_count() > 1,
            ..options.clone()
        };
        match &file.address {
            FileAddress::Ftps { path } => {
                if let Some(built) = self.tunnel_address_of_card_file(file, path).await
                    && self.card_file_exists_on_tunnel(&built).await
                {
                    // The file is confirmed, so an error here is returned: the arena may be
                    // partly used, and the read may have run.
                    return self
                        .read_project_through_tunnel(&built, options, arena, progress)
                        .await;
                }
                self.read_project_over_ftps(path, options, arena, progress)
                    .await
            }
            FileAddress::Tunnel { file: tunnel_file } => {
                self.read_project_through_tunnel(tunnel_file, options, arena, progress)
                    .await
            }
        }
    }

    /// Reads what a print dialog needs from a print file's `.3mf` in one pass: [`read_project`](Self::read_project) with [`ProjectReadOptions::print_dialog`].
    ///
    /// The plates with G-code, the model the file was sliced for, per-plate filaments, each
    /// plate's bed type, and every plate's `plate_<N>_small.png`, kept in `buf`. Over FTPS a file
    /// with one plate of G-code, sliced for a model a supported row names, is read only up to its
    /// first G-code, a few hundred KB however long the file; a file with several plates costs
    /// about a whole download, for `slice_info.config` (#770, `reference/02_ftps.md`, "What else
    /// the front holds").
    ///
    /// **Sizing `buf`:** the scanned members cost a transient 32 KiB (the window
    /// `project_settings.config` and `plate_<N>.json` are inflated through; neither is kept);
    /// a multi-plate file adds `model_settings.config` (about 16 KB) and `slice_info.config` (a
    /// few KB per plate); the images about 3 KB per plate for the default
    /// `plate_<N>_small.png` (128×128), against about 15 KB for `plate_<N>.png` (512×512)
    /// (offsets in `reference/02_ftps.md` [REF-FTPS-3MF-FRONT]). The small kind is the default
    /// because a C6 with MQTT and FTPS open had about 85 KB to spare in the measured run, which
    /// the larger images of a 3-plate file don't fit. For other kinds, chain
    /// [`ProjectReadOptions::images`] onto [`ProjectReadOptions::print_dialog`] (it replaces the
    /// default) and pass the result to [`read_project`](Self::read_project);
    /// `ImageKinds::NONE` asks for no images.
    ///
    /// # Errors
    ///
    /// As [`read_project`](Self::read_project).
    pub async fn read_print_dialog<'b>(
        &mut self,
        file: &PrinterFile,
        buf: &'b mut [u8],
    ) -> Result<ProjectRead<'b>, Error> {
        self.read_project(file, &ProjectReadOptions::print_dialog(), buf)
            .await
    }

    /// Lists the plates a print file's `.3mf` holds G-code for.
    ///
    /// [`read_project`](Self::read_project) of the G-code plates alone, which keeps nothing in a
    /// buffer: the plates are in archive order, an empty list means the file holds no G-code, and
    /// a file that isn't a `.3mf` returns an empty list without a request. To get a plate's
    /// images from the same read, call [`read_plate_images`](Self::read_plate_images) with
    /// `None` instead: it carries this list.
    ///
    /// One FTPS read, which stops in the file's front section (about 50 KB) and so ends the
    /// session; a file with no G-code is read past its meshes to `model_settings.config`, the
    /// first member written after the G-code step, which is about the whole file. See
    /// [`read_project`](Self::read_project).
    ///
    /// # Errors
    ///
    /// As [`read_project`](Self::read_project).
    pub async fn read_gcode_plates(&mut self, file: &PrinterFile) -> Result<Vec<u32>, Error> {
        if !is_model_file(&file.name) {
            return Ok(Vec::new());
        }
        // The list is the only part kept, and it is on the heap: nothing goes in the arena.
        let read = self
            .read_project_into(
                file,
                &ProjectReadOptions::default().gcode_plates(),
                SliceArena::new(&mut []),
                &mut no_progress,
            )
            .await?;
        Ok(read.gcode_plates.unwrap_or_default())
    }

    /// Reads a print file's `Metadata/slice_info.config`, inflated, into `buf` and returns it as text.
    ///
    /// [`read_project`](Self::read_project) of `slice_info.config` alone; see it for the cost
    /// over FTPS (about a whole download) and the file tunnel. A few KB per plate. The text is
    /// what [`parse_sliced_for`](crate::ftps::project::parse_sliced_for) and
    /// [`parse_slice_info`](crate::ftps::project::parse_slice_info) take, or ask the
    /// [`ProjectRead`] of a read that wants more than this.
    ///
    /// # Errors
    ///
    /// As [`read_project`](Self::read_project): a file that isn't a `.3mf`, or a
    /// `slice_info.config` that doesn't fit `buf`, is [`Error::InvalidArgument`]; a file with no
    /// `slice_info.config` is [`Error::NotSliced`].
    pub async fn read_slice_info<'b>(
        &mut self,
        file: &PrinterFile,
        buf: &'b mut [u8],
    ) -> Result<&'b str, Error> {
        if buf.is_empty() {
            return Err(Error::InvalidArgument(
                "read_slice_info needs a non-empty buffer".into(),
            ));
        }
        let read = self
            .read_project(file, &ProjectReadOptions::default().slice_info(), buf)
            .await?;
        read.borrowed_slice_info().ok_or_else(no_slice_info)
    }

    /// Streams the file at `path` over FTPS until every part `options` asks for is settled, then stops the transfer.
    ///
    /// The members are kept in `arena`. The stop ends the FTPS session (`src/ftps/CLAUDE.md`); a
    /// file that ends first keeps it. The MQTT session is serviced between reads
    /// (`.claude/rules/transfer-keepalive.md`), and `progress` is told after each (see
    /// [`project_sink`]).
    pub(super) async fn read_project_over_ftps<'b, A: Arena<'b>>(
        &mut self,
        path: &str,
        options: &ProjectReadOptions,
        arena: A,
        progress: &mut impl FnMut(u64) -> ControlFlow<()>,
    ) -> Result<ProjectRead<'b>, Error> {
        self.ensure_ftps().await?;
        let mut hook = MqttService::new(self.mqtt.as_mut(), &self.timer);
        let ftps = self
            .ftps
            .as_mut()
            .expect("ensure_ftps() just verified self.ftps is Some");
        let mut stream = ProjectStream::new(options, arena);
        let mut fed = 0;
        let read = ftps
            .download_file_each_with(
                path,
                |chunk| project_sink(&mut stream, &mut fed, progress, chunk),
                &mut hook,
            )
            .await;
        match read {
            Ok(_) => {}
            // The sink's stop once everything wanted is in is the success path, not a failure.
            Err(_) if stream.is_complete() => {}
            Err(e) => return Err(e),
        }
        let (parts, arena) = stream.finish()?;
        ProjectRead::from_parts(options, parts, arena)
    }

    /// Reads the parts `options` asks for of a tunnel `.3mf` into `arena`, closing the session on a failure.
    ///
    /// The MQTT session is serviced between the fragments of the front download, as
    /// [`download_file`](Self::download_file) does.
    async fn read_project_through_tunnel<'b, A: Arena<'b>>(
        &mut self,
        file: &TunnelFile,
        options: &ProjectReadOptions,
        arena: A,
        progress: &mut impl FnMut(u64) -> ControlFlow<()>,
    ) -> Result<ProjectRead<'b>, Error> {
        let read = match self.ensure_file_tunnel().await {
            Ok(()) => {
                let mut hook = MqttService::new(self.mqtt.as_mut(), &self.timer);
                let mut tunnel = FileTunnel {
                    client: self
                        .file_tunnel
                        .as_mut()
                        .expect("ensure_file_tunnel() just connected the file tunnel"),
                    timer: &self.timer,
                };
                project_over_tunnel(&mut tunnel, file, options, &mut hook, progress, arena).await
            }
            Err(e) => Err(e),
        };
        self.settle_file_tunnel(&read).await;
        read
    }

    /// Reads one plate's image, thumbnail and pick image from the front of a print file's `.3mf` into `buf`.
    ///
    /// `Some(n)` reads plate `n`'s images. `None` takes the plate from the file's own list of
    /// plate G-code when it holds G-code for exactly one plate, and otherwise returns no plate
    /// and no images: the images of a guessed plate would look right and be wrong. With `None`
    /// the result also carries that list ([`PlateImages::gcode_plates`]). Either way the
    /// plate is never taken from the running job: for its images, use
    /// [`read_running_job_images`](Self::read_running_job_images).
    ///
    /// Only a `.3mf` file (by name) has plate images; any other file returns none without a
    /// request.
    ///
    /// A thin wrapper over [`read_project`](Self::read_project): `Some(n)` asks for plate `n`'s
    /// three images, `None` for the G-code plates and the three images of **every** plate, and
    /// returns the one plate's. **`buf` holds what the read kept: about 15 KB per image, so
    /// `Some(n)` needs about 50 KB, and `None` needs the whole front's images, 35 to 40 KB per
    /// plate of the file.** One FTPS read, which stops in the file's front section (about
    /// 50 KB) and so ends the session. Over the file tunnel `Some(n)` makes three `SUB_FILE`
    /// requests (one per image, the path being `<file path>#Metadata/plate_<N>.png` and so
    /// on), and a file with no listed `path` (one [`upload_file`](Self::upload_file) returned
    /// addressed by name) can't be read this way. `None` has no `SUB_FILE` source for the
    /// G-code plate list, so the file's front is downloaded and the rest cancelled
    /// (`TASK_CANCEL`, which leaves the session working).
    ///
    /// # Errors
    ///
    /// As [`read_project`](Self::read_project); a plate's images that don't fit `buf` are
    /// [`Error::InvalidArgument`].
    pub async fn read_plate_images<'b>(
        &mut self,
        file: &PrinterFile,
        plate: Option<u32>,
        buf: &'b mut [u8],
    ) -> Result<PlateImages<'b>, Error> {
        if !is_model_file(&file.name) {
            return Ok(PlateImages::NONE);
        }
        let Some(plate) = plate else {
            let mut read = self
                .read_project(
                    file,
                    &ProjectReadOptions::default()
                        .gcode_plates()
                        .images(PlateSelection::All, PLATE_IMAGE_KINDS),
                    buf,
                )
                .await?;
            let gcode_plates = read.gcode_plates.take().unwrap_or_default();
            let [plate] = gcode_plates.as_slice() else {
                return Ok(PlateImages {
                    gcode_plates: Some(gcode_plates),
                    ..PlateImages::NONE
                });
            };
            let plate = *plate;
            return Ok(PlateImages {
                plate: Some(plate),
                from_file: true,
                plate_image: read.borrowed_image(plate, ImageKind::Plate),
                small_image: read.borrowed_image(plate, ImageKind::Small),
                pick_image: read.borrowed_image(plate, ImageKind::Pick),
                gcode_plates: Some(gcode_plates),
            });
        };
        let read = self
            .read_project(
                file,
                &ProjectReadOptions::default()
                    .images(PlateSelection::Only(vec![plate]), PLATE_IMAGE_KINDS),
                buf,
            )
            .await?;
        Ok(PlateImages {
            plate: Some(plate),
            from_file: false,
            plate_image: read.borrowed_image(plate, ImageKind::Plate),
            small_image: read.borrowed_image(plate, ImageKind::Small),
            pick_image: read.borrowed_image(plate, ImageKind::Pick),
            gcode_plates: None,
        })
    }

    /// The printer's clock as this FTPS session's probe read it, or `None` when it hasn't.
    ///
    /// Call it after a [`list_files`](Self::list_files) or
    /// [`list_files_each`](Self::list_files_each) with
    /// [`with_printer_clock_probe`](Self::with_printer_clock_probe) on, and keep the result to
    /// hand back with [`set_printer_clock_reading`](Self::set_printer_clock_reading): the
    /// reading here ends with the session, and a stopped read ends one. `None` without an FTPS
    /// session, on one that has ended, before the probe ran, when it failed, and when a supplied
    /// reading made it unnecessary. See [`PrinterClockReading`] for when a kept one is valid.
    #[must_use]
    pub fn printer_clock_reading(&self) -> Option<PrinterClockReading> {
        let ftps = self.ftps.as_ref().filter(|ftps| !ftps.is_poisoned())?;
        match ftps.printer_clock {
            PrinterClockProbe::Read { at, read_at_ms } => {
                Some(PrinterClockReading { at, read_at_ms })
            }
            PrinterClockProbe::NotRun | PrinterClockProbe::Failed => None,
        }
    }

    /// Has FTPS listings rebuild missing years against `reading`, advanced to now, instead of probing or using the host's clock; `None` clears it.
    ///
    /// Takes precedence over [`with_printer_clock_probe`](Self::with_printer_clock_probe): with a
    /// reading set, no listing probes, so nothing is written to the card. Kept across FTPS
    /// sessions until replaced, cleared, or the client is given a new FTPS timer.
    ///
    /// **You own the reboot rule.** The printer's clock restarts on every boot, so clear the
    /// reading when the printer may have rebooted, or listings rebuild years against a stale
    /// clock with no sign of it. See [`PrinterClockReading`], which also says which client a
    /// reading is valid on. A reading that is later than this client's FTPS timer, so taken on
    /// another timer, is logged, cleared and not used.
    pub fn set_printer_clock_reading(&mut self, reading: Option<PrinterClockReading>) {
        self.core.ftps_clock_reading = reading;
    }

    /// The reference clock an FTPS listing rebuilds missing years against, or `None` for none.
    async fn listing_reference(&mut self) -> Result<Option<CurrentDateTime>, Error> {
        if let Some(reading) = self.core.ftps_clock_reading {
            if let Some(reference) = reading.now(self.ftps().await?.timer()) {
                return Ok(Some(reference));
            }
            log::warn!(
                "Supplied printer clock reading is later than this client's FTPS timer, so it was taken on another timer; clearing it"
            );
            self.core.ftps_clock_reading = None;
        }
        if !self.core.ftps_clock_probe {
            return Ok(host_clock());
        }
        let ftps = self.ftps().await?;
        if ftps.printer_clock == PrinterClockProbe::NotRun {
            ftps.printer_clock = probe_printer_clock(ftps).await;
            if ftps.is_poisoned() {
                // The probe ended the session. List on a fresh one, without probing it again:
                // a printer whose session the probe breaks would otherwise never list.
                self.ftps().await?.printer_clock = PrinterClockProbe::Failed;
            }
        }
        let ftps = self.ftps().await?;
        Ok(match ftps.printer_clock {
            PrinterClockProbe::Read { at, read_at_ms } => PrinterClockReading { at, read_at_ms }
                .now(ftps.timer())
                .or_else(host_clock),
            PrinterClockProbe::NotRun | PrinterClockProbe::Failed => host_clock(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::PrintJobConfig;

    fn tunnel_model(path: Option<&str>, storage: StorageKind) -> PrinterFile {
        let file = TunnelFile {
            name: String::from("x.gcode.3mf"),
            path: path.map(String::from),
            time: 0,
            size: 1,
            storage: None,
        };
        PrinterFile::from_tunnel(file, storage)
    }

    fn ftps_model(path: &str) -> PrinterFile {
        PrinterFile::from_ftps_path(String::from(path), 1, FileTime::Unknown)
    }

    /// The start command `for_file` gives a file on a P1S: its `file` and `url`.
    fn start_of(file: &PrinterFile) -> (String, String) {
        use crate::models::PrinterModel;
        use crate::mqtt::{PrintJobConfig, ProjectFileRequest};
        let config = PrintJobConfig::for_file(file, "Metadata/plate_1.gcode").unwrap();
        let request = ProjectFileRequest::from_config(&config, 1u64, PrinterModel::P1S);
        (request.print.file, request.print.url)
    }

    #[test]
    fn upload_storages_accept_external_storage_only_in_normal_state() {
        let with = |external| UploadStorages {
            external,
            internal: false,
        };
        assert!(with(Some(SdcardState::Normal)).accepts(StorageKind::External));
        for external in [
            None,
            Some(SdcardState::NoSdcard),
            Some(SdcardState::Abnormal),
            Some(SdcardState::ReadOnly),
        ] {
            assert!(
                !with(external).accepts(StorageKind::External),
                "{external:?}"
            );
            assert!(
                !with(external).accepts(StorageKind::Internal),
                "{external:?}"
            );
        }
        let internal = UploadStorages {
            external: None,
            internal: true,
        };
        assert!(internal.accepts(StorageKind::Internal));
    }

    #[test]
    fn for_file_sends_an_ftps_listed_path_under_the_card_mount() {
        // #765: a P1S starts these; `ftp://cache/x.3mf` reaches only the card root.
        let (file, url) = start_of(&ftps_model("/cache/x.3mf"));
        assert_eq!(
            (file.as_str(), url.as_str()),
            ("x.3mf", "file:///sdcard/cache/x.3mf")
        );
        let (file, url) = start_of(&ftps_model("/x.3mf"));
        assert_eq!(
            (file.as_str(), url.as_str()),
            ("x.3mf", "file:///sdcard/x.3mf")
        );
        let config = PrintJobConfig::for_file(&ftps_model("/cache/x.3mf"), "p").unwrap();
        assert_eq!(config.file_location, JobFileLocation::CardPath);
        assert_eq!(config.job_filename, "/cache/x.3mf");
    }

    #[test]
    fn for_file_sends_a_tunnel_listed_path_as_a_file_url() {
        let card = tunnel_model(Some("/media/usb0/cache/x.gcode.3mf"), StorageKind::External);
        let (file, url) = start_of(&card);
        assert_eq!(file, "x.gcode.3mf");
        assert_eq!(url, "file:///media/usb0/cache/x.gcode.3mf");
        let internal = tunnel_model(
            Some("/userdata/model/history/x.gcode.3mf"),
            StorageKind::Internal,
        );
        let (_, url) = start_of(&internal);
        assert_eq!(url, "file:///userdata/model/history/x.gcode.3mf");
        let config = PrintJobConfig::for_file(&internal, "p").unwrap();
        assert_eq!(config.subtask_name, "x");
        assert_eq!(
            config.file_location,
            JobFileLocation::DevicePath(StorageKind::Internal)
        );
    }

    #[test]
    fn for_file_refuses_what_it_cannot_vouch_for() {
        let refused = |file: &PrinterFile| {
            matches!(
                PrintJobConfig::for_file(file, "p"),
                Err(Error::InvalidArgument(_))
            )
        };
        assert!(refused(&tunnel_model(None, StorageKind::External)));
        assert!(refused(&tunnel_model(
            Some("x.gcode.3mf"),
            StorageKind::External
        )));
        assert!(refused(&tunnel_model(
            Some("/media/usb0/"),
            StorageKind::External
        )));
        assert!(refused(&ftps_model("x.3mf")));
        assert!(refused(&ftps_model("/")));
        let timelapse =
            PrinterFile::from_ftps_path(String::from("/timelapse/a.mp4"), 1, FileTime::Unknown);
        assert!(refused(&timelapse));
    }

    #[test]
    fn test_is_model_file() {
        assert!(is_model_file("job.gcode.3mf"));
        assert!(is_model_file("JOB.3MF"));
        assert!(!is_model_file("job.gcode"));
        assert!(!is_model_file("3mf"));
        assert!(!is_model_file("é.3m"));
    }

    #[test]
    fn test_ftps_thumbnail_path() {
        assert_eq!(
            ftps_thumbnail_path("/timelapse/video_2025-12-15_11-47-18.avi"),
            "/timelapse/thumbnail/video_2025-12-15_11-47-18.jpg"
        );
        assert_eq!(
            ftps_thumbnail_path("/timelapse/a.b.mp4"),
            "/timelapse/thumbnail/a.b.jpg"
        );
    }

    #[test]
    fn test_printer_clock_reading_advances_on_its_timer_only() {
        let timer = crate::test_support::MockTimer::new();
        timer.advance(5_000);
        let reading = PrinterClockReading {
            at: FtpTimestamp {
                year: 2025,
                month: 12,
                day: 31,
                hour: 23,
                minute: 59,
                second: 30,
            },
            read_at_ms: 5_000,
        };
        timer.advance(45_999);
        assert_eq!(
            reading.now(&timer),
            Some(CurrentDateTime::new(2026, 1, 1, 0, 0))
        );
        // A timer reading earlier than `read_at_ms` isn't the one the reading was taken on.
        let other = crate::test_support::MockTimer::new();
        assert_eq!(reading.now(&other), None);
    }
}
