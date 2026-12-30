//! # Printer Client
//!
//! This is the main entry point for most users. [`PrinterClient`] wraps an MQTT session
//! (and optionally an FTPS connection) into a single coordinated interface with methods
//! for thermal control, motion, print management, AMS operations, and hardware queries.
//!
//! The client applies model-aware safety checks automatically:
//!
//! - **Homing safety** — On CoreXY (bed-on-Z) printers, partial homing commands like
//!   `G28 Z` can crash the nozzle into the plate. The client enforces bare `G28` only.
//! - **Z-axis travel limits** — Relative Z moves are clamped to the model's mechanical
//!   bounds and wrapped in reference-mode push/pop (`M1002`) to prevent bed crashes.
//! - **Chamber heater guards** — `set_chamber_temperature()` rejects requests on models
//!   without an active PTC heater (open-frame machines like A1/P1).
//! - **Fan routing** — Fan commands are directed to the correct controller, including
//!   the second auxiliary fan (port 10) on models that have one (P2S, X2D, etc.).

mod access;
mod ams;
mod camera;
mod camera_control;
pub mod capabilities;
mod channels;
pub mod command;
mod connect;
pub mod drying;
pub mod dummy;
mod file_tunnel;
mod files;
mod hardware;
mod job;
mod motion;
mod mqtt_view;
mod print;
mod print_options;
mod rack;
mod refill;
mod storage;
mod telemetry;
mod thermal;
pub(crate) mod transfer_keepalive;
pub mod types;

pub use crate::file_tunnel::FileKind;
pub use crate::mqtt::commands::{
    AbRackPosition, AirductMode, DirectRackPosition, IdleIgnoreScope, RackPosition,
};
pub use crate::quirks::Axis;
#[doc(inline)]
pub use crate::types::control::{
    AirPurificationMode, BuzzerMode, CalibrationOption, DoorOpenCheck, FanTarget,
    IdleHeatingProtection, LedNode, LightMode, NozzleBlobDetectMode, PrintSpeed, PrintStatus,
    XcamDetectorState, XcamHaltSensitivity, XcamModule,
};
#[doc(inline)]
pub use crate::types::telemetry::{HeaterTemps, NozzleTemps};
#[doc(inline)]
pub use crate::upload::UploadSource;
pub use access::{ControlAccess, ReadOnlyReason};
pub use ams::TrayFilamentWithKProfile;
pub use capabilities::Capabilities;
pub use channels::Channels;
pub use command::{
    AckExpectation, CommandHandle, CommandOutcome, CommandRefusal, CommandResolution,
    SigningRefusal,
};
pub use connect::{Channel, ConnectAllOutcome};
pub use drying::DryingCycle;
pub use dummy::{DummyFactory, DummyRawIo, DummyTimer, DummyTls, PreConnected};
pub use file_tunnel::FileTunnelView;
pub use files::{
    FileTime, FolderEntry, FolderListing, FtpsFolder, ModelCheck, PlateImages, PrinterClockReading,
    PrinterFile, StorageKind, TUNNEL_STORAGE_UNAVAILABLE, UploadStorages,
};
pub use job::{JobImages, JobPlate, PlateSource};
pub use motion::HOMING_WAIT_TIMEOUT;
pub use mqtt_view::MqttView;
pub use print::PrintStarted;
pub use storage::FtpsView;
pub use telemetry::Telemetry;
pub use thermal::PreheatHandles;
#[doc(inline)]
pub use types::{PrintProgress, TelemetryEvent};

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde::Serialize;

use core::marker::PhantomData;
use core::time::Duration;

use crate::camera::CameraProtocol;
use crate::camera::binary::BinaryCameraStream;
use crate::error::Error;
use crate::file_tunnel::FileTunnelClient;
use crate::ftps::FtpsClient;
use crate::identity::PrinterIdentity;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::models::PrinterModel;
use crate::mqtt::client::Claimed;
use crate::mqtt::{MqttClient, MqttMessage};
use crate::types::telemetry::bits;

/// Lowest `sequence_id` this client mints, above every range another party on the shared report topic is known to use.
///
/// Every subscriber receives every client's command echoes on the one report topic, so an id
/// minted inside someone else's range can be mistaken for theirs, and theirs for ours. The
/// printer's `push_status` counter and bambuddy's counter both start near 0 (bambuddy also
/// hardcodes `"0"` for pause/resume/stop), and BambuStudio reserves `20000..30000`
/// (`DevUtil.h` `STUDIO_START_SEQ_ID`/`STUDIO_END_SEQ_ID`) — it raises an error dialog for any
/// echo in that range carrying an `err_code`, so an id of ours landing there would pop dialogs
/// in a user's open BambuStudio.
pub const SEQUENCE_ID_FLOOR: u64 = 30_000;

/// Maps an arbitrary seed (a clock reading) into the mintable range `[SEQUENCE_ID_FLOOR, TASK_ID_MAX)`.
pub(crate) fn sequence_id_from_seed(seed: u64) -> u64 {
    use crate::mqtt::commands::TASK_ID_MAX;
    SEQUENCE_ID_FLOOR + seed % (TASK_ID_MAX - SEQUENCE_ID_FLOOR)
}

/// How a serialized request in the `print` wrapper starts.
const PRINT_WRAPPER: &[u8] = br#"{"print":"#;

/// Default command timeout; override with [`PrinterClient::with_command_timeout`].
pub const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// Message-count backstop for request-response waits under a timer with no real clock.
pub(crate) const POLL_UNTIL_MAX_MESSAGES: usize = 200;
/// Default bound on each channel's dial+TLS+handshake; override with [`PrinterClient::with_connect_timeout`].
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Clamps `value` to `max`, logging a warning if it was reduced.
/// Shared by every model-ceiling-clamped heater-setting method in `thermal.rs`
/// (bed/nozzle/chamber), which previously repeated this identical clamp-and-warn block three times,
/// differing only in `label`.
pub(crate) fn clamp_temp(value: u16, max: u16, label: &str) -> u16 {
    if value > max {
        log::warn!(
            "{} temperature {}°C exceeds model max {}°C, clamping",
            label,
            value,
            max
        );
        max
    } else {
        value
    }
}

/// Serializes an outbound request, keeping serde's message on failure.
pub(crate) fn serialize<T: Serialize>(request: &T) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(request).map_err(|e| {
        Error::Serialization(format!("serialize {}: {e}", core::any::type_name::<T>()).into())
    })
}

/// The deadline a telemetry-reading wait runs against.
///
/// With a real clock that is `timeout` from the start of the wait. Without one nothing can be
/// measured, so `POLL_UNTIL_MAX_MESSAGES` messages stand in for it; applying that count under a
/// real clock too only added a way to time out early on a link pushing faster than
/// `POLL_UNTIL_MAX_MESSAGES / timeout` messages per second.
pub(crate) struct WaitBudget {
    start_ms: u64,
    timeout_ms: Option<u64>,
    real_clock: bool,
    messages: usize,
}

impl WaitBudget {
    pub(crate) fn start<T: TimerProvider>(timer: &T, timeout: Option<Duration>) -> Self {
        Self {
            start_ms: timer.now_millis(),
            timeout_ms: timeout.map(duration_millis),
            real_clock: timer.has_real_clock(),
            messages: 0,
        }
    }

    /// Returns the clock reading at which the wait ends, or `None` when there is no deadline to measure.
    ///
    /// Saturates, because the timeout may be `Duration::MAX`.
    fn deadline_ms(&self) -> Option<u64> {
        if !self.real_clock {
            return None;
        }
        Some(self.start_ms.saturating_add(self.timeout_ms?))
    }

    /// Counts one message read without ending the wait; `Err(Timeout)` once the budget is spent.
    pub(crate) fn after_message<T: TimerProvider>(&mut self, timer: &T) -> Result<(), Error> {
        if !self.real_clock {
            self.messages += 1;
            if self.messages >= POLL_UNTIL_MAX_MESSAGES {
                return Err(Error::Timeout);
            }
            return Ok(());
        }
        let elapsed = timer.now_millis().wrapping_sub(self.start_ms);
        match self.timeout_ms {
            Some(limit) if elapsed >= limit => Err(Error::Timeout),
            _ => Ok(()),
        }
    }
}

/// How often to call [`PrinterClient::keepalive_tick`]: half the 30s keepalive this client
/// advertises in CONNECT, so a missed tick still leaves margin before the broker's 45s cutoff.
pub const KEEPALIVE_TICK_SECS: u32 = 15;

/// The part of [`PrinterClient`]'s state that no type parameter touches.
///
/// Kept in one struct so a type-changing builder moves it whole instead of copying each field
/// by hand. That copy was written out in seven places, and a field reset where it should have
/// been carried over is the bug class behind #7 and #346: the compiler catches a missing field
/// in a struct literal, not a wrong one.
///
/// Grouped by who writes each field, so a borrow of one channel's state doesn't conflict with
/// another's: `config` changes only through builders and setters, `mqtt` through the MQTT
/// session, `tunnel` through the file tunnel, `ftps` through FTPS listings.
pub(crate) struct ClientCore {
    pub(crate) config: ClientConfig,
    pub(crate) mqtt: MqttState,
    pub(crate) tunnel: TunnelState,
    pub(crate) ftps: FtpsState,
}

/// The settings `ClientCore` holds, which change only through builders and setters.
pub(crate) struct ClientConfig {
    pub(crate) identity: PrinterIdentity,
    /// `None` disables the wall-clock command timeout.
    pub(crate) command_timeout: Option<Duration>,
    /// `None` disables the connect timeout.
    pub(crate) connect_timeout: Option<Duration>,
    pub(crate) mqtt_port: u16,
    pub(crate) ftps_port: u16,
    /// Bypasses `FtpsClient`'s TLS-1.2-enforcement rejection for P2S/X2D when set —
    /// see `src/ftps/CLAUDE.md` and `.claude/rules/io-embassy.md`. Only meaningful for the `embassy`
    /// feature; on `tokio`, build the `TlsConnector` with `TlsVersions::Tls12Only` instead.
    /// Default `false`.
    pub(crate) ftps_tls_version_check: crate::ftps::TlsVersionCheck,
    /// Whether `list_folder` and `list_folder_each` read the printer's clock over FTPS; see `with_printer_clock_probe`.
    pub(crate) ftps_clock_probe: bool,
    /// Whether reads of an FTPS-listed card file try the file tunnel first; see `with_tunnel_reads_of_card_files`.
    pub(crate) tunnel_reads_of_card_files: bool,
    pub(crate) camera_port: u16,
    pub(crate) camera_max_frame_size: Option<usize>,
    pub(crate) file_tunnel_max_frame_size: Option<usize>,
    /// Whether the caller primes K-profile queries itself; see `set_k_profile_primed`.
    pub(crate) k_profile_caller_primes: bool,
    /// Whether Developer Mode is on, as the caller says; `None` detects it. See `set_developer_mode_override`.
    pub(crate) developer_mode: Option<bool>,
}

/// The state the MQTT session writes: sequence ids, command tracking and the telemetry cache.
pub(crate) struct MqttState {
    pub(crate) sequence_counter: u64,
    /// Commands awaiting an echo and outcomes waiting to be delivered — see `command::CommandTracker`.
    pub(crate) commands: command::CommandTracker,
    /// Whether this connection's priming `extrusion_cali_get` has been sent.
    pub(crate) k_profile_primed: bool,
    /// Monotonic counter bumped on every MQTT connection boundary (attach, lazy dial,
    /// disconnect). Telemetry that is only trustworthy on the connection it was observed
    /// under is stamped with this value — see `TelemetryCache::last_home_flag_generation`.
    pub(crate) connection_generation: u32,
    pub(crate) cache: telemetry::TelemetryCache,
    /// Whether the printer accepts our commands, and what the consumer was last told about it.
    pub(crate) access: access::AccessTracker,
}

impl MqttState {
    /// Builds the [`QuirkContext`](crate::quirks::QuirkContext) behind `Telemetry::quirk_context` and `Telemetry::capabilities`.
    ///
    /// Reads only this state, so `Telemetry` and the MQTT view's own checks share it.
    pub(crate) fn quirk_context(&self) -> crate::quirks::QuirkContext<'_> {
        crate::quirks::QuirkContext::empty()
            .with_fun2(self.cache.last_fun2.as_deref())
            .with_firmware(self.firmware_this_connection())
            .with_fun(self.cache.last_fun.as_deref())
            .with_flag3(self.cache.last_flag3)
            .with_home_flag(self.settings_home_flag_this_connection())
            .with_xcam_cfg(self.cache.last_xcam.as_ref().and_then(|xcam| xcam.cfg))
            .with_support_flow_calibration(self.cache.last_support_flow_calibration)
            .with_cali_version(self.cache.last_cali_version)
            .with_reported_lights(self.cache.reported_lights, self.cache.lights_list_complete)
    }

    /// Refuses a remote resume of a job that may only be resumed at the printer, such as a laser job.
    ///
    /// BambuStudio's `MachineObject::check_resume_condition` (`DeviceManager.cpp`): a `job_attr`
    /// job state above `1` blocks every command that resumes, and an unreported one allows it.
    /// Every method that publishes a resuming command calls this first. Stopping and pausing
    /// never do.
    pub(crate) fn check_remote_resume(&self, method: &str) -> Result<(), Error> {
        let state = self.cache.last_job_attr.map_or(0, bits::job_state);
        if state > bits::JOB_STATE_MAX_REMOTE_RESUME {
            return Err(Error::InvalidState(
                format!(
                    "{method}: this job (job_attr state {state}) can only be resumed at the \
                     printer, for safety; BambuStudio refuses it too, for jobs such as laser"
                )
                .into(),
            ));
        }
        Ok(())
    }

    /// Returns the `home_flag` trusted for capability bits, if observed on the current MQTT connection.
    ///
    /// On a printer that sends `cfg` that means a full status report, since those families'
    /// heartbeat frames carry a partial `home_flag`; on P1 and A1, any status frame. Only from
    /// this connection, like `firmware_this_connection`, since support can change across a
    /// reboot.
    fn settings_home_flag_this_connection(&self) -> Option<u32> {
        if self.cache.last_settings_home_flag_generation? != self.connection_generation {
            return None;
        }
        self.cache.last_settings_home_flag
    }

    /// Returns the cached firmware version only if it was fetched on the current MQTT connection.
    ///
    /// A firmware update reboots the printer and so ends the connection; a version cached before
    /// that boundary may be the pre-update one, which would answer firmware-gated capabilities
    /// wrongly until the next `get_version()` (#352). Mirrors `settings_home_flag_this_connection`.
    pub(crate) fn firmware_this_connection(&self) -> Option<&str> {
        if self.cache.last_firmware_generation? != self.connection_generation {
            return None;
        }
        self.cache.last_firmware.as_deref()
    }
}

/// The state the file tunnel writes.
pub(crate) struct TunnelState {
    /// The `connection_generation` on which a file tunnel connect last failed, so routed
    /// operations stop paying the handshake timeout on a printer that doesn't answer.
    pub(crate) file_tunnel_failed_generation: Option<u32>,
}

/// The state FTPS listings write.
pub(crate) struct FtpsState {
    /// A printer-clock reading the caller supplied, which FTPS listings use instead of probing; see `set_printer_clock_reading`.
    pub(crate) clock_reading: Option<files::PrinterClockReading>,
}

impl ClientCore {
    fn new(identity: PrinterIdentity) -> Self {
        crate::quirks::warn_if_unknown_model(identity.model);
        Self {
            config: ClientConfig {
                identity,
                command_timeout: Some(DEFAULT_COMMAND_TIMEOUT),
                connect_timeout: Some(DEFAULT_CONNECT_TIMEOUT),
                mqtt_port: crate::mqtt::MQTTS_PORT,
                ftps_port: crate::ftps::FTPS_PORT,
                ftps_tls_version_check: crate::ftps::TlsVersionCheck::Enforce,
                ftps_clock_probe: false,
                tunnel_reads_of_card_files: false,
                camera_port: CameraProtocol::BinaryJpeg.default_port(),
                camera_max_frame_size: None,
                file_tunnel_max_frame_size: None,
                k_profile_caller_primes: false,
                developer_mode: None,
            },
            mqtt: MqttState {
                sequence_counter: SEQUENCE_ID_FLOOR,
                commands: command::CommandTracker::default(),
                k_profile_primed: false,
                connection_generation: 0,
                cache: telemetry::TelemetryCache::default(),
                access: access::AccessTracker::default(),
            },
            tunnel: TunnelState {
                file_tunnel_failed_generation: None,
            },
            ftps: FtpsState {
                clock_reading: None,
            },
        }
    }
}

/// A duration in whole milliseconds, saturating at `u64::MAX`.
pub(crate) fn duration_millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// High-level client for controlling a Bambu Lab printer, and the entry point for every channel it coordinates.
///
/// One `PrinterClient` covers MQTT (commands and telemetry, connected or lazy), FTPS (the SD
/// card), the port-6000 file tunnel (both storages, on printers that serve it) and the port-6000
/// binary camera. It routes each file call to the service that holds the file: the tunnel where
/// [`Capabilities::file_tunnel_support`] allows, FTPS otherwise, so `upload_file` sends
/// [`StorageKind::External`] over FTPS and [`StorageKind::Internal`] over the tunnel. It applies the
/// printer model's quirks itself: temperature, feedrate and G-code limits, the camera protocol,
/// optional hardware, and the sliced-for-model check before an upload or print. The
/// [`mqtt`](crate::mqtt), [`ftps`](crate::ftps) and [`file_tunnel`](crate::file_tunnel) modules
/// are lower-level building blocks that do none of this routing or checking.
///
/// `MqttRawIO`/`MqttTls`/`MqttFactory` are MQTT's [`TlsConnector`]+
/// [`RawStreamFactory`] pair (mandatory — every `PrinterClient` needs MQTT);
/// `FtpsRawIO`/`FtpsTls`/`FtpsFactory` are FTPS's independent pair (defaulted, configured via
/// [`.with_ftps()`](Self::with_ftps)). Use [`PreConnected`] for both MQTT slots when wrapping
/// an already-connected [`MqttClient`] (see [`from_mqtt()`](Self::from_mqtt)), or a
/// platform's `TlsConnector`+`RawStreamFactory` pair (e.g. `TokioTlsConnector`+
/// `TokioRawStreamFactory`) for lazy connection via [`new()`](Self::new).
pub struct PrinterClient<
    MqttRawIO,
    MqttTls,
    MqttFactory,
    Timer = DummyTimer,
    FtpsRawIO = DummyRawIo,
    FtpsTls = DummyTls,
    FtpsFactory = DummyFactory,
    CameraRawIO = DummyRawIo,
    CameraTls = DummyTls,
    CameraFactory = DummyFactory,
> where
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
    pub(crate) mqtt: Option<MqttClient<MqttTls::Stream>>,
    /// The FTPS session, which holds no connector, factory or timer.
    ///
    /// Invariant: `ftps.is_some()` implies `ftps_config.is_some()`, since the session is
    /// disconnected and operated through the connector in `ftps_config`.
    pub(crate) ftps: Option<FtpsClient<FtpsTls::Stream>>,
    /// The FTPS connector and data-channel dialer. Connecting never moves anything out of it.
    pub(crate) ftps_config: Option<(FtpsTls, FtpsFactory)>,
    pub(crate) camera: Option<BinaryCameraStream<CameraTls::Stream>>,
    /// The port-6000 connector and dialer, shared by the camera (chamber-image models) and the
    /// file tunnel (the rest): no printer serves both, so one slot covers whichever applies.
    pub(crate) camera_config: Option<(CameraTls, CameraFactory)>,
    pub(crate) file_tunnel: Option<FileTunnelClient<CameraTls::Stream>>,
    pub(crate) mqtt_tls: MqttTls,
    pub(crate) mqtt_factory: MqttFactory,
    pub(crate) timer: Timer,
    /// Every field that doesn't depend on a type parameter, moved whole by each type-changing builder.
    pub(crate) core: ClientCore,
    pub(crate) _mqtt_raw_io: PhantomData<MqttRawIO>,
    pub(crate) _camera_raw_io: PhantomData<CameraRawIO>,
}

impl<MqttRawIO, MqttTls, MqttFactory>
    PrinterClient<
        MqttRawIO,
        MqttTls,
        MqttFactory,
        DummyTimer,
        DummyRawIo,
        DummyTls,
        DummyFactory,
        DummyRawIo,
        DummyTls,
        DummyFactory,
    >
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
{
    /// Creates a lazy client that defers MQTT connection until first use.
    ///
    /// The MQTT session is established automatically on the first method call that
    /// requires it (e.g. [`poll_telemetry()`](Self::poll_telemetry),
    /// [`request_pushall()`](Self::request_pushall)), or eagerly via
    /// [`connect_mqtt()`](Self::connect_mqtt). `tls`/`factory` mirror
    /// [`.with_ftps(tls, factory, timer)`](Self::with_ftps)'s call shape — `factory.dial()` opens the
    /// raw TCP socket, then `tls.connect()` wraps it in TLS.
    ///
    /// Without a [`TimerProvider`], command-response methods like
    /// [`get_version()`](Self::get_version) rely on a message-count safety valve
    /// instead of wall-clock timeouts. Chain [`.with_timer()`](Self::with_timer)
    /// for real timeouts.
    pub fn new(tls: MqttTls, factory: MqttFactory, identity: PrinterIdentity) -> Self {
        Self {
            mqtt: None,
            ftps: None,
            ftps_config: None,
            camera: None,
            camera_config: None,
            file_tunnel: None,
            mqtt_tls: tls,
            mqtt_factory: factory,
            timer: DummyTimer,
            core: ClientCore::new(identity),
            _mqtt_raw_io: PhantomData,
            _camera_raw_io: PhantomData,
        }
    }
}

impl<IO>
    PrinterClient<
        IO,
        PreConnected<IO>,
        PreConnected<IO>,
        DummyTimer,
        DummyRawIo,
        DummyTls,
        DummyFactory,
        DummyRawIo,
        DummyTls,
        DummyFactory,
    >
where
    IO: AsyncIo,
{
    /// Wraps an already-connected [`MqttClient`] in a `PrinterClient`.
    ///
    /// Use this when you have a pre-established MQTT session (tests, Embassy,
    /// or any context where the caller manages the connection). The resulting client uses
    /// [`PreConnected`] for both the MQTT `Tls` and `Factory` slots, which can't dial. Once the
    /// session is gone, after [`disconnect_mqtt()`](Self::disconnect_mqtt) or because a command
    /// or [`connect_all()`](Self::connect_all) found it poisoned and dropped it, connecting
    /// fails with [`SocketError::NotConnected`](crate::io::SocketError::NotConnected) until
    /// [`attach_mqtt()`](Self::attach_mqtt) supplies a new session.
    ///
    /// Being synchronous, this skips the connect-time `pushall` a dialled session gets, so
    /// connection-scoped telemetry stays `None` until the printer next reports it. Call
    /// [`request_pushall()`](Self::request_pushall) once to refill it. The sequence counter is
    /// reseeded when [`with_timer()`](Self::with_timer) supplies a real clock.
    pub fn from_mqtt(mqtt_client: MqttClient<IO>, model: PrinterModel) -> Self {
        let identity = PrinterIdentity {
            serial: String::from(mqtt_client.serial()),
            ip: String::new(),
            access_code: String::new(),
            model,
        };
        let mut client = Self::new(
            PreConnected(PhantomData),
            PreConnected(PhantomData),
            identity,
        );
        client.mqtt = Some(mqtt_client);
        client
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
    /// Increments and returns the next transaction/sequence identifier tracking commands.
    ///
    /// Stays below the 32-bit signed integer limit firmware parses [REF-MQTT-ENV], and on
    /// reaching it wraps back to `SEQUENCE_ID_FLOOR` rather than to 0, so a long session never
    /// drifts into the low range the printer's own `push_status` counter and other clients use.
    pub fn next_sequence_id(&mut self) -> u64 {
        self.mqtt_view().next_sequence_id()
    }

    /// Runs `MqttView::reseed_sequence_counter`.
    pub(crate) fn reseed_sequence_counter(&mut self) {
        self.mqtt_view().reseed_sequence_counter()
    }

    /// Sets the timeout used by command-response methods like [`get_version()`](Self::get_version) and [`get_k_profiles()`](Self::get_k_profiles); `None` disables it.
    ///
    /// The same value is the deadline after which a fire-and-forget command with no echo
    /// resolves as [`CommandOutcome::TimedOut`], measured from its publish. A command keeps the
    /// deadline in force when it was sent; changing this later does not move it. The default is
    /// [`DEFAULT_COMMAND_TIMEOUT`] (10 seconds), the same window write-zombie detection allows
    /// for an echo.
    ///
    /// The timeout needs a real clock ([`with_timer()`](Self::with_timer)). Without one this
    /// setting has no effect: a wait for a reply gives up once it has read 200 other messages,
    /// so a link that delivers nothing, and doesn't fail, holds it indefinitely. With a real
    /// clock, `None` leaves a wait bounded only by the printer answering or the connection
    /// failing.
    pub fn set_command_timeout(&mut self, timeout: Option<Duration>) {
        self.core.config.command_timeout = timeout;
    }

    /// Builder form of [`set_command_timeout()`](Self::set_command_timeout).
    #[must_use]
    pub fn with_command_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.core.config.command_timeout = timeout;
        self
    }

    /// Tells the client whether the printer's Developer Mode is on, instead of having it detected; `None` detects it.
    ///
    /// Changes nothing on the printer. It decides the [`ControlAccess`] the client reports, over
    /// anything the printer shows, until it is set again; it survives a reconnect. Useful for a P1
    /// or A1, which don't report the mode: it also saves the query the connect otherwise sends
    /// them to find out. If this changes the access, the next
    /// [`poll_telemetry()`](Self::poll_telemetry) returns it as
    /// [`TelemetryEvent::ControlAccess`].
    pub fn set_developer_mode_override(&mut self, developer_mode: Option<bool>) {
        self.core.config.developer_mode = developer_mode;
    }

    /// Builder form of [`set_developer_mode_override()`](Self::set_developer_mode_override).
    #[must_use]
    pub fn with_developer_mode_override(mut self, developer_mode: Option<bool>) -> Self {
        self.core.config.developer_mode = developer_mode;
        self
    }

    /// Runs `MqttView::dispatch`.
    pub(crate) async fn dispatch<T: Serialize>(
        &mut self,
        build: impl FnOnce(u64) -> T,
    ) -> Result<CommandHandle, Error> {
        self.mqtt_view().dispatch(build).await
    }

    /// Requests a full state dump from the printer [REF-MQTT-LIFECYCLE].
    ///
    /// Settles on publish: `pushall` has no echo, the state dump that follows is the answer.
    /// It arrives through [`poll_telemetry()`](Self::poll_telemetry) like any other report.
    ///
    /// **Refreshing a long session is the caller's job.** The client sends one `pushall` at
    /// connect and none after, so a session lives on the printer's incremental (`msg: 1`)
    /// reports, and anything a printer sends only in a full dump is as old as the connection.
    /// A caller that keeps printer state for a long session should call this on a timer.
    /// BambuStudio does so every 5 minutes for its selected printer, and the P1/A1 caution asks
    /// for no more often than that; bambuddy and ha-bambulab send one only on a user's refresh
    /// (`reference/03_mqtt_telemetry.md`, "Refreshing Full State During a Session").
    pub async fn request_pushall(&mut self) -> Result<CommandHandle, Error> {
        self.mqtt_view().request_pushall().await
    }

    /// Dispatches a PINGREQ keep-alive frame to maintain connection liveness.
    pub async fn send_ping(&mut self) -> Result<(), Error> {
        self.ensure_mqtt().await?;
        self.mqtt.as_mut().unwrap().send_ping(&self.timer).await
    }

    /// Keeps the MQTT connection alive and checks its liveness; call every [`KEEPALIVE_TICK_SECS`].
    ///
    /// For a loop that races [`poll_telemetry()`](Self::poll_telemetry) against other events
    /// in `select!`, where a branch that runs long can keep the poll from sending its pings:
    /// sends a PINGREQ if one is due, then advances
    /// [`tick_zombie_check()`](MqttClient::tick_zombie_check) by `KEEPALIVE_TICK_SECS`.
    ///
    /// An `Err` from either step means the connection is unusable — a failed write poisons
    /// it, and a zombie is dead by definition. Don't retry on it: a poisoned session is
    /// dropped and redialed by the next command (or `keepalive_tick()`), and a zombie by
    /// [`disconnect_mqtt()`](Self::disconnect_mqtt). While a poisoned session still holds
    /// messages already read, this leaves it for `poll_telemetry()` to deliver them first.
    ///
    /// It reads nothing and sends no `pushall`: to refresh a long session's state, see
    /// [`request_pushall()`](Self::request_pushall).
    pub async fn keepalive_tick(&mut self) -> Result<(), Error> {
        self.mqtt_view().keepalive_tick().await
    }

    /// Returns a reference to the printer's unique hardware serial number.
    pub fn serial(&self) -> &str {
        &self.core.config.identity.serial
    }

    /// Returns the resolved printer hardware model.
    pub fn model(&self) -> PrinterModel {
        self.core.config.identity.model
    }

    /// Returns the model quirks for this printer's resolved model.
    ///
    /// Equivalent to `client.model().quirks()` but skips the intermediate `model()` call —
    /// the single entry point for every model-level limit (`nozzle_temp_max()`, axis travel
    /// bounds, fan/AMS predicates, etc.). `bed_temp_max()` additionally needs the printer's
    /// mains region, which lives on the client, not the model — see
    /// [`is_220v_power()`](Telemetry::is_220v_power).
    ///
    /// This is the model's static row: it knows the model and nothing about what this printer
    /// has reported. Quirks whose answer depends on the machine's own report take a
    /// [`QuirkContext`](crate::quirks::QuirkContext) and cannot be called from here without one
    /// — use [`Telemetry::capabilities()`] for those, which supplies it from the cache.
    pub fn quirks(&self) -> &'static crate::quirks::ModelQuirks {
        self.core.config.identity.model.quirks()
    }

    /// Returns a read-only [`Telemetry`] handle over this client's telemetry cache.
    ///
    /// Cheap to build and a snapshot: call it per question rather than holding one across a
    /// [`poll_telemetry()`](Self::poll_telemetry). The borrow checker enforces that, since
    /// polling needs `&mut self`.
    #[must_use]
    pub fn telemetry(&self) -> Telemetry<'_> {
        Telemetry {
            state: &self.core.mqtt,
            config: &self.core.config,
            session_live: telemetry::session_is_live(&self.mqtt),
        }
    }

    /// Returns direct access to the underlying [`MqttClient`], auto-connecting if needed.
    ///
    /// Use this for sending custom MQTT payloads, managing zombie detection via
    /// [`tick_zombie_check()`](MqttClient::tick_zombie_check), or inspecting
    /// in-flight state — anything that [`PrinterClient`] doesn't expose directly.
    ///
    /// Pipelining multiple commands through this handle before awaiting a response forfeits
    /// write-zombie coverage beyond the first outstanding command: `tick_zombie_check()` tracks
    /// only one armed `(sequence_id, elapsed_secs)` pair at a time, so a second `publish_command`
    /// issued while the first is still unanswered gets no tracking of its own — if the broker
    /// acks the first but silently drops the second, the second can hang forever undetected.
    /// The default [`PrinterClient`] request flow awaits each command in turn and isn't affected.
    pub async fn mqtt(&mut self) -> Result<&mut MqttClient<MqttTls::Stream>, Error> {
        self.ensure_mqtt().await?;
        Ok(self.mqtt.as_mut().unwrap())
    }
}

impl<'a> Telemetry<'a> {
    /// Builds a [`QuirkContext`](crate::quirks::QuirkContext) from this client's cached state.
    ///
    /// A snapshot of whatever has been observed so far: `fun` and `fun2` from the last telemetry
    /// carrying them, `home_flag` (see `settings_home_flag_this_connection`) and firmware (from
    /// [`get_version()`](PrinterClient::get_version)) only as observed on the current connection. Fields
    /// never observed stay `None`, which quirks read as "the printer didn't say" rather than as
    /// a denial.
    ///
    /// Prefer [`capabilities()`](Self::capabilities) unless you need to hand the context to a
    /// quirk directly — for instance to ask what a *different* model would answer given this
    /// printer's report.
    #[must_use]
    pub fn quirk_context(&self) -> crate::quirks::QuirkContext<'a> {
        self.state.quirk_context()
    }

    /// Capability answers for this printer, with its cached telemetry already supplied.
    ///
    /// The entry point for "can this printer do X" — `client.telemetry().capabilities().foo()` needs no
    /// arguments and resolves against what the machine has actually reported, where
    /// `client.quirks().foo(..)` would make you assemble the context yourself. See
    /// [`Capabilities`] for which questions are answered here and which stay on
    /// [`quirks()`](PrinterClient::quirks).
    ///
    /// Cheap to build and a snapshot of the cache, so call it per question rather than holding
    /// one across a [`poll_telemetry()`](PrinterClient::poll_telemetry); see [`PrinterClient::telemetry()`].
    #[must_use]
    pub fn capabilities(&self) -> Capabilities<'a> {
        Capabilities::new(self.quirks(), self.quirk_context())
    }
}

impl<MqttRawIO, MqttTls, MqttFactory, Timer> MqttView<'_, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
{
    /// Same as [`PrinterClient::next_sequence_id`](PrinterClient::next_sequence_id).
    pub(crate) fn next_sequence_id(&mut self) -> u64 {
        let next = self.state.sequence_counter + 1;
        self.state.sequence_counter = if next >= crate::mqtt::commands::TASK_ID_MAX {
            SEQUENCE_ID_FLOOR
        } else {
            next
        };
        self.state.sequence_counter
    }

    /// Reseeds `sequence_counter` from the clock after a successful MQTT connect.
    ///
    /// Two independent sessions connecting to the same printer must not mint the same ids
    /// while both have commands in flight. The seed is the platform's wall clock when it has
    /// one ([`TimerProvider::unix_millis`]); a monotonic clock alone counts from its own epoch
    /// (timer construction, boot), which two processes started together share. Skipped under a
    /// timer with no real clock (`DummyTimer`, always 0): reseeding to a constant would recreate
    /// the collision this exists to prevent, and tests rely on the deterministic default.
    pub(crate) fn reseed_sequence_counter(&mut self) {
        if !self.timer.has_real_clock() {
            return;
        }
        let seed = self
            .timer
            .unix_millis()
            .unwrap_or_else(|| self.timer.now_millis());
        self.state.sequence_counter = sequence_id_from_seed(seed);
    }

    /// Polls the MQTT stream until `matcher` returns `Some(T)`, buffering non-matching messages for later retrieval via `poll_telemetry()` / `poll_raw()`.
    ///
    /// Checks previously-buffered messages (stashed by an earlier `poll_until()` call)
    /// for a match before reading from the wire — a leftover message from a prior
    /// request-response round-trip may already satisfy this call's `matcher`.
    ///
    /// The returned [`Claimed`] says how many buffered messages arrived before the match, so a
    /// reply's cache updates can be applied after theirs.
    ///
    /// Returns `Error::Timeout` once `timeout` elapses (`None` disables it). Under a timer with
    /// no real clock the deadline can't be measured, so `POLL_UNTIL_MAX_MESSAGES` buffered
    /// messages end the wait instead; with a real clock that count is not applied, since a busy
    /// link would otherwise time out a wait well inside its deadline.
    ///
    /// With a real clock the deadline is passed down as the read's wake time, because
    /// `poll_wire()` returns only for a PUBLISH: on a link that answers pings and publishes nothing
    /// it never returns (#864). Only the read is cut short, never a PINGREQ or PUBACK write, which
    /// would poison the session (#902); a write that blocks can hold the wait past `timeout` by up
    /// to `MQTT_WRITE_TIMEOUT_SECS`. The connect is bounded by the connect timeout instead.
    pub(crate) async fn poll_until<F, T>(
        &mut self,
        timeout: Option<Duration>,
        mut matcher: F,
    ) -> Result<Claimed<T>, Error>
    where
        F: FnMut(&MqttMessage) -> Option<T>,
    {
        self.ensure_mqtt().await?;

        if let Some(claimed) = self
            .client
            .as_mut()
            .unwrap()
            .take_pending_matching(&mut matcher)
        {
            return Ok(claimed);
        }

        let mut wait = WaitBudget::start(self.timer, timeout);
        let deadline_ms = wait.deadline_ms();
        loop {
            let client = self.client.as_mut().unwrap();
            let Some(msg) = client.poll_wire_until(self.timer, deadline_ms).await? else {
                // Every message read so far was checked as it arrived.
                return Err(Error::Timeout);
            };
            if let Some(value) = matcher(&msg) {
                return Ok(Claimed {
                    value,
                    older: client.pending_len(),
                    cached: false,
                });
            }
            client.push_pending(msg);
            wait.after_message(self.timer)?;
        }
    }

    /// [`poll_until()`](Self::poll_until) bounded by the configured command timeout.
    pub(crate) async fn poll_until_command_timeout<F, T>(
        &mut self,
        matcher: F,
    ) -> Result<Claimed<T>, Error>
    where
        F: FnMut(&MqttMessage) -> Option<T>,
    {
        self.poll_until(self.config.command_timeout, matcher).await
    }

    /// Publishes `payload`, whose echo key the caller has already read, on the current session.
    ///
    /// Doesn't call `ensure_mqtt()`, so it is safe from inside the connect path.
    pub(crate) async fn publish_payload(
        &mut self,
        payload: &[u8],
        echo: Option<crate::mqtt::client::EchoKey>,
    ) -> Result<(), Error> {
        let Some(mqtt) = self.client.as_mut() else {
            return Err(Error::Network(crate::io::SocketError::NotConnected));
        };
        mqtt.publish_keyed(payload, echo, self.timer)
            .await
            .map(|_packet_id| ())
    }

    /// Mints a sequence ID, builds the request with it, publishes it, and returns the [`CommandHandle`] naming it.
    ///
    /// Used by every fire-and-forget command method. `build` receives the freshly minted sequence
    /// ID and constructs the request struct; closures can capture whatever other locals a given
    /// command needs beyond `seq`. The handle's command name is read back from the serialized
    /// payload rather than passed in, so it is the name actually on the wire.
    pub(crate) async fn dispatch<T: Serialize>(
        &mut self,
        build: impl FnOnce(u64) -> T,
    ) -> Result<CommandHandle, Error> {
        // Connect before minting: `ensure_mqtt()` reseeds `sequence_counter` from the wall
        // clock on a successful lazy connect (see `connect.rs`), and MQTT connects lazily by
        // default — so minting first meant the first command of every session carried the
        // un-reseeded `SEQUENCE_ID_FLOOR + 1`, which is the exact collision between two
        // independent sessions the reseed exists to prevent. Idempotent: `ensure_mqtt()`
        // short-circuits when already connected.
        self.ensure_mqtt().await?;
        let seq = self.next_sequence_id();
        let req = build(seq);
        let payload = serialize(&req)?;
        // Read once here and handed to the publish, which needs the same key to arm write-zombie
        // correlation; parsing the payload a second time there cost a heap parse per command.
        let echo = crate::mqtt::client::echo_key(&payload).ok_or_else(|| {
            Error::Serialization(
                format!(
                    "{} serialized without a command name",
                    core::any::type_name::<T>()
                )
                .into(),
            )
        })?;
        let ack = if crate::mqtt::client::command_echoes(&echo.command) {
            AckExpectation::Echoes
        } else {
            AckExpectation::SettlesOnPublish
        };
        let command = echo.command.clone();
        self.publish_payload(&payload, Some(echo)).await?;
        // `next_sequence_id` keeps the counter below `TASK_ID_MAX` (`i32::MAX`), so this is lossless.
        let handle = CommandHandle::new(command, seq as u32, ack);
        let deadline_ms = self.command_deadline_ms();
        let in_print = payload.starts_with(PRINT_WRAPPER);
        self.state.commands.track(&handle, deadline_ms, in_print);
        Ok(handle)
    }

    /// Returns the monotonic deadline for a command published now, or `None` when none can be measured.
    ///
    /// `None` without a real clock (`DummyTimer` always reads 0) or with the command timeout
    /// disabled by [`set_command_timeout(None)`](PrinterClient::set_command_timeout).
    fn command_deadline_ms(&self) -> Option<u64> {
        if !self.timer.has_real_clock() {
            return None;
        }
        let timeout = self.config.command_timeout?;
        Some(
            self.timer
                .now_millis()
                .saturating_add(duration_millis(timeout)),
        )
    }

    /// Same as [`PrinterClient::request_pushall`](PrinterClient::request_pushall).
    pub async fn request_pushall(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(crate::mqtt::PushAllRequest::new).await
    }

    /// Same as [`PrinterClient::keepalive_tick`](PrinterClient::keepalive_tick).
    pub async fn keepalive_tick(&mut self) -> Result<(), Error> {
        // The `select!` branch that runs this may have just cancelled a poll during its PUBACK
        // write. Redialing now would drop the message that poll had read, so leave the session
        // for the next poll to take it from; the call after that redials (#834).
        if let Some(mqtt) = self.client.as_mut()
            && mqtt.is_poisoned()
            && mqtt.has_pending()
        {
            return Ok(mqtt.tick_zombie_check(KEEPALIVE_TICK_SECS)?);
        }
        self.ensure_mqtt().await?;
        let mqtt = self.client.as_mut().unwrap();
        mqtt.send_keepalive_if_due(self.timer).await?;
        Ok(mqtt.tick_zombie_check(KEEPALIVE_TICK_SECS)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::commands::TASK_ID_MAX;

    #[test]
    fn test_sequence_id_from_seed_stays_in_mintable_range() {
        for seed in [
            0,
            1,
            SEQUENCE_ID_FLOOR,
            TASK_ID_MAX - 1,
            TASK_ID_MAX,
            u64::MAX,
        ] {
            let id = sequence_id_from_seed(seed);
            assert!(
                (SEQUENCE_ID_FLOOR..TASK_ID_MAX).contains(&id),
                "seed {seed} mapped to {id}, outside [SEQUENCE_ID_FLOOR, TASK_ID_MAX)"
            );
        }
    }
}
