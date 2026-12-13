//! # Running job's plate and plate images
//!
//! A job's `.3mf` keys its plate and pick images on the plate number, and on P1/A1 printers
//! telemetry never says which plate is printing (`reference/03_mqtt_telemetry.md`, "P1 and A1
//! printers don't send `plate_idx`"). A wrong number gives a valid-looking wrong image and wrong
//! skip-objects ids, so the plate is resolved through a chain of sources, most exact first, and
//! is `None` when none of them knows. It is never a default.
//!
//! The chain, in order:
//!
//! 1. [`PlateSource::Telemetry`]: `plate_idx`, which H2/X1/P2S/X2D firmware sends.
//! 2. [`PlateSource::StartCommand`]: the plate in the `project_file` start command the printer
//!    echoed on the report topic, while this client was connected. Covers prints this client
//!    started, and those another client started while it was listening.
//! 3. [`PlateSource::ProjectFile`]: the job's `.3mf` holding G-code for exactly one plate
//!    ([`gcode_plates`](crate::ftps::project::gcode_plates)), read over FTPS.
//!
//! **Adding a source.** Give it a [`PlateSource`] variant (the enum is `#[non_exhaustive]`, so
//! that is not a breaking change). A source that needs no I/O goes in [`job_plate`]'s chain. One
//! that reads from the printer goes in [`read_running_job_images`], in priority order beside the
//! FTPS read, and if it only works on some models, it is gated by a `ModelQuirks` method, never
//! a model match.
//!
//! **Two routes to the images.** The file route finds the job's file with [`job_file`] and reads
//! it with [`read_plate_images`], passing [`job_plate`]'s plate, so the running job's plate only
//! ever applies to the running job's file; [`job_file`] picks its route from the start command's
//! `url` (card: FTPS; internal storage: the file tunnel), and [`read_plate_images`] follows the
//! file it is given: a tunnel-listed file over the tunnel, a card file over FTPS (or the tunnel,
//! with [`with_tunnel_reads_of_card_files`]). [`read_running_job_images`] first asks the port-6000
//! file tunnel for the running job's members by name ([REF-FILESVC]), which needs no path and
//! reaches internal storage FTPS can't, and falls back to the file route. The by-name route
//! needs the plate from [`job_plate`]: it reads one plate's members and cannot tell which plate
//! is printing.
//!
//! [`job_plate`]: super::PrinterClient::job_plate
//! [`job_file`]: super::PrinterClient::job_file
//! [`read_plate_images`]: super::PrinterClient::read_plate_images
//! [`read_running_job_images`]: super::PrinterClient::read_running_job_images
//! [`with_tunnel_reads_of_card_files`]: super::PrinterClient::with_tunnel_reads_of_card_files

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use core::ops::Range;

use serde::Deserialize;

use crate::error::Error;
use crate::file_tunnel::FileKind;
use crate::ftps::project::{
    pick_image_member, plate_image_member, plate_of_gcode_param, plate_small_image_member,
};
use crate::ftps::protocol::FTP_FILE_NOT_FOUND;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::types::control::PrintStatus;
use crate::types::telemetry::PrinterTelemetry;

use super::MqttView;
use super::files::{FileTime, PrinterFile, StorageKind, TUNNEL_STORAGE_UNAVAILABLE};
use super::{PrinterClient, Telemetry};

/// Where a running job's plate number came from; see the module doc for the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlateSource {
    /// Telemetry's `plate_idx`.
    Telemetry,
    /// The `param` of the `project_file` start command the printer echoed for this job.
    StartCommand,
    /// The job's `.3mf`, which holds G-code for this plate only.
    ProjectFile,
}

/// A running job's plate number and the source that gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobPlate {
    /// The 1-based plate number, as the `.3mf`'s `Metadata/plate_<N>.png` names it.
    pub plate: u32,
    /// Which link of the chain answered.
    pub source: PlateSource,
}

/// A running job's plate and its images, from [`PrinterClient::read_running_job_images`].
#[derive(Debug)]
pub struct JobImages<'b> {
    /// The plate the images belong to; `None` when no source could tell, and then every image
    /// is `None` too.
    pub plate: Option<JobPlate>,
    /// The job's file the images were read from on the file route; `None` on the by-name file
    /// tunnel route, which reads the running job's members without learning its file, and when
    /// no file was found.
    pub file: Option<PrinterFile>,
    /// `Metadata/plate_<N>.png`, or `None` when the file has none for this plate.
    pub plate_image: Option<&'b [u8]>,
    /// `Metadata/plate_<N>_small.png`, the 128×128 thumbnail, or `None` when the file has none
    /// for this plate.
    pub small_image: Option<&'b [u8]>,
    /// `Metadata/pick_<N>.png`, or `None` when the file has none for this plate. Decode its
    /// pixels with [`pick_identify_id`](crate::ftps::project::pick_identify_id).
    pub pick_image: Option<&'b [u8]>,
}

/// A `project_file` start command the printer echoed, kept for the job it started.
///
/// The `url`'s kind is kept as a [`StartLocation`], because it decides how `job_file` finds the file.
#[derive(Debug, Clone)]
pub(crate) struct JobStart {
    /// Last path segment of the echoed `file` (or `url`), matched against `gcode_file`'s.
    file: String,
    /// Where the start command's `url` put the file.
    location: StartLocation,
    plate: u32,
    /// `PrinterClient::connection_generation` when it was seen: a job can end and another start
    /// while disconnected, so a start from an earlier connection is not trusted.
    generation: u32,
}

/// Where a `project_file` start command's `url` put the file, which decides how `job_file` looks for it.
#[derive(Debug, Clone)]
enum StartLocation {
    /// On the card, at this path: an `ftp://` url's path, or a `file://` url's path under the model's card mount.
    Card(String),
    /// On internal storage: a `brtc://emmc/<name>` url, or a `file://` url under `/userdata/`.
    Internal,
    /// Any other url, or none: the url names nothing `job_file` can use.
    Other,
}

/// The parts of a `project_file` echo the chain reads.
#[derive(Deserialize)]
struct StartEcho {
    print: StartEchoFields,
}

#[derive(Deserialize)]
struct StartEchoFields {
    param: Option<String>,
    file: Option<String>,
    url: Option<String>,
}

/// The `url` scheme of a start command whose file is on the card (`ftp://<name>`, the card root).
const FTP_URL_SCHEME: &str = "ftp://";
/// The `url` scheme of a start command naming a path in the printer's file system (`file:///sdcard/cache/<name>`).
const FILE_URL_SCHEME: &str = "file://";
/// The `url` prefix of a start command whose file is on internal storage (`brtc://emmc/<name>`).
///
/// Bambuddy's `services/print_storage.py` (`_INTERNAL_FILE_PREFIXES` and the module doc) and
/// `reference/03_mqtt_telemetry.md` name it as the internal-storage start.
const BRTC_EMMC_URL_PREFIX: &str = "brtc://emmc/";
/// The path prefix, in a `file://` start `url`, of a file on internal storage (`file:///userdata/model/history/<name>`).
///
/// Bambuddy's `services/print_storage.py` (`_INTERNAL_FILE_PREFIXES`) and
/// `reference/03_mqtt_telemetry.md` name it.
const INTERNAL_FILE_ROOT: &str = "/userdata/";
/// The extension of a job file `job_file` accepts from a bare `gcode_file` name.
const PROJECT_FILE_EXTENSION: &str = ".3mf";

/// The names of plate `plate`'s image, thumbnail and pick image, in that order.
pub(super) fn plate_member_names(plate: u32) -> [String; 3] {
    [
        plate_image_member(plate),
        plate_small_image_member(plate),
        pick_image_member(plate),
    ]
}

/// The last `/`-separated segment of a path or URL.
fn last_segment(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl<
    MqttRawIO,
    MqttTls,
    MqttFactory,
    Timer,
    FtpsRawIO,
    FtpsTls,
    FtpsFactory,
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
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
{
    /// Returns the running job's `.3mf` on the printer's storage, or `None` when it can't be found exactly.
    ///
    /// **The `url` of the start command the printer echoed for this job decides the route**, when
    /// this client saw one:
    ///
    /// - **On the card** (`ftp://<path>`, or `file://<card mount>/<path>`, the mount being the
    ///   model's own, `/sdcard` or `/media/usb0`): the file is at `/<path>` and FTPS confirms it, on
    ///   every model. A `SIZE` request gives its size; a file that isn't there is `None`, not an
    ///   error. **No tunnel request is made**, even on a printer that serves the tunnel.
    /// - **On internal storage** (`brtc://emmc/<name>`, or `file:///userdata/...`): FTPS can't
    ///   reach it. On a printer that serves the file tunnel (with
    ///   [`.with_file_tunnel()`](Self::with_file_tunnel) configured, and no failed connect since
    ///   the last MQTT connection), one `LIST_INFO` lists the internal models only, and the file
    ///   whose name matches is the job's: exactly one match is returned, none or several is `None`
    ///   (the name alone can't pick between two). A storage answering `17` is `None`. Without the
    ///   tunnel the result is `None`; FTPS is never tried. The session is left open (close it with
    ///   [`disconnect_file_tunnel()`](Self::disconnect_file_tunnel)). Not yet run against a printer.
    /// - **Any other `url`, or no start command seen**: the job's name is the start command's
    ///   `file`, or a bare `.3mf` `gcode_file`. On a tunnel printer one `LIST_INFO` per storage
    ///   lists the models, external then internal (a storage answering `17` is skipped), and the
    ///   name decides as above. That finds a file in a folder of your own, which FTPS can't. On any
    ///   other printer, and when the tunnel fails to connect, the path is `/` followed by a bare
    ///   `.3mf` `gcode_file` and `SIZE` confirms it. An unrecognised `url` names no path, so it
    ///   gives `None` over FTPS.
    ///
    /// The FTPS rule covers every file Bambu Studio and OrcaSlicer send, which go to the card
    /// root (`url: "ftp://<name>"`), and a print started from the printer's screen of a file at
    /// the root. **A file placed in a folder by hand** and printed from the screen reports only
    /// its bare name (the P1S screen lists every folder but `cache` flattened into one list), so
    /// it gives `None`, unless a *different* file of the same name sits at the root: that one is
    /// returned, and its images are not the job's. `reference/02_ftps.md` [REF-FTPS-OPS] has the
    /// capture. The no-start fallback runs only when `gcode_file` is a bare `.3mf` name: a path
    /// such as X1 firmware's `/data/Metadata/plate_1.gcode`, or the H2C's
    /// `/data/Metadata/plate_<N>.gcode`, is `None`.
    ///
    /// After `SIZE`, an `MDTM` request gives the file's modification time with an explicit year
    /// ([`FileTime::Calendar`] with `year_inferred: false`), or [`FileTime::Unknown`] on firmware
    /// without `MDTM`. No directory is listed. Pass the result to
    /// [`read_plate_images`](Self::read_plate_images) or any other call taking a [`PrinterFile`].
    ///
    /// A card `url` on a client with no FTPS configured (only `.with_file_tunnel()`) takes the
    /// name lookup of the last case instead, so such a client still finds a card job through the
    /// tunnel.
    ///
    /// # Errors
    ///
    /// Whatever connecting FTPS or the `SIZE` and `MDTM` requests return, except the `550` of a
    /// missing file from `SIZE`. On the tunnel routes, a tunnel listing's error other than `17`
    /// (a refusal, or a transport failure, which closes the session).
    pub async fn job_file(&mut self) -> Result<Option<PrinterFile>, Error> {
        let bare_name = self
            .core
            .mqtt
            .cache
            .last_gcode_file
            .as_deref()
            .filter(|name| {
                !name.contains('/')
                    && name.len() > PROJECT_FILE_EXTENSION.len()
                    && name
                        .get(name.len() - PROJECT_FILE_EXTENSION.len()..)
                        .is_some_and(|ext| ext.eq_ignore_ascii_case(PROJECT_FILE_EXTENSION))
            })
            .map(String::from);
        let start = self
            .telemetry()
            .running_job_start()
            .map(|start| (start.file.clone(), start.location.clone()));
        let (name, path) = match start {
            Some((_, StartLocation::Card(path))) if self.ftps_is_configured() => {
                return self.card_job_file(path).await;
            }
            // No FTPS to confirm the card path: look the name up through the tunnel instead.
            Some((name, StartLocation::Card(_))) => (Some(name), None),
            Some((name, StartLocation::Internal)) => {
                if !self.route_through_file_tunnel().await {
                    return Ok(None);
                }
                return self
                    .tunnel_job_file(&name, Some(StorageKind::Internal))
                    .await;
            }
            Some((name, StartLocation::Other)) => (Some(name), None),
            None => {
                let path = bare_name.as_ref().map(|name| format!("/{name}"));
                (bare_name, path)
            }
        };
        if let Some(name) = name
            && self.route_through_file_tunnel().await
        {
            return self.tunnel_job_file(&name, None).await;
        }
        match path {
            Some(path) => self.card_job_file(path).await,
            None => Ok(None),
        }
    }

    /// Whether FTPS is configured or attached, so `ftps()` can be asked; `false` means it would be [`Error::NotConfigured`].
    fn ftps_is_configured(&self) -> bool {
        self.ftps_config.is_some()
    }

    /// Confirms the card file at `path` over FTPS, with its size and modification time, or `None` when it isn't there.
    async fn card_job_file(&mut self, path: String) -> Result<Option<PrinterFile>, Error> {
        // Both requests are control-channel only and come before any front-of-file read, which
        // usually ends the session.
        let mut ftps = self.ftps().await?;
        let size = match ftps.get_file_size(&path).await {
            Ok(size) => size,
            Err(Error::FtpReply {
                code: FTP_FILE_NOT_FOUND,
                ..
            }) => return Ok(None),
            Err(e) => return Err(e),
        };
        let modified = match ftps.modification_time(&path).await? {
            Some(at) => FileTime::Calendar {
                at,
                year_inferred: false,
            },
            None => FileTime::Unknown,
        };
        Ok(Some(PrinterFile::from_ftps_path(path, size, modified)))
    }

    /// Reads the running job's plate images into `buf`, through the file tunnel where the printer serves it and over FTPS otherwise.
    ///
    /// The tunnel route asks the printer for `Metadata/plate_<N>.png`,
    /// `Metadata/plate_<N>_small.png` and `Metadata/pick_<N>.png` of the running job by name
    /// (`mem:/16`, the read Bambu Studio's skip-objects dialog makes), so it needs no file path
    /// and reaches internal storage. It is taken when
    /// [`Capabilities::file_tunnel_support`](super::Capabilities::file_tunnel_support) allows,
    /// `.with_file_tunnel()` is configured, and [`job_plate`](Telemetry::job_plate) knows the plate.
    /// The session is disconnected afterwards, so no TLS session lingers; that includes a session
    /// the caller had opened with [`file_tunnel()`](Self::file_tunnel). This route never learns
    /// the job's file, so [`JobImages::file`] is `None`.
    ///
    /// The file route ([`job_file`](Self::job_file), then
    /// [`read_plate_images`](Self::read_plate_images) with [`job_plate`](Telemetry::job_plate)'s
    /// plate; `job_file` routes by the start command's `url`, and `read_plate_images` follows the
    /// file it returns) is used otherwise, and also when the tunnel fails to connect, fails mid-read, or has
    /// none of the images. A failed connect is remembered until the next MQTT connection, so a
    /// printer that ignores the tunnel costs its 8 s handshake timeout once rather than on every
    /// call. Without a plate from `job_plate`, the plate comes from the file when it holds G-code
    /// for exactly one plate ([`PlateSource::ProjectFile`]), and otherwise every image is `None`.
    /// With no job file on the card either, every image is `None`.
    ///
    /// The tunnel route has not been run against a printer that serves the tunnel; see
    /// `reference/08_file_service.md`.
    ///
    /// # Errors
    ///
    /// Those of the file route, when it runs: [`job_file`](Self::job_file)'s and
    /// [`read_plate_images`](Self::read_plate_images)'.
    pub async fn read_running_job_images<'b>(
        &mut self,
        buf: &'b mut [u8],
    ) -> Result<JobImages<'b>, Error> {
        let plate = self.telemetry().job_plate();
        if let Some(plate) = plate
            && self.file_tunnel_worth_trying()
            && let Some(ranges) = self.read_tunnel_job_images(plate.plate, buf).await
            && ranges.iter().any(Option::is_some)
        {
            let buf: &'b [u8] = buf;
            let [plate_image, small_image, pick_image] = ranges.map(|r| r.map(|r| &buf[r]));
            return Ok(JobImages {
                plate: Some(plate),
                file: None,
                plate_image,
                small_image,
                pick_image,
            });
        }
        let Some(file) = self.job_file().await? else {
            return Ok(JobImages {
                plate,
                file: None,
                plate_image: None,
                small_image: None,
                pick_image: None,
            });
        };
        let images = self
            .read_plate_images(&file, plate.map(|p| p.plate), buf)
            .await?;
        let plate = if images.from_file {
            images.plate.map(|plate| JobPlate {
                plate,
                source: PlateSource::ProjectFile,
            })
        } else {
            plate
        };
        Ok(JobImages {
            plate,
            file: Some(file),
            plate_image: images.plate_image,
            small_image: images.small_image,
            pick_image: images.pick_image,
        })
    }

    /// Finds the job's `.3mf` named `name` by listing the models through the file tunnel, which is connected: on both storages, or on `only` when given.
    ///
    /// Exactly one file of that name is the job's; none, or several (the name alone can't say
    /// which), is `None`, never a guess. A storage the printer reports unavailable is skipped.
    async fn tunnel_job_file(
        &mut self,
        name: &str,
        only: Option<StorageKind>,
    ) -> Result<Option<PrinterFile>, Error> {
        let mut found = Vec::new();
        let mut collect = |file: PrinterFile| {
            if file.name == name {
                found.push(file);
            }
        };
        let both = [StorageKind::External, StorageKind::Internal];
        let storages = match &only {
            None => &both[..],
            Some(storage) => core::slice::from_ref(storage),
        };
        for &storage in storages {
            match self
                .tunnel_list_files_each(FileKind::Model, storage, &mut collect)
                .await
            {
                Ok(()) => {}
                Err(Error::TunnelReply {
                    result: TUNNEL_STORAGE_UNAVAILABLE,
                    ..
                }) => {
                    log::debug!("job_file: {storage:?} storage is unavailable (17)");
                }
                Err(e) => return Err(e),
            }
        }
        let mut found = found.into_iter();
        match (found.next(), found.next()) {
            (Some(file), None) => Ok(Some(file)),
            (Some(_), Some(_)) => {
                log::debug!("job_file: several models on the printer are named {name:?}");
                Ok(None)
            }
            (None, _) => Ok(None),
        }
    }

    /// Whether a routed operation should try the file tunnel before FTPS.
    pub(super) fn file_tunnel_worth_trying(&self) -> bool {
        self.telemetry()
            .capabilities()
            .file_tunnel_support()
            .is_supported()
            && self.camera_config.is_some()
            && self.core.tunnel.file_tunnel_failed_generation
                != Some(self.core.mqtt.connection_generation)
    }

    /// Reads plate `plate`'s images through the file tunnel into `buf`, returning where each landed, or `None` when the tunnel couldn't be used.
    ///
    /// A member the printer refuses is `None` in the result: Studio treats every refusal of this
    /// read as "no such file". The client cancels the refused stream; if that fails the session
    /// is poisoned, and the next member reconnects.
    ///
    /// Studio is only known to ask `mem:/16` for `pick_<N>.png` (`reference/08_file_service.md`);
    /// asking for `plate_<N>.png` and `plate_<N>_small.png` the same way is inferred, so a refusal
    /// of either is an ordinary `None`.
    async fn read_tunnel_job_images(
        &mut self,
        plate: u32,
        buf: &mut [u8],
    ) -> Option<[Option<Range<usize>>; 3]> {
        let names = plate_member_names(plate);
        let mut ranges = [None, None, None];
        let mut used = 0;
        for (slot, name) in ranges.iter_mut().zip(names.iter()) {
            if let Err(e) = self.ensure_file_tunnel().await {
                log::debug!("file tunnel unavailable, using FTPS: {e}");
                self.core.tunnel.file_tunnel_failed_generation =
                    Some(self.core.mqtt.connection_generation);
                self.disconnect_file_tunnel().await;
                return None;
            }
            let tunnel = self
                .file_tunnel
                .as_mut()
                .expect("ensure_file_tunnel() just connected the file tunnel");
            match tunnel
                .read_running_job_member_into(&self.timer, name, &mut buf[used..])
                .await
            {
                Ok(len) => {
                    *slot = Some(used..used + len);
                    used += len;
                }
                Err(Error::TunnelReply { result, .. }) => {
                    log::debug!("file tunnel has no {name} for the running job (result {result})");
                }
                Err(e) => {
                    log::debug!("file tunnel read of {name} failed, using FTPS: {e}");
                    self.disconnect_file_tunnel().await;
                    return None;
                }
            }
        }
        self.disconnect_file_tunnel().await;
        Some(ranges)
    }
}

impl<'a> Telemetry<'a> {
    /// Returns the running job's plate from the sources that need no file read, or `None` when none of them knows it.
    ///
    /// Reads cached telemetry only. `None` is common on P1/A1 for a print started before this
    /// client connected; [`read_running_job_images`](PrinterClient::read_running_job_images) then falls
    /// back to the job's file. See the module doc for the chain.
    pub fn job_plate(&self) -> Option<JobPlate> {
        let cache = &self.state.cache;
        if let Some(plate) = cache.last_plate_idx {
            return Some(JobPlate {
                plate,
                source: PlateSource::Telemetry,
            });
        }
        self.running_job_start().map(|start| JobPlate {
            plate: start.plate,
            source: PlateSource::StartCommand,
        })
    }

    /// The recorded start command, when it started the job now running on this connection.
    pub(super) fn running_job_start(&self) -> Option<&'a JobStart> {
        let cache = &self.state.cache;
        let start = cache.last_job_start.as_ref()?;
        let running = cache.last_gcode_file.as_deref().map(last_segment)?;
        (start.generation == self.state.connection_generation && start.file == running)
            .then_some(start)
    }
}

impl<MqttRawIO, MqttTls, MqttFactory, Timer> MqttView<'_, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
{
    /// Classifies a start command's `url` for `job_file`.
    ///
    /// `ftp://<path>` is the card file `/<path>`. `file://<mount>/<path>` is the card file
    /// `/<path>` when `<mount>` is this model's card mount (`file:///sdcard/cache/x.3mf` on a
    /// P1S is `/cache/x.3mf`, #765). `brtc://emmc/<name>` and a `file://` url under `/userdata/`
    /// are internal storage. Any other url names nothing `job_file` can use.
    fn classify_start_url(&self, url: &str) -> StartLocation {
        if let Some(rest) = url.strip_prefix(FTP_URL_SCHEME) {
            return StartLocation::Card(format!("/{}", rest.trim_start_matches('/')));
        }
        if url.starts_with(BRTC_EMMC_URL_PREFIX) {
            return StartLocation::Internal;
        }
        let Some(path) = url.strip_prefix(FILE_URL_SCHEME) else {
            return StartLocation::Other;
        };
        if let Some(card_path) = self
            .quirks()
            .card_mount_path()
            .and_then(|mount| path.strip_prefix(mount))
            && card_path.starts_with('/')
            && card_path.len() > 1
        {
            return StartLocation::Card(String::from(card_path));
        }
        if path.starts_with(INTERNAL_FILE_ROOT) {
            StartLocation::Internal
        } else {
            StartLocation::Other
        }
    }

    /// Records an accepted `project_file` echo as the start of the job it names.
    pub(super) fn record_job_start(&mut self, payload: &[u8]) {
        let Ok(echo) = serde_json::from_slice::<StartEcho>(payload) else {
            return;
        };
        let fields = echo.print;
        let (Some(plate), Some(file)) = (
            fields.param.as_deref().and_then(plate_of_gcode_param),
            fields.file.as_deref().or(fields.url.as_deref()),
        ) else {
            return;
        };
        let location = fields
            .url
            .as_deref()
            .map_or(StartLocation::Other, |url| self.classify_start_url(url));
        self.state.cache.last_job_start = Some(JobStart {
            file: String::from(last_segment(file)),
            location,
            plate,
            generation: self.state.connection_generation,
        });
    }

    /// Updates the cached job identity a telemetry frame carries.
    ///
    /// A new `gcode_file` drops a `plate_idx` cached for the previous file, and the end of a
    /// job drops its recorded start, so neither can describe the next job.
    pub(super) fn update_job_cache(&mut self, print: &PrinterTelemetry) {
        let cache = &mut self.state.cache;
        if let Some(file) = &print.gcode_file
            && cache.last_gcode_file.as_ref() != Some(file)
        {
            cache.last_plate_idx = None;
            cache.last_gcode_file = Some(file.clone());
        }
        if let Some(plate) = print.plate_idx.and_then(|p| u32::try_from(p).ok())
            && plate > 0
        {
            cache.last_plate_idx = Some(plate);
        }
        let ended = print
            .gcode_state
            .as_deref()
            .map(PrintStatus::from_gcode_state)
            .is_some_and(|s| matches!(s, PrintStatus::Finished | PrintStatus::Failed));
        let was_busy = cache
            .last_gcode_state
            .as_deref()
            .map(PrintStatus::from_gcode_state)
            .is_some_and(PrintStatus::is_busy);
        if ended && was_busy {
            cache.last_job_start = None;
        }
    }
}
