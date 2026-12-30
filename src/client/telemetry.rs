#[cfg(not(feature = "std"))]
use alloc::boxed::Box;
#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use crate::ams::clean_stale_tray_data;
use crate::diagnostics::{
    DecodedHmsAlert, DecodedPrintError, decode_hms_alert, decode_print_error,
};
use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::MqttMessage;
use crate::mqtt::client::{Claimed, PendingMessage};
use crate::quirks::DoorSensor;
use crate::quirks::context::light_bit;
use crate::types::control::FanTarget;
use crate::types::telemetry::merge::{keep_new, merge_keyed, merge_opt};
use crate::types::telemetry::{
    AirPurifierTelemetry, FULL_REPORT_MIN_KEYS, FanStrings, HeaterTemps, NozzleTemps, RefillInfo,
    bits, decode_bed_temperatures, decode_fan_percent, decode_nozzle_temperatures, print_key_count,
    round_temp, unpack_temperature,
};
use crate::types::{
    AmsStatusReport, DeviceTelemetry, HmsEntry, IpcamTelemetry, PrinterTelemetry, SdcardState,
    TelemetryReport, VirtualTray, XcamTelemetry,
};

use super::command::{
    AckExpectation, CommandEcho, CommandHandle, CommandOutcome, CommandResolution,
    PUSH_STATUS_COMMAND, decode_verdict, is_telemetry_command, parse_command_echo,
};
use super::print_options::ReplySettings;
use super::types::{PrintProgress, TelemetryEvent};
use super::{ClientConfig, MqttState, MqttView, PrinterClient};
use crate::mqtt::commands::{GetVersionRequest, ProjectFileRequest, PromptSoundRequest};
use crate::types::VersionInfo;
use crate::types::control::{PrintSpeed, PrintStatus};

/// What one wire message holds, decided once for both the cache and the event it becomes.
enum ParsedMessage {
    /// A command echo with its decoded verdict.
    Echo(Box<CommandEcho>, CommandOutcome),
    Report(Box<TelemetryReport>),
    /// Neither, including non-JSON.
    Other,
}

impl ParsedMessage {
    fn parse(payload: &[u8]) -> Self {
        let report = serde_json::from_slice::<TelemetryReport>(payload).ok();
        // The bulk of traffic is telemetry pushes, which say so in `print.command`; only other
        // frames pay for the second, echo-shaped read.
        let is_push = report.as_ref().is_some_and(|report| {
            report
                .print
                .as_ref()
                .and_then(|print| print.command.as_deref())
                .is_some_and(is_telemetry_command)
        });
        if !is_push && let Some(echo) = parse_command_echo(payload) {
            let verdict = decode_verdict(&echo);
            return Self::Echo(Box::new(echo), verdict);
        }
        report.map_or(Self::Other, |report| Self::Report(Box::new(report)))
    }
}

/// Cached "last-observed" telemetry values, updated by `PrinterClient::poll_telemetry()`.
/// Each field independently keeps its most recently observed value — a telemetry message
/// that omits a field leaves the previously-cached value in place (see the accessor methods
/// on `PrinterClient` for the public read API over this cache).
#[derive(Debug, Clone, Default)]
pub(crate) struct TelemetryCache {
    pub(crate) last_home_flag: Option<u32>,
    /// `PrinterClient::connection_generation` in effect when `last_home_flag` was last
    /// written. The homing accessors refuse a flag stamped with a stale generation; the
    /// mains-region read (`is_220v_power`) deliberately does not, because mains wiring is a
    /// fixed property of the physical printer and cannot change across a reconnect to the
    /// same unit — letting it go cold would fall back to the conservative 110 °C bed clamp
    /// for no gain. The two share a field but not a fate; do not collapse them.
    pub(crate) last_home_flag_generation: Option<u32>,
    /// `connection_generation` when `device.holder.stat` was last reported. The rack checks
    /// (`client/rack.rs`) read a status from an earlier connection as unreported: `start_print`
    /// must not refuse on it, and it must not let a rack motion through.
    pub(crate) last_rack_stat_generation: Option<u32>,
    /// The same for the rack's reading count in `device.nozzle.state`, which can arrive without
    /// the status.
    pub(crate) last_rack_reading_generation: Option<u32>,
    /// The same for the hotend list in `device.nozzle.info`.
    pub(crate) last_nozzle_info_generation: Option<u32>,
    /// The same for `device.extruder.state`, whose bit 19 says the extruder is busy loading.
    pub(crate) last_extruder_state_generation: Option<u32>,
    pub(crate) last_gcode_state: Option<String>,
    /// `connection_generation` when `last_gcode_state` was last reported. Only the job start,
    /// calibration cancel and rack motion checks compare it; `Telemetry::print_status()` keeps the
    /// value across a reconnect.
    pub(crate) last_gcode_state_generation: Option<u32>,
    /// `print.print_type`, which tells a calibration (`"system"`) from a print.
    pub(crate) last_print_type: Option<String>,
    /// `connection_generation` when `last_print_type` was last reported. `cancel_calibration`
    /// must not refuse on a value from an earlier connection.
    pub(crate) last_print_type_generation: Option<u32>,
    /// `print.ams_status`, whose main status (bits 8-15) says a filament change or cold pull runs.
    pub(crate) last_ams_status: Option<i32>,
    /// `connection_generation` when `last_ams_status` was last reported. `start_print` must not
    /// refuse on a value from an earlier connection.
    pub(crate) last_ams_status_generation: Option<u32>,
    pub(crate) last_door_open: Option<bool>,
    /// Top cover state from `stat` bit 24; only written on models whose door sensor is `DoorSensor::Stat`.
    pub(crate) last_top_cover_open: Option<bool>,
    pub(crate) last_print_error: Option<u32>,
    // Echoed back by the error-dialog commands (`ignore`, error-aware `resume`/`stop`), as
    // BambuStudio's `command_hms_*` do; `job_id` is sparse in telemetry, so it is cached.
    pub(crate) last_job_id: Option<String>,
    // `print.job_attr`, cached because partial frames omit it. Gates every remote resume, see
    // `MqttState::check_remote_resume`.
    pub(crate) last_job_attr: Option<u32>,
    pub(crate) last_subtask_name: Option<String>,
    pub(crate) last_nozzle_diameter: Option<String>,
    pub(crate) last_nozzle_type: Option<String>,
    pub(crate) last_sdcard: Option<SdcardState>,
    pub(crate) last_progress: PrintProgress,
    pub(crate) last_bed_temper: Option<f64>,
    pub(crate) last_bed_target_temper: Option<f64>,
    pub(crate) last_device: Option<DeviceTelemetry>,
    pub(crate) last_ams: Option<AmsStatusReport>,
    pub(crate) last_vt_tray: Option<VirtualTray>,
    pub(crate) last_vir_slot: Option<Vec<VirtualTray>>,
    // `print.RefillInfo`, replaced wholesale by any push that carries the key.
    pub(crate) last_refill_info: Option<RefillInfo>,
    /// The last readable flat `nozzle_temper`.
    pub(crate) last_nozzle_temper: Option<f64>,
    /// Whether the latest `nozzle_temper` sent couldn't be read.
    pub(crate) last_nozzle_temper_unreadable: bool,
    /// Whether a `nozzle_temper` arrived after the last report that carried an extruder `temp`.
    pub(crate) nozzle_temper_newer_than_entry: bool,
    pub(crate) last_nozzle_target_temper: Option<f64>,
    pub(crate) last_chamber_temper: Option<f64>,
    pub(crate) last_hms: Option<Vec<HmsEntry>>,
    pub(crate) last_cooling_fan_speed: Option<String>,
    pub(crate) last_big_fan1_speed: Option<String>,
    pub(crate) last_big_fan2_speed: Option<String>,
    pub(crate) last_heatbreak_fan_speed: Option<String>,
    pub(crate) last_spd_lvl: Option<u8>,
    pub(crate) last_spd_mag: Option<u16>,
    pub(crate) last_wifi_signal: Option<String>,
    // Caches print.net.conf so PrinterClient::is_ethernet_active() (the confirmed-
    // authoritative source) is reachable through the cached client pipeline, not
    // only via a raw TelemetryReport parse.
    pub(crate) last_net_conf: Option<u32>,
    pub(crate) last_ipcam: Option<IpcamTelemetry>,
    // Cached because `print.xcam` is pushall-only: without this, every accessor would read
    // `None` on the incremental frames that make up the bulk of the stream.
    pub(crate) last_xcam: Option<XcamTelemetry>,
    // The `fun2` capability bitfield arrives on pushall and is absent from most incremental
    // frames, so it needs the same caching `xcam` does to be readable on a command path.
    pub(crate) last_fun2: Option<String>,
    // `fun`, cached like `fun2`: its `print_option` support bits feed `quirk_context()`.
    pub(crate) last_fun: Option<String>,
    // `home_flag` as trusted for settings and capability bits. Once a printer has sent `cfg`,
    // only from full status reports (`FULL_REPORT_MIN_KEYS`): those families (H2D among them)
    // also send heartbeat frames with a partial `home_flag`. P1 and A1 send no `cfg`, and their
    // diff frames carry a complete one (`tests/mocks/P1S_print_sequence.ndjson`), so every
    // status frame counts there. The `print_option` getters and support bits read this, never
    // `last_home_flag`. The getters ignore the generation, since a setting persists across a
    // reconnect; `quirk_context()` honors it, as for firmware.
    pub(crate) last_settings_home_flag: Option<u32>,
    pub(crate) last_settings_home_flag_generation: Option<u32>,
    // Setting values from accepted `print_option` replies, cleared by the next status frame
    // carrying `cfg` or a trusted `home_flag` — see `ReplySettings`.
    pub(crate) reply_settings: ReplySettings,
    // The top-level `print.cfg` settings bitmask. Kept across reconnects: whether a printer sends
    // `cfg` at all is a fixed property of the printer, and once it has, the `print_option`
    // getters read `cfg` alone.
    pub(crate) last_cfg: Option<String>,
    // The top-level `print.aux` hex string, cached because incremental frames omit it. Its bit 37
    // reports the air purifier fitted, which gates `set_air_purifier_gear`.
    pub(crate) last_aux: Option<String>,
    // The OTA firmware version, from a `get_version` round trip rather than from telemetry —
    // several capabilities are gated on it, and a caller should not have to re-query per check.
    pub(crate) last_firmware: Option<String>,
    // `connection_generation` when `last_firmware` was fetched. An OTA update reboots the
    // printer and forces a reconnect, so a version from an earlier connection is not trusted.
    pub(crate) last_firmware_generation: Option<u32>,
    // Whether the firmware uses BambuStudio's "np" payload format (`PrinterTelemetry::reports_np_format`).
    // `Some(true)` is sticky: a partial frame lacking the probe fields must not downgrade it.
    // `Some(false)` is set only from a `push_status` frame while nothing better is known.
    pub(crate) last_np_format: Option<bool>,
    // Whether the firmware sends the `cfg`/`fun`/`aux`/`stat` probe alone (BambuStudio's
    // `is_enable_np`, `PrinterTelemetry::reports_np_payload`), without `flag3` bit 9. Same sticky
    // rules as `last_np_format`. Selects `extrude`'s command.
    pub(crate) last_np_payload: Option<bool>,
    // `print.support_flow_calibration` and `print.cali_version`, cached like `fun2` for
    // `quirk_context()`: neither is on every incremental frame.
    pub(crate) last_support_flow_calibration: Option<bool>,
    pub(crate) last_cali_version: Option<i32>,
    // `print.flag3`, cached for `quirk_context()`: filament settings during a print, and the only
    // reported timelapse-memory bit on printers that send no `fun2`.
    pub(crate) last_flag3: Option<u32>,
    // `print.support_filament_remain_edit` and `..._rfid`, should a printer send them; the
    // model's quirks answer otherwise. Read by `filament_weight_edit_support()`.
    pub(crate) last_support_filament_remain_edit: Option<bool>,
    pub(crate) last_support_filament_remain_edit_rfid: Option<bool>,
    // The running job's identity for `job_plate()` (`client/job.rs`): `gcode_file`, the
    // `plate_idx` reported for that file (dropped when the file changes), and the plate of the
    // start command the printer echoed for it.
    pub(crate) last_gcode_file: Option<String>,
    pub(crate) last_plate_idx: Option<u32>,
    pub(crate) last_job_start: Option<super::job::JobStart>,
    // Every `lights_report` node seen in any frame, one bit per `LedNode` (see `light_bit`).
    // A light never disappears, so this is a union and survives reconnects.
    pub(crate) reported_lights: u8,
    // Whether a full status report (`FULL_REPORT_MIN_KEYS`) has carried `lights_report`. An
    // incremental frame may list only the node that changed, so only a full one makes the set
    // above complete.
    pub(crate) lights_list_complete: bool,
    // The connection a full status report (`FULL_REPORT_MIN_KEYS`) last arrived on. Read by
    // `Telemetry::has_full_report()`.
    pub(crate) last_full_report_generation: Option<u32>,
}

/// Maps a command outcome that is known before its reply arrived to the error `await_reply` returns.
fn reply_error_for(outcome: CommandOutcome) -> Error {
    match outcome {
        CommandOutcome::TimedOut => Error::Timeout,
        CommandOutcome::ConnectionLost => Error::Network(crate::io::SocketError::NotConnected),
        _ => Error::InvalidArgument("reply already delivered".into()),
    }
}

/// What a poll found before reading the wire.
pub(crate) enum BeforeRead {
    /// An event that needs no read.
    Event(TelemetryEvent),
    /// A buffered message the caller must not see. Its effects are applied; go round again.
    Hidden,
    /// Nothing, and the session is connected: the next event has to come off the wire.
    Read,
}

/// A read-only snapshot of the telemetry cache, with the model's quirks.
///
/// Obtain it from [`PrinterClient::telemetry()`] or, while the client is split by
/// [`channels()`](PrinterClient::channels), from [`MqttView::telemetry()`]. Reports carry only
/// changed fields, so merged state such as [`sdcard_status()`](Self::sdcard_status) comes from
/// here rather than from the last report. The handle is `Copy`, and the references its getters
/// return outlive it.
#[derive(Clone, Copy)]
pub struct Telemetry<'a> {
    pub(crate) state: &'a MqttState,
    pub(crate) config: &'a ClientConfig,
    /// Whether the client held a usable MQTT session when the handle was made (`session_is_live`).
    pub(crate) session_live: bool,
}

/// Whether `session` is one the next command would be sent on, rather than redial first.
pub(crate) fn session_is_live<S: AsyncIo>(session: &Option<crate::mqtt::MqttClient<S>>) -> bool {
    session.as_ref().is_some_and(|mqtt| !mqtt.is_poisoned())
}

impl Telemetry<'_> {
    /// Whether a value stamped with `generation` was reported on the MQTT session still in use.
    ///
    /// The generation alone doesn't say so: a poisoned session keeps it until the redial.
    pub(crate) fn on_live_session(&self, generation: Option<u32>) -> bool {
        self.session_live && generation == Some(self.state.connection_generation)
    }

    /// The print state when this session reported it and it is busy, `None` otherwise.
    pub(crate) fn live_busy_status(&self) -> Option<PrintStatus> {
        self.print_status().filter(|status| {
            status.is_busy() && self.on_live_session(self.state.cache.last_gcode_state_generation)
        })
    }

    /// `print.print_type`, `None` unless it was reported on the live session.
    pub(crate) fn live_print_type(&self) -> Option<&str> {
        let cache = &self.state.cache;
        cache
            .last_print_type
            .as_deref()
            .filter(|_| self.on_live_session(cache.last_print_type_generation))
    }

    /// Returns the model quirks row, as [`PrinterClient::quirks()`] does.
    pub(crate) fn quirks(&self) -> &'static crate::quirks::ModelQuirks {
        self.config.identity.model.quirks()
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
    /// Pulls the next telemetry event from the MQTT channel.
    ///
    /// Returns, in order of precedence:
    ///
    /// - [`TelemetryEvent::ControlAccess`] when whether the printer accepts this client's
    ///   commands changed since the client last said so, right after the event that changed it.
    ///   It needs no connection. A change made by a reply that a waiting method such as
    ///   [`await_ack()`](Self::await_ack) read comes after the messages that arrived before it.
    /// - [`TelemetryEvent::Command`] for a command outcome that needs no message — a command
    ///   past its deadline, or one lost to a disconnect — before touching the wire.
    /// - [`TelemetryEvent::Command`] for an echo answering a command this client published,
    ///   with the printer's verdict decoded.
    /// - [`TelemetryEvent::Unknown`] for any other command echo, under any wrapper (`print`,
    ///   `system`, `info`): another client's command, or a response a request method such as
    ///   [`get_version()`](Self::get_version) did not claim. An echo shares envelopes and field
    ///   names with telemetry (`extrusion_cali_get`'s reply carries `nozzle_diameter`), so it is
    ///   never read as a report.
    /// - [`TelemetryEvent::Report`] if the payload deserializes as telemetry, else `Unknown`.
    ///
    /// Drains any internally buffered messages (from command-response round-trips) before
    /// reading from the wire. A command that reaches its deadline while this call waits on the
    /// wire is returned then, whether or not anything arrives.
    ///
    /// A link that delivers nothing at all, not even ping replies, fails with
    /// [`Error::Network`] (`TimedOut`) once polls have waited 30 s since the last packet. Polls
    /// cancelled in a `select!` count towards that; time spent not polling doesn't. A link that
    /// answers this call's keepalives but publishes nothing holds the call for as long as that
    /// lasts; use [`poll_telemetry_until()`](Self::poll_telemetry_until) for a bounded wait.
    /// Both limits need a real clock ([`with_timer()`](Self::with_timer)).
    ///
    /// Cancellation-safe in a `select!`: outcome bookkeeping happens only after the wire read
    /// has returned, never across an await.
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// loop {
    ///     match printer.poll_telemetry().await? {
    ///         TelemetryEvent::Report(report, _raw) => {
    ///             // `report.print` is an Option — absent on a report that carries only
    ///             // top-level `device` data.
    ///             if let Some(print) = &report.print {
    ///                 println!("Printer state: {:?}", print.gcode_state);
    ///             }
    ///         }
    ///         TelemetryEvent::Command(resolution, _raw) => {
    ///             println!("{}: {:?}", resolution.handle.command(), resolution.outcome);
    ///         }
    ///         TelemetryEvent::ControlAccess(access) => println!("{access}"),
    ///         TelemetryEvent::Unknown(_) => {}
    ///     }
    /// }
    /// ```
    pub async fn poll_telemetry(&mut self) -> Result<TelemetryEvent, Error> {
        self.mqtt_view().poll_telemetry().await
    }

    /// Waits for the outcome of one command this client published, reading the wire until its echo arrives or its time runs out.
    ///
    /// The inline counterpart to receiving [`TelemetryEvent::Command`] from
    /// [`poll_telemetry()`](Self::poll_telemetry), for scripts that send one command and act on
    /// the answer. Messages read while waiting are buffered and still delivered by later
    /// `poll_telemetry()` calls, and the outcome returned here is not delivered again as an
    /// event.
    ///
    /// An accepted `print_option` or `project_file` (print start) reply claimed here is applied
    /// to the cache at once, after the messages buffered ahead of it. The
    /// [`telemetry()`](Self::telemetry) getters can then be ahead of the
    /// [`TelemetryEvent::Report`] events still waiting for `poll_telemetry()`.
    ///
    /// - A command that never echoes returns [`CommandOutcome::SettledOnPublish`] at once.
    /// - A command whose outcome is already known returns it at once — including one the
    ///   caller's event loop has already received, for the most recent 32 outcomes.
    /// - Otherwise waits up to [`set_command_timeout()`](Self::set_command_timeout) from this
    ///   call and returns [`CommandOutcome::TimedOut`] if no echo arrives. Without a real clock
    ///   the wait is bounded only by the 200-message safety valve, which also ends a wait early
    ///   on a busy link. With one, a link that takes no more data can hold a keep-alive or an
    ///   acknowledgement this call is sending for up to 30 s past the timeout; a keep-alive that
    ///   can't be sent ends the wait with [`Error::Network`] (`TimedOut`) instead.
    ///
    /// **Blocks the caller's event loop for up to the timeout.** A UI should consume
    /// `TelemetryEvent::Command` from its existing `poll_telemetry()` loop instead.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for a handle whose outcome this client no longer holds — it
    /// was delivered more than 32 outcomes ago, already returned by an earlier `await_ack`, or
    /// dropped undelivered because the caller let more than 200 pile up without polling.
    /// Transport errors from reading the wire are returned as-is; the command then resolves as
    /// [`CommandOutcome::ConnectionLost`] once the session is re-established. If the session is
    /// redialed by this call (the old one was poisoned), the wait ends at once with
    /// `Ok(CommandOutcome::ConnectionLost)`, which is then not delivered again by
    /// `poll_telemetry()`.
    pub async fn await_ack(&mut self, handle: &CommandHandle) -> Result<CommandOutcome, Error> {
        self.mqtt_view().await_ack(handle).await
    }

    /// Runs `MqttView::await_reply`.
    pub(crate) async fn await_reply(
        &mut self,
        handle: &CommandHandle,
    ) -> Result<MqttMessage, Error> {
        self.mqtt_view().await_reply(handle).await
    }

    /// Polls telemetry until `done` holds for this client's cache (read through a [`Telemetry`] handle), or `timeout` passes; returns whether `done` was reached.
    ///
    /// `done` is checked before each poll, so an already-satisfied condition returns at once
    /// without touching the wire. Events read along the way update the cache as
    /// [`poll_telemetry()`](Self::poll_telemetry) always does, and are otherwise dropped — use
    /// `poll_telemetry()` directly to see them. Only a changed
    /// [`ControlAccess`](super::ControlAccess) is kept, for the next `poll_telemetry()`.
    ///
    /// `timeout` is measured on this client's timer and cuts the read itself short, so the wait
    /// ends on time on a link that has stopped publishing. It doesn't cut short a keep-alive or an
    /// acknowledgement being sent, which would cost the session: on a link that takes no more data
    /// the wait can end up to 30 s after `timeout`, with [`Error::Network`] (`TimedOut`) if a
    /// keep-alive can't be sent. A link that delivers nothing at all, not even ping replies, fails
    /// the read with [`Error::Network`] (`TimedOut`) after about 30 s of waiting, earlier polls
    /// since the last packet included, even if `timeout` has not passed. A read cut off mid-frame
    /// resumes on the next poll, as for any cancelled
    /// [`poll_telemetry()`](Self::poll_telemetry). A connect this needs (a client not yet
    /// connected, or a poisoned session) is not cut short: it runs to completion under the connect
    /// timeout ([`with_connect_timeout()`](Self::with_connect_timeout)), so a short `timeout`
    /// still leaves the client connected, and the wait can end up to that long after `timeout`.
    /// Without a real clock ([`with_timer()`](Self::with_timer)) the elapsed time can't be
    /// measured and the wait ends after the same 200-message backstop `get_version()` uses.
    ///
    /// # Errors
    ///
    /// Connect and transport errors.
    pub async fn poll_telemetry_until(
        &mut self,
        timeout: core::time::Duration,
        mut done: impl FnMut(Telemetry<'_>) -> bool,
    ) -> Result<bool, Error> {
        if !self.timer.has_real_clock() {
            // Nothing can be measured, so count messages instead.
            let mut wait = super::WaitBudget::start(&self.timer, Some(timeout));
            loop {
                if done(self.telemetry()) {
                    return Ok(true);
                }
                self.mqtt_view().next_message_event().await?;
                if let Err(Error::Timeout) = wait.after_message(&self.timer) {
                    return Ok(done(self.telemetry()));
                }
            }
        }
        // Saturates: `timeout` may be `Duration::MAX`.
        let deadline_ms = self
            .timer
            .now_millis()
            .saturating_add(super::duration_millis(timeout));
        loop {
            if done(self.telemetry()) {
                return Ok(true);
            }
            if self.timer.now_millis() >= deadline_ms {
                return Ok(false);
            }
            let mut view = self.mqtt_view();
            // Checked again before the read: the connect may have used up the time.
            if !matches!(view.event_before_read().await?, BeforeRead::Read)
                || view.timer.now_millis() >= deadline_ms
            {
                continue;
            }
            // `None` (this deadline, or a command's) needs nothing here: the next pass handles both.
            view.read_event(Some(deadline_ms)).await?;
        }
    }

    /// Requests a full state dump and waits until the cache holds a `gcode_state`, or `timeout` passes; returns whether it does.
    ///
    /// A `pushall` reply carries `gcode_state`, so this waits for the reply on a cold cache; on a
    /// cache that already holds one it returns at once without waiting for the new dump. For
    /// a field that only some frames carry (an AMS unit's type, say), follow this with
    /// [`poll_telemetry_until()`](Self::poll_telemetry_until) on that field. Incremental reports
    /// can carry `gcode_state` too, so this can return before the dump arrives; to wait for the
    /// dump itself, poll until [`has_full_report()`](Telemetry::has_full_report).
    pub async fn refresh_state(&mut self, timeout: core::time::Duration) -> Result<bool, Error> {
        self.request_pushall().await?;
        self.poll_telemetry_until(timeout, |t| t.print_status().is_some())
            .await
    }

    /// Pulls the next raw MQTT message without deserialization.
    ///
    /// Bypasses command-outcome tracking: an echo read here is not matched to its command, so
    /// that command later resolves as [`CommandOutcome::TimedOut`] instead. Don't mix this with
    /// [`poll_telemetry()`](Self::poll_telemetry) while commands are outstanding.
    pub async fn poll_raw(&mut self) -> Result<MqttMessage, Error> {
        self.mqtt_view().poll_raw().await
    }
}

impl<'a> Telemetry<'a> {
    /// Returns the printer's high-level activity classification as of the last-observed `gcode_state` telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    /// `None` means no telemetry carrying `gcode_state` has been observed yet.
    pub fn print_status(&self) -> Option<PrintStatus> {
        self.state
            .cache
            .last_gcode_state
            .as_deref()
            .map(PrintStatus::from_gcode_state)
    }

    /// Returns whether a full status report has arrived on the current MQTT connection.
    ///
    /// Incremental reports carry only changed fields, so before a full one a `None` from another
    /// getter may only mean "not sent yet". Poll until this holds before a command whose safety
    /// check reads the cache, such as [`extrude()`](PrinterClient::extrude) or
    /// [`resume_print()`](PrinterClient::resume_print). A `pushall`
    /// ([`request_pushall()`](PrinterClient::request_pushall)) asks for one, and each new
    /// connection the client makes sends one by itself. `false` without a session, or with one a
    /// failed write has broken, which the next poll replaces.
    ///
    /// Judged by size, more than 30 `print` keys, as bambuddy does: captured full reports carry
    /// 63 to 108, and a P1S's incremental ones up to 13.
    pub fn has_full_report(&self) -> bool {
        self.on_live_session(self.state.cache.last_full_report_generation)
    }

    /// Returns the job attribute bitmask (`print.job_attr`) as of the last-observed telemetry that carried one.
    ///
    /// Its job state is what [`resume_print()`](PrinterClient::resume_print) refuses on, see
    /// [`PrinterTelemetry::job_attr`]. `None` before any telemetry carried it; captured P1 and A1
    /// full reports don't.
    pub fn job_attr(&self) -> Option<u32> {
        self.state.cache.last_job_attr
    }

    /// Returns the active job's name (`subtask_name`) as of the last-observed telemetry; `None` before any carried it.
    pub fn subtask_name(&self) -> Option<&'a str> {
        self.state.cache.last_subtask_name.as_deref()
    }

    /// Returns the legacy single-nozzle `(nozzle_diameter, nozzle_type)` strings as of the last-observed telemetry.
    ///
    /// Pre-IDEX models report the fitted nozzle this way; newer ones report per-nozzle entries
    /// under [`device()`](Self::device) instead.
    pub fn legacy_nozzle(&self) -> (Option<&'a str>, Option<&'a str>) {
        (
            self.state.cache.last_nozzle_diameter.as_deref(),
            self.state.cache.last_nozzle_type.as_deref(),
        )
    }

    /// Returns the SD-card state as of the last-observed telemetry that carried one — see [`PrinterTelemetry::sdcard_status`].
    pub fn sdcard_status(&self) -> Option<SdcardState> {
        self.state.cache.last_sdcard
    }

    /// Returns the merged `device` telemetry (nozzles, extruders, airduct, chamber controller) as of the last-observed telemetry.
    ///
    /// `None` before any telemetry carried a `device` object, from either wire location.
    pub fn device(&self) -> Option<&'a DeviceTelemetry> {
        self.state.cache.last_device.as_ref()
    }

    /// Returns the air purifier (APS) state as of the last-observed `device.aps`.
    ///
    /// `None` until a `device` object carrying `aps` has been seen. Whether the accessory is
    /// fitted is [`air_purifier_present()`](Self::air_purifier_present).
    pub fn air_purifier(&self) -> Option<&'a AirPurifierTelemetry> {
        self.state.cache.last_device.as_ref()?.aps.as_ref()
    }

    /// Returns whether an air purifier (APS) is fitted, from the last-observed `print.aux` bit 37.
    ///
    /// `None` until a frame carrying `aux` has been seen — distinct from `Some(false)`, a
    /// reported absence. Which printers accept the accessory is not recorded.
    pub fn air_purifier_present(&self) -> Option<bool> {
        bits::hex_bit(
            self.state.cache.last_aux.as_deref()?,
            bits::AUX_AIR_PURIFIER_BIT,
        )
    }

    /// Returns whether a Filament Track Switch is installed, from the last-observed `print.aux` bit 29.
    ///
    /// `None` until a frame carrying `aux` has been seen, which is distinct from `Some(false)`,
    /// a reported absence. Whether a load must name its hotend also depends on the AMS units'
    /// inlet bindings; ask [`load_extruder_requirement()`](Self::load_extruder_requirement).
    pub fn filament_switch_installed(&self) -> Option<bool> {
        bits::hex_bit(
            self.state.cache.last_aux.as_deref()?,
            bits::AUX_FILAMENT_SWITCH_BIT,
        )
    }

    /// Returns whether the printer reports a supported hotend rack, from the last-observed `print.fun` bit 60.
    ///
    /// `None` until a frame carrying `fun` has been seen.
    pub fn nozzle_rack_supported(&self) -> Option<bool> {
        bits::hex_bit(
            self.state.cache.last_fun.as_deref()?,
            bits::FUN_NOZZLE_RACK_BIT,
        )
    }

    /// Returns whether the door was open as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    ///
    /// Returns `None` on models without a door sensor (`ModelQuirks::door_sensor()` is
    /// `DoorSensor::None`, e.g. A1/A2) — distinct from `Some(false)`, which means a
    /// sensor-equipped model's telemetry confirms the door is closed. Also `None` before any
    /// telemetry carrying the model's door field has been observed.
    pub fn is_door_open(&self) -> Option<bool> {
        self.state.cache.last_door_open
    }

    /// Returns whether the top cover was open as of the last-observed `stat` telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    ///
    /// Reads `stat` bit 24 [REF-NET-DOOR], so `None` unless the model's door sensor is
    /// `DoorSensor::Stat` (H2/P2/X2 series), and before any `stat` has been observed. Distinct
    /// from `Some(false)`, which means the cover is closed. Left and right door sensors (bits
    /// 25-26) are not exposed: no model is known to report them.
    pub fn is_top_cover_open(&self) -> Option<bool> {
        if self.quirks().door_sensor() != DoorSensor::Stat {
            return None;
        }
        self.state.cache.last_top_cover_open
    }

    /// Returns the printer's mains region as of the last-observed `home_flag` telemetry.
    /// `None` means no telemetry carrying `home_flag` has been observed yet — distinct from
    /// `Some(false)`. Feed this straight into
    /// [`ModelQuirks::bed_temp_max`](crate::quirks::ModelQuirks::bed_temp_max) (reachable via
    /// [`PrinterClient::quirks()`](super::PrinterClient::quirks)) to read a printer's bed
    /// ceiling before issuing a command; `set_bed_temperature` uses this same accessor.
    pub fn is_220v_power(&self) -> Option<bool> {
        self.state.cache.last_home_flag.map(bits::is_220v)
    }

    /// Returns the decoded active print-error fault as of the last-observed `print_error` telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    ///
    /// `None` covers both "no telemetry carrying `print_error` observed yet" and "the
    /// register reads 0 (no fault)" — both warrant the same caller action, so they are not
    /// distinguished here.
    pub fn active_fault(&self) -> Option<DecodedPrintError> {
        decode_print_error(self.state.cache.last_print_error?)
    }

    /// Returns the print progress snapshot as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    /// Each field independently tracks its own "last observed" value — see [`PrintProgress`]'s doc
    /// comment.
    ///
    /// The printer keeps reporting the previous print's percentage while the next one prepares, so
    /// a new print can show 100 until it starts running. Treat the percentage as 0 while
    /// `gcode_state` is `PREPARE` or `SLICING`.
    pub fn print_progress(&self) -> PrintProgress {
        self.state.cache.last_progress
    }

    /// Returns the bed's temperatures as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)); `None` before any telemetry carrying them.
    ///
    /// Shares its cross-model decode logic with
    /// [`TelemetryReport::bed_temperatures()`](crate::types::TelemetryReport::bed_temperatures) —
    /// use that method instead if you already have a fresh `TelemetryReport` in hand.
    pub fn bed_temperatures(&self) -> Option<HeaterTemps> {
        decode_bed_temperatures(
            self.state.cache.last_device.as_ref(),
            self.state.cache.last_bed_temper,
            self.state.cache.last_bed_target_temper,
        )
    }

    /// Returns the cached AMS/tray status report as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    /// `None` means no telemetry carrying `print.ams` has been observed yet.
    ///
    /// This is the **raw** merged cache — every field independently keeps its most recently
    /// observed value ([`AmsStatusReport::merge_from`](crate::types::telemetry::ams::AmsStatusReport)-level
    /// detail), but stale per-tray material fields (`tray_type`, `tray_color`, `remain`, etc.)
    /// are **not** proactively cleared when a slot empties — confirmed against BambuStudio's
    /// own `DevFilaSystem.cpp`, whose structural equivalent (`DevAmsTray::reset()`) is dead
    /// code with zero call sites in its own current codebase; the shipped BambuStudio/
    /// OrcaSlicer UI instead gates every read of a tray's material fields on
    /// `is_exists`/`is_tray_info_ready()`-equivalent checks (`AmsTray::is_loaded()` here) and
    /// never scrubs the raw cache. This crate mirrors that design rather than
    /// [`clean_stale_tray_data`]'s proactive-clearing
    /// approach: wiring proactive clearing into this cache would make it *less* faithful to
    /// on-wire state than BambuStudio's own model. Two opt-in ways to get sanitized output
    /// without losing that raw fidelity:
    /// - Check [`AmsTray::is_loaded()`](crate::types::AmsTray::is_loaded) (or
    ///   [`evaluate_spool_presence`](crate::ams::evaluate_spool_presence)) before trusting a
    ///   tray's material fields — the same check-before-trust contract BambuStudio itself
    ///   relies on.
    /// - Call [`sanitized_ams()`](Self::sanitized_ams) for a cloned, scrubbed copy — mirrors
    ///   [`hms()`](Self::hms)/[`active_hms_alerts()`](Self::active_hms_alerts)'s raw-cache +
    ///   opt-in-decoded accessor split.
    pub fn ams(&self) -> Option<&'a AmsStatusReport> {
        self.state.cache.last_ams.as_ref()
    }

    /// Returns the global tray ID of the spool currently feeding the active extruder, as of
    /// the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    ///
    /// Prefers `device.extruder.info[active].snow`, BambuStudio's own preferred resolution
    /// method (`ExtderSystemParser::ParseV2_0`, `DevExtruderSystem.cpp`) — no
    /// `ams_extruder_map` inversion needed, since `snow` self-identifies both the AMS unit and
    /// slot directly. `None` when `device.extruder` telemetry hasn't been observed yet (common
    /// on single-nozzle models, which may not populate this sub-object at all), the active
    /// extruder's `snow` is the unmapped sentinel, or the printer is switching extruders. With
    /// no extruder `state` reported, extruder 0 counts as active, as in BambuStudio.
    pub fn printing_tray_global_id(&self) -> Option<u8> {
        let extruder = self.state.cache.last_device.as_ref()?.extruder.as_ref()?;
        if extruder.is_switching_extruders()
            || extruder.state == Some(crate::types::telemetry::WireWord::Unreadable)
        {
            return None;
        }
        let active_idx = extruder.active_extruder_index().unwrap_or(0);
        let info = extruder
            .info
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .find(|e| e.id == active_idx)?;
        let (ams_id, slot_id) = info.current_ams_slot()?;
        crate::ams::resolve_global_tray_id_for(self.quirks(), ams_id, slot_id)
    }

    /// Returns a cloned copy of the cached AMS status report with every tray's stale material
    /// fields cleared via [`clean_stale_tray_data`]
    /// (mirrors [`active_hms_alerts()`](Self::active_hms_alerts)'s raw-cache-decode-on-access
    /// shape). `None` under the same condition as [`ams()`](Self::ams) — no telemetry carrying
    /// `print.ams` observed yet. Does not mutate the underlying cache — [`ams()`](Self::ams)
    /// keeps returning the raw values; see its doc comment for why the raw cache is never
    /// proactively scrubbed.
    pub fn sanitized_ams(&self) -> Option<AmsStatusReport> {
        let mut sanitized = self.state.cache.last_ams.clone()?;
        for unit in sanitized.ams.iter_mut().flatten() {
            // A non-numeric id can't be placed on the bus, so there is no rule to clean it by;
            // treating it as unit 0 used to apply standard-AMS rules to whatever it was.
            let Some(ams_id) = unit.ams_id() else {
                continue;
            };
            if let Some(trays) = &mut unit.tray {
                for tray in trays {
                    clean_stale_tray_data(tray, ams_id);
                }
            }
        }
        Some(sanitized)
    }

    /// Returns the cached virtual/external spool holder state (single-nozzle models) as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    /// `None` means no telemetry carrying `print.vt_tray` has been observed yet — including on IDEX
    /// models, which send [`vir_slot()`](Self::vir_slot) instead.
    pub fn vt_tray(&self) -> Option<&'a VirtualTray> {
        self.state.cache.last_vt_tray.as_ref()
    }

    /// Returns the cached IDEX external spool holder array as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    /// `None` means no telemetry carrying `print.vir_slot` has been observed yet — including on
    /// single-nozzle models, which send [`vt_tray()`](Self::vt_tray) instead.
    pub fn vir_slot(&self) -> Option<&'a [VirtualTray]> {
        self.state.cache.last_vir_slot.as_deref()
    }

    /// Returns the nozzle temperatures as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)), one entry per nozzle; empty before any telemetry carrying them.
    ///
    /// Single-nozzle models return one entry (`id` 0); IDEX models return one entry per physical
    /// nozzle. Same decode as
    /// [`TelemetryReport::nozzle_temperatures()`](crate::types::TelemetryReport::nozzle_temperatures),
    /// including the undocumented IDEX flat-field routing quirk. With one extruder and no
    /// hotend rack, a flat `nozzle_temper` newer than the entry's `temp` replaces that entry's
    /// `actual`.
    ///
    /// On rack printers (P3C, H3C) this can be the temperature of the tool just parked, for 20–40 s
    /// after a tool change and sometimes for minutes. The mounted tool's own entry in
    /// `device.nozzle.info` stays right. Reported on a P3C; not confirmed on an H3C.
    pub fn nozzle_temperatures(&self) -> Vec<NozzleTemps> {
        let mut temps = decode_nozzle_temperatures(
            self.state.cache.last_device.as_ref(),
            self.state.cache.last_nozzle_temper,
            self.state.cache.last_nozzle_target_temper,
        );
        // Where the flat field is the only nozzle's own reading, a newer one replaces the reading
        // the merge carried into the extruder entry.
        if let [only] = temps.as_mut_slice()
            && self.flat_nozzle_temper_supersedes_entry()
            && let Some(flat) = self.current_flat_nozzle_temper()
        {
            only.actual = round_temp(flat);
        }
        temps
    }

    /// Whether the flat `nozzle_temper` is the reading of the one nozzle the model has.
    ///
    /// Not on a rack printer, where it can be the parked hotend's
    /// (`reference/04_toolhead_thermal_motion.md`).
    pub(super) fn flat_nozzle_temper_is_own_reading(&self) -> bool {
        self.quirks().extruder_count() == 1 && self.quirks().rack_nozzle_ids().is_none()
    }

    /// Whether the flat `nozzle_temper` is a newer reading of the only nozzle than its entry's.
    pub(super) fn flat_nozzle_temper_supersedes_entry(&self) -> bool {
        self.flat_nozzle_temper_is_own_reading() && self.state.cache.nozzle_temper_newer_than_entry
    }

    /// The flat `nozzle_temper`, or `None` when unseen or the latest one sent couldn't be read.
    pub(super) fn current_flat_nozzle_temper(&self) -> Option<f64> {
        self.state
            .cache
            .last_nozzle_temper
            .filter(|_| !self.state.cache.last_nozzle_temper_unreadable)
    }

    /// Returns the chamber's temperatures as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    ///
    /// `None` on models without a chamber temperature sensor
    /// (`ModelQuirks::has_chamber_temperature_sensor()` is `false`, e.g. A1/A1 Mini/A2L/P1P/
    /// P1S), and before any telemetry carrying `chamber_temper` has been observed.
    pub fn chamber_temperature(&self) -> Option<HeaterTemps> {
        if !self.quirks().has_chamber_temperature_sensor() {
            return None;
        }
        self.state.cache.last_chamber_temper.map(unpack_temperature)
    }

    /// Returns the cached active hardware-alert (HMS) entries as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    /// `None` means no telemetry carrying `print.hms` has been observed yet.
    pub fn hms(&self) -> Option<&'a [HmsEntry]> {
        self.state.cache.last_hms.as_deref()
    }

    /// Returns the cached camera/recording state as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    /// `None` means no telemetry carrying `print.ipcam` has been observed yet.
    pub fn ipcam(&self) -> Option<&'a IpcamTelemetry> {
        self.state.cache.last_ipcam.as_ref()
    }

    /// Returns the cached AMS refill groups as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    ///
    /// `None` means no telemetry carrying `print.RefillInfo` has been observed yet: printers
    /// without `fun2` bit 25 never send it, so it is not evidence of there being no groups. See
    /// [`Capabilities::refill_info_support`](super::Capabilities::refill_info_support). Single-source
    /// (BambuStudio); the only capture is an empty array from an H3C and a P3C.
    pub fn refill_info(&self) -> Option<&'a RefillInfo> {
        self.state.cache.last_refill_info.as_ref()
    }

    /// Returns the cached AI-detection and print-option settings as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    ///
    /// `None` means no telemetry carrying `print.xcam` has been observed yet. Because `xcam`
    /// appears to be pushall-only, that can persist for a long stretch of incremental frames — it
    /// is not evidence the model lacks these settings. Use
    /// [`XcamTelemetry::supports_ai_monitoring`] for that question instead.
    pub fn xcam(&self) -> Option<&'a XcamTelemetry> {
        self.state.cache.last_xcam.as_ref()
    }

    /// Returns every cached HMS entry decoded and filtered to genuine faults (mirrors `active_fault()`'s raw-cache-decode-on-access shape).
    /// Empty when nothing is cached or nothing currently decodes as a genuine fault — there's no caller
    /// action that would differ between those two cases.
    pub fn active_hms_alerts(&self) -> Vec<DecodedHmsAlert> {
        self.state
            .cache
            .last_hms
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|entry| decode_hms_alert(self.config.identity.model, entry.attr, entry.code))
            .filter(|decoded| decoded.is_genuine_fault)
            .collect()
    }

    /// Returns `fan`'s speed as a percentage (0-100), decoded from the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)); `None` before any telemetry carrying it.
    ///
    /// Read from `device.airduct.parts`, already a percentage, on a printer that lists airduct
    /// modes, else from the 0-15 step strings [REF-CLIM-FANS]. [`FanTarget::Auxiliary2`] (X2D/P2S,
    /// port 10; right on the X2D, left on the P2S) is only ever reported as an airduct part.
    pub fn fan_speed(&self, fan: FanTarget) -> Option<u8> {
        let cache = &self.state.cache;
        let strings = FanStrings {
            part_cooling: cache.last_cooling_fan_speed.as_deref(),
            aux: cache.last_big_fan1_speed.as_deref(),
            chamber_exhaust: cache.last_big_fan2_speed.as_deref(),
        };
        decode_fan_percent(fan, strings, cache.last_device.as_ref())
    }

    /// Returns the toolhead heatbreak fan speed as a percentage (0-100).
    ///
    /// Not independently controllable (no corresponding `FanTarget` variant/M106 port) — read-only
    /// telemetry.
    pub fn heatbreak_fan_speed(&self) -> Option<u8> {
        crate::quirks::decode_fan_percentage(self.state.cache.last_heatbreak_fan_speed.as_deref())
    }

    /// Returns the printer's current print-speed level as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    /// `None` before any telemetry carrying `spd_lvl` has been observed, or if the observed value is
    /// out of the known 1-4 range.
    pub fn print_speed(&self) -> Option<PrintSpeed> {
        PrintSpeed::from_level(self.state.cache.last_spd_lvl?)
    }

    /// Returns the printer's current print-speed magnitude (percentage of nominal feedrate) as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    pub fn print_speed_magnitude(&self) -> Option<u16> {
        self.state.cache.last_spd_mag
    }

    /// Returns the raw wireless signal strength string (e.g. `"-52dBm"`) as of the last-observed telemetry (via [`poll_telemetry()`](PrinterClient::poll_telemetry)).
    pub fn wifi_signal(&self) -> Option<&'a str> {
        self.state.cache.last_wifi_signal.as_deref()
    }

    /// Returns whether the printer is on wired Ethernet, per the cached `wifi_signal` sentinel (mirrors `PrinterTelemetry::is_ethernet_active_via_wifi_signal()` but works between polls off the cached value, the same way [`is_all_axes_homed()`](Self::is_all_axes_homed) works off cached `home_flag`).
    pub fn is_ethernet_active_via_wifi_signal(&self) -> bool {
        self.state
            .cache
            .last_wifi_signal
            .as_deref()
            .is_some_and(bits::is_wired_wifi_signal)
    }

    /// Returns whether the printer is on wired Ethernet, per the cached `print.net.conf` bit 0
    /// (mirrors `PrinterTelemetry::is_ethernet_active()`, the documented-preferred,
    /// confirmed-authoritative source) but works between polls off the cached
    /// value. `false` before any telemetry carrying `print.net.conf` has been observed; prefer
    /// `is_ethernet_active_via_wifi_signal()` as a fallback for firmware that doesn't send it.
    pub fn is_ethernet_active(&self) -> bool {
        self.state.cache.last_net_conf.is_some_and(bits::is_wired)
    }
}

impl<MqttRawIO, MqttTls, MqttFactory, Timer> MqttView<'_, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
{
    /// Same as [`PrinterClient::poll_telemetry`](super::PrinterClient::poll_telemetry).
    pub async fn poll_telemetry(&mut self) -> Result<TelemetryEvent, Error> {
        loop {
            // Before the buffer: the event that changed the access is the one just returned.
            if let Some(event) = self.take_access_change() {
                return Ok(event);
            }
            match self.event_before_read().await? {
                BeforeRead::Event(event) => return Ok(event),
                BeforeRead::Hidden => continue,
                BeforeRead::Read => {}
            }
            // A connect just now starts over at `Unknown`; say so before a read that may block.
            if let Some(event) = self.take_access_change() {
                return Ok(event);
            }
            // `None`: a command reached its deadline, and `event_before_read` returns its outcome.
            if let Some(event) = self.read_event(None).await? {
                return Ok(event);
            }
        }
    }

    /// [`poll_telemetry`](Self::poll_telemetry) without `ControlAccess`, for a wait that drops its events.
    ///
    /// Taking the change there would lose it.
    pub(crate) async fn next_message_event(&mut self) -> Result<TelemetryEvent, Error> {
        loop {
            match self.event_before_read().await? {
                BeforeRead::Event(event) => return Ok(event),
                BeforeRead::Hidden => continue,
                BeforeRead::Read => {}
            }
            if let Some(event) = self.read_event(None).await? {
                return Ok(event);
            }
        }
    }

    /// Returns the access if it differs from what the consumer was last told, counting it as told.
    ///
    /// Held back while the next buffered message is one `apply_claimed_reply` already applied:
    /// that message may be what changed the access, and its own event comes first.
    fn take_access_change(&mut self) -> Option<TelemetryEvent> {
        let applied_early = self.client.as_mut().is_some_and(|mqtt| {
            mqtt.pending_messages_mut()
                .front()
                .is_some_and(|entry| entry.cached)
        });
        if applied_early {
            return None;
        }
        self.state
            .access
            .tell_change(self.state.connection_generation, self.config.developer_mode)
            .map(TelemetryEvent::ControlAccess)
    }

    /// Runs everything `poll_telemetry` does before reading the wire: returns an event that needs no read, or connects.
    ///
    /// [`BeforeRead::Read`] means the session is connected and the next event has to come off the wire
    /// ([`read_event`](Self::read_event)). Split out so `poll_telemetry_until` can put its
    /// deadline on the read alone: the connect is bounded by the connect timeout, and cutting it
    /// off part-way would drop a half-open TLS session and leave the client unconnected.
    pub(crate) async fn event_before_read(&mut self) -> Result<BeforeRead, Error> {
        // Messages a command-response wait already read come first: one may be the echo of a
        // command whose deadline has since passed, and expiring that command before its buffered
        // echo is seen would report a command the printer answered in time as TimedOut (#350).
        if let Some(entry) = self.client.as_mut().and_then(|mqtt| mqtt.take_pending()) {
            return Ok(match self.classify_message(entry) {
                Some(event) => BeforeRead::Event(event),
                None => BeforeRead::Hidden,
            });
        }
        if let Some(event) = self.next_unanswered_outcome() {
            return Ok(BeforeRead::Event(event));
        }
        self.ensure_mqtt().await?;
        // A lazy reconnect inside `ensure_mqtt()` just resolved every pending command.
        Ok(self
            .next_unanswered_outcome()
            .map_or(BeforeRead::Read, BeforeRead::Event))
    }

    /// Reads the next event off the wire; call only after [`event_before_read`](Self::event_before_read) returned [`BeforeRead::Read`].
    ///
    /// `None` means a pending command reached its deadline first, and `event_before_read` then
    /// returns its outcome (#900), that the caller's own `wake_at_ms` passed, or that the message
    /// read is one the caller must not see (`CommandTracker::track_silent`). Only the read is
    /// cut short for either, never a write (`MqttClient::poll_wire_until`).
    ///
    /// Safe to cancel: a frame cut off part-way resumes on the next read (`FrameReadState`).
    pub(crate) async fn read_event(
        &mut self,
        wake_at_ms: Option<u64>,
    ) -> Result<Option<TelemetryEvent>, Error> {
        let wake_at_ms = [wake_at_ms, self.state.commands.next_deadline_ms()]
            .into_iter()
            .flatten()
            .min();
        let Some(mqtt) = self.client.as_mut() else {
            return Err(Error::Network(crate::io::SocketError::NotConnected));
        };
        // A connect in `event_before_read` may have buffered what arrived before the SUBACK.
        let entry = match mqtt.take_pending() {
            Some(entry) => entry,
            None => match mqtt.poll_wire_until(self.timer, wake_at_ms).await? {
                Some(message) => PendingMessage {
                    message,
                    cached: false,
                },
                None => return Ok(None),
            },
        };
        Ok(self.classify_message(entry))
    }

    /// Same as [`PrinterClient::await_ack`](super::PrinterClient::await_ack).
    pub async fn await_ack(&mut self, handle: &CommandHandle) -> Result<CommandOutcome, Error> {
        if handle.ack() == AckExpectation::SettlesOnPublish {
            return Ok(CommandOutcome::SettledOnPublish);
        }
        // No `ensure_mqtt()` before these: a known outcome (e.g. `ConnectionLost` after
        // `disconnect_mqtt()`) needs no connection, and `poll_until` connects on its own (#351).
        if let Some(outcome) = self.state.commands.take_known(handle) {
            return Ok(outcome);
        }
        if !self.state.commands.is_pending(handle) {
            return Err(Error::InvalidArgument(
                "no outcome held for this command handle".into(),
            ));
        }
        match self.poll_for_reply(handle).await {
            Ok(claimed) => {
                let (echo, msg) = &claimed.value;
                let outcome = decode_verdict(echo);
                self.apply_claimed_reply(&claimed, echo, &outcome, &msg.payload);
                self.state.commands.forget(handle);
                Ok(outcome)
            }
            Err(e) => {
                if let Some(outcome) = self.state.commands.take_known(handle) {
                    return Ok(outcome);
                }
                match e {
                    Error::Timeout => {
                        self.state.commands.forget(handle);
                        Ok(CommandOutcome::TimedOut)
                    }
                    e => Err(e),
                }
            }
        }
    }

    /// Waits for the reply to one command this client published and returns the message that answers it.
    ///
    /// The inline methods' counterpart to receiving the same message as
    /// [`TelemetryEvent::Command`] from [`poll_telemetry()`](Self::poll_telemetry): they decode it
    /// with the reply type's `from_reply`. Messages read while waiting are buffered, as
    /// [`await_ack()`](Self::await_ack) does.
    ///
    /// # Errors
    ///
    /// - [`Error::Timeout`] when no reply arrives within the command timeout.
    /// - [`Error::InvalidArgument`] for a handle that settles on publish, or one whose outcome is
    ///   already known and so whose message was delivered elsewhere.
    /// - [`Error::Network`] with `NotConnected` when the session ended before the reply,
    ///   including a redial of a poisoned session by this call. The outcome is consumed, so
    ///   `poll_telemetry()` does not deliver it again.
    pub(crate) async fn await_reply(
        &mut self,
        handle: &CommandHandle,
    ) -> Result<MqttMessage, Error> {
        if handle.ack() == AckExpectation::SettlesOnPublish {
            return Err(Error::InvalidArgument(
                "await_reply: this command never echoes".into(),
            ));
        }
        if let Some(outcome) = self.state.commands.take_known(handle) {
            return Err(reply_error_for(outcome));
        }
        if !self.state.commands.is_pending(handle) {
            return Err(Error::InvalidArgument(
                "no outcome held for this command handle".into(),
            ));
        }
        match self.poll_for_reply(handle).await {
            Ok(claimed) => {
                let (echo, msg) = &claimed.value;
                self.apply_claimed_reply(&claimed, echo, &decode_verdict(echo), &msg.payload);
                self.state.commands.forget(handle);
                Ok(claimed.value.1)
            }
            Err(e) => {
                if let Some(outcome) = self.state.commands.take_known(handle) {
                    return Err(reply_error_for(outcome));
                }
                if matches!(e, Error::Timeout) {
                    self.state.commands.forget(handle);
                }
                Err(e)
            }
        }
    }

    /// Claims the message that answers `handle`, a command still pending, buffered or off the wire.
    ///
    /// On an `Err` the caller must ask `commands.take_known` first: when the session was
    /// replaced, that holds this command's outcome and the error is only a stand-in.
    async fn poll_for_reply(
        &mut self,
        handle: &CommandHandle,
    ) -> Result<Claimed<(CommandEcho, MqttMessage)>, Error> {
        let matcher = |msg: &MqttMessage| {
            let echo = parse_command_echo(&msg.payload)?;
            handle.is_answered_by(&echo).then(|| (echo, msg.clone()))
        };
        // Before `ensure_mqtt()`, which drops a poisoned session along with its buffer: the
        // reply may be there, read by a poll whose PUBACK write was then cancelled (#834).
        if let Some(claimed) = self
            .client
            .as_mut()
            .and_then(|mqtt| mqtt.take_pending_matching(matcher))
        {
            return Ok(claimed);
        }
        // Dial a poisoned session here, not inside `poll_until`: the redial resolves this
        // command as `ConnectionLost` (`begin_connection`), and no echo for it can arrive on
        // the new session, so the wait would only run out its timeout (#730).
        self.ensure_mqtt().await?;
        if !self.state.commands.is_pending(handle) {
            return Err(Error::Network(crate::io::SocketError::NotConnected));
        }
        self.poll_until_command_timeout(matcher).await
    }

    /// Caches the firmware version and the connection generation a `get_version` reply was read on.
    ///
    /// Several capabilities are gated on the OTA version, and a caller should not have to
    /// re-query per check.
    pub(crate) fn record_version(&mut self, info: &VersionInfo) {
        if let Some(firmware) = info.firmware_version() {
            self.state.cache.last_firmware = Some(firmware.to_string());
            self.state.cache.last_firmware_generation = Some(self.state.connection_generation);
        }
    }

    /// Pops a command outcome that needs no message, recording it as delivered.
    fn next_unanswered_outcome(&mut self) -> Option<TelemetryEvent> {
        let now_ms = self.timer.has_real_clock().then(|| self.timer.now_millis());
        let resolution = self.state.commands.next_unanswered(now_ms)?;
        self.state.commands.remember(&resolution);
        Some(TelemetryEvent::Command(resolution, None))
    }

    /// Applies the cache updates of a reply an inline wait claimed, in the order the wire delivered them.
    ///
    /// The wait consumed the reply, so `classify_message` never sees it. Messages that arrived
    /// before it may still be buffered, and delivering one later would put its older values
    /// back over the reply's (#865). So before a reply that sets values those messages also
    /// set, they are applied here and marked, and `classify_message` then only turns them into
    /// events. Other replies skip that, which saves parsing each message twice.
    fn apply_claimed_reply<T>(
        &mut self,
        claimed: &Claimed<T>,
        echo: &CommandEcho,
        verdict: &CommandOutcome,
        payload: &[u8],
    ) {
        if claimed.cached {
            return;
        }
        // The latest reply that shows the mode wins, so an older one must not be applied after it.
        let ordered = self.mode_shown_by(echo, verdict).is_some()
            || matches!(
                echo.command(),
                PromptSoundRequest::COMMAND | ProjectFileRequest::COMMAND
            ) && matches!(verdict, CommandOutcome::Accepted);
        if ordered {
            // Taken out so the cache methods can borrow `self`; nothing below awaits.
            let mut buffered = self
                .client
                .as_mut()
                .map(|mqtt| core::mem::take(mqtt.pending_messages_mut()))
                .unwrap_or_default();
            for entry in buffered.iter_mut().take(claimed.older) {
                if !entry.cached {
                    let parsed = ParsedMessage::parse(&entry.message.payload);
                    self.cache_message(&parsed, &entry.message.payload);
                    entry.cached = true;
                }
            }
            if let Some(mqtt) = self.client.as_mut() {
                *mqtt.pending_messages_mut() = buffered;
            }
        }
        self.apply_echo_side_effects(echo, verdict, payload);
    }

    /// Applies the cache updates one command echo carries, whichever path read it.
    ///
    /// Shared by `cache_message` and `apply_claimed_reply`. `print_option` and the job
    /// start apply only on [`CommandOutcome::Accepted`]; a `get_version` reply applies whenever
    /// it parses. A reply shows whether Developer Mode is on only when it answers a command of
    /// ours, so call this while the command is still pending.
    fn apply_echo_side_effects(
        &mut self,
        echo: &CommandEcho,
        verdict: &CommandOutcome,
        payload: &[u8],
    ) {
        if let Some(developer_mode) = self.mode_shown_by(echo, verdict) {
            self.state
                .access
                .note_reply(self.state.connection_generation, developer_mode);
        }
        let accepted = matches!(verdict, CommandOutcome::Accepted);
        match echo.command() {
            PromptSoundRequest::COMMAND if accepted => self.apply_print_option_reply(payload),
            // Whichever client sent it: the printer echoes every start on the report topic.
            ProjectFileRequest::COMMAND if accepted => self.record_job_start(payload),
            // Whichever client asked: it describes the same printer.
            GetVersionRequest::COMMAND => {
                if let Some(Ok(info)) = VersionInfo::from_reply(payload) {
                    self.record_version(&info);
                }
            }
            _ => {}
        }
    }

    /// Whether `echo` answers a command of ours and shows Developer Mode on or off.
    fn mode_shown_by(&self, echo: &CommandEcho, verdict: &CommandOutcome) -> Option<bool> {
        let sent_in_print = self.state.commands.sent_in_print(echo)?;
        echo.developer_mode(verdict, sent_in_print)
    }

    /// Waits up to `timeout` for the reply to a query of the client's own, and applies what it shows.
    ///
    /// `handle` is one `CommandTracker::track_silent` holds, so a reply that comes later is
    /// applied and hidden when it is read.
    pub(crate) async fn claim_silent_reply(
        &mut self,
        handle: &CommandHandle,
        timeout: core::time::Duration,
    ) -> Result<(), Error> {
        let claimed = self
            .poll_until(Some(timeout), |msg| {
                let echo = parse_command_echo(&msg.payload)?;
                handle.is_answered_by(&echo).then(|| (echo, msg.clone()))
            })
            .await?;
        let (echo, msg) = &claimed.value;
        self.apply_claimed_reply(&claimed, echo, &decode_verdict(echo), &msg.payload);
        Ok(())
    }

    /// Turns one wire message into the event it represents, or `None` for a reply the caller must not see — see [`poll_telemetry()`](Self::poll_telemetry).
    ///
    /// Updates the cache first, unless `apply_claimed_reply` already did for this message.
    fn classify_message(&mut self, entry: PendingMessage) -> Option<TelemetryEvent> {
        let PendingMessage {
            message: msg,
            cached,
        } = entry;
        let parsed = ParsedMessage::parse(&msg.payload);
        if !cached {
            self.cache_message(&parsed, &msg.payload);
        }
        Some(match parsed {
            ParsedMessage::Echo(echo, _) if self.state.commands.is_silent(&echo) => return None,
            ParsedMessage::Echo(echo, outcome) => match self.state.commands.take_answered(&echo) {
                Some(handle) => {
                    let resolution = CommandResolution { handle, outcome };
                    self.state.commands.remember(&resolution);
                    TelemetryEvent::Command(resolution, Some(msg))
                }
                None => TelemetryEvent::Unknown(msg),
            },
            ParsedMessage::Report(report) => TelemetryEvent::Report(report, msg),
            ParsedMessage::Other => TelemetryEvent::Unknown(msg),
        })
    }

    /// Applies every cache update one wire message carries.
    fn cache_message(&mut self, parsed: &ParsedMessage, payload: &[u8]) {
        match parsed {
            ParsedMessage::Echo(echo, verdict) => {
                self.apply_echo_side_effects(echo, verdict, payload);
            }
            ParsedMessage::Report(report) => self.cache_report(report, payload),
            ParsedMessage::Other => {}
        }
    }

    /// Applies the cache updates of one telemetry report, `payload` being its raw bytes.
    fn cache_report(&mut self, report: &TelemetryReport, payload: &[u8]) {
        // Counted only where it matters: it reads the payload a second time.
        let is_full = || print_key_count(payload).is_some_and(|keys| keys > FULL_REPORT_MIN_KEYS);
        let generation = Some(self.state.connection_generation);
        if self.state.cache.last_full_report_generation != generation && is_full() {
            self.state.cache.last_full_report_generation = generation;
        }
        let print = report.print.as_ref();
        // See `last_settings_home_flag`: a printer that sends `cfg` needs a full
        // report, one that doesn't (P1, A1) doesn't.
        let settings_home_flag = print
            .and_then(|print| print.home_flag)
            .filter(|_| self.state.cache.last_cfg.is_none() || is_full());
        let carries_settings =
            settings_home_flag.is_some() || print.is_some_and(|print| print.cfg.is_some());
        if carries_settings {
            self.state.cache.reply_settings = ReplySettings::default();
        }
        if let Some(flag) = settings_home_flag {
            self.state.cache.last_settings_home_flag = Some(flag);
            self.state.cache.last_settings_home_flag_generation = generation;
        }
        if let Some(lights) = print.and_then(|print| print.lights_report.as_ref()) {
            for node in lights
                .iter()
                .filter_map(crate::types::telemetry::LightReport::led_node)
            {
                self.state.cache.reported_lights |= light_bit(node);
            }
            if is_full() {
                self.state.cache.lights_list_complete = true;
            }
        }
        self.state
            .access
            .note_report(self.state.connection_generation, report);
        self.update_telemetry_cache(report);
    }

    /// Updates every `last_*` telemetry cache from a freshly-parsed report.
    /// A field only overwrites its cache when present in `report` — a message that omits a field leaves
    /// the previously-cached value in place (staleness is intentional; see the `last_*` field docs on
    /// the struct).
    fn update_telemetry_cache(&mut self, report: &TelemetryReport) {
        // Merge field-by-field rather than replacing wholesale — see `DeviceTelemetry`'s
        // `Mergeable` impl.
        merge_opt(&mut self.state.cache.last_device, report.device());
        if let Some(device) = report.device() {
            let generation = Some(self.state.connection_generation);
            if device.holder.as_ref().is_some_and(|h| h.stat.is_some()) {
                self.state.cache.last_rack_stat_generation = generation;
            }
            let nozzle = device.nozzle.as_ref();
            if nozzle.is_some_and(|n| n.state.is_some()) {
                self.state.cache.last_rack_reading_generation = generation;
            }
            if nozzle.is_some_and(|n| n.info.is_some()) {
                self.state.cache.last_nozzle_info_generation = generation;
            }
            if device.extruder.as_ref().is_some_and(|e| e.state.is_some()) {
                self.state.cache.last_extruder_state_generation = generation;
            }
        }
        // Which of the two nozzle readings is newer. Also before the early return: a top-level
        // `device` carries extruder entries without a `print`.
        let entry_temp = report
            .device()
            .and_then(|d| d.extruder.as_ref())
            .and_then(|e| e.info.as_deref())
            .is_some_and(|info| info.iter().any(|e| e.temp.is_some()));
        if entry_temp {
            self.state.cache.nozzle_temper_newer_than_entry = false;
        } else if report
            .print
            .as_ref()
            .is_some_and(|p| p.nozzle_temper.is_some())
        {
            self.state.cache.nozzle_temper_newer_than_entry = true;
        }
        // Read before the `print` early-return: both accessors check the top level too.
        if let Some(fun2) = report.fun2() {
            self.state.cache.last_fun2 = Some(fun2.to_string());
        }
        if let Some(fun) = report.fun() {
            self.state.cache.last_fun = Some(fun.to_string());
        }
        let Some(print) = report.print.as_ref() else {
            return;
        };
        // Before `update_state_cache`: it compares against the previous `gcode_state`.
        self.update_job_cache(print);
        self.update_state_cache(print);
        self.update_progress_cache(print);
        self.update_temperature_cache(print);
        self.update_ams_cache(print);
        self.update_fan_cache(print);
        self.update_speed_and_signal_cache(print);
        self.update_ipcam_cache(print);
        self.update_xcam_cache(print);
        // A push carrying `RefillInfo` carries all of it, and `RefillInfo`'s `Mergeable` impl
        // replaces rather than merges; a push without the key leaves the cache alone.
        merge_opt(
            &mut self.state.cache.last_refill_info,
            print.refill_info.as_deref(),
        );
    }

    fn update_state_cache(&mut self, print: &PrinterTelemetry) {
        if let Some(flag) = print.home_flag {
            self.state.cache.last_home_flag = Some(flag);
            self.state.cache.last_home_flag_generation = Some(self.state.connection_generation);
        }
        if print.gcode_state.is_some() {
            keep_new(&mut self.state.cache.last_gcode_state, &print.gcode_state);
            self.state.cache.last_gcode_state_generation = Some(self.state.connection_generation);
        }
        if print.print_type.is_some() {
            keep_new(&mut self.state.cache.last_print_type, &print.print_type);
            self.state.cache.last_print_type_generation = Some(self.state.connection_generation);
        }
        keep_new(&mut self.state.cache.last_cfg, &print.cfg);
        keep_new(&mut self.state.cache.last_aux, &print.aux);
        keep_new(&mut self.state.cache.last_flag3, &print.flag3);
        // A frame without the door field leaves the last observed state in place.
        if let Some(open) = print.door_state(self.quirks().door_sensor()) {
            self.state.cache.last_door_open = Some(open);
        }
        if self.quirks().door_sensor() == DoorSensor::Stat
            && let Some(open) = print.top_cover_open()
        {
            self.state.cache.last_top_cover_open = Some(open);
        }
        keep_new(&mut self.state.cache.last_print_error, &print.print_error);
        keep_new(&mut self.state.cache.last_job_id, &print.job_id);
        keep_new(&mut self.state.cache.last_job_attr, &print.job_attr);
        keep_new(&mut self.state.cache.last_subtask_name, &print.subtask_name);
        keep_new(
            &mut self.state.cache.last_nozzle_diameter,
            &print.nozzle_diameter,
        );
        keep_new(&mut self.state.cache.last_nozzle_type, &print.nozzle_type);
        keep_new(&mut self.state.cache.last_sdcard, &print.sdcard_status());
        keep_new(&mut self.state.cache.last_hms, &print.hms);
        keep_new(
            &mut self.state.cache.last_support_flow_calibration,
            &print.support_flow_calibration,
        );
        keep_new(&mut self.state.cache.last_cali_version, &print.cali_version);
        keep_new(
            &mut self.state.cache.last_support_filament_remain_edit,
            &print.support_filament_remain_edit,
        );
        keep_new(
            &mut self.state.cache.last_support_filament_remain_edit_rfid,
            &print.support_filament_remain_edit_rfid,
        );
        let is_push_status = print.command.as_deref() == Some(PUSH_STATUS_COMMAND);
        if print.reports_np_format() {
            self.state.cache.last_np_format = Some(true);
        } else if self.state.cache.last_np_format.is_none() && is_push_status {
            self.state.cache.last_np_format = Some(false);
        }
        if print.reports_np_payload() {
            self.state.cache.last_np_payload = Some(true);
        } else if self.state.cache.last_np_payload.is_none() && is_push_status {
            self.state.cache.last_np_payload = Some(false);
        }
    }

    fn update_progress_cache(&mut self, print: &PrinterTelemetry) {
        keep_new(
            &mut self.state.cache.last_progress.percent,
            &print.mc_percent,
        );
        // `mc_remaining_time` is in minutes on the wire, not seconds — both BambuStudio
        // (`DeviceManager.cpp`) and bambuddy (`notification_service.py`)
        // multiply by 60 to reach a seconds value. Convert here so `remaining_secs` is honest
        // about its own name; storing the raw value understated every ETA by 60x.
        if let Some(remaining) = print.mc_remaining_time {
            self.state.cache.last_progress.remaining_secs = Some(remaining.saturating_mul(60));
        }
        keep_new(
            &mut self.state.cache.last_progress.layer_num,
            &print.layer_num,
        );
        // Some firmware (confirmed on P1S) resets total_layer_num to 0 in the end-of-print
        // frame — only positive values are real, so 0 must not clobber the last known total.
        if let Some(total_layers) = print.total_layers
            && total_layers > 0
        {
            self.state.cache.last_progress.total_layers = Some(total_layers);
        }
    }

    fn update_temperature_cache(&mut self, print: &PrinterTelemetry) {
        let cache = &mut self.state.cache;
        keep_new(&mut cache.last_bed_temper, &print.bed_temper);
        keep_new(&mut cache.last_bed_target_temper, &print.bed_target_temper);
        if let Some(temper) = print.nozzle_temper {
            cache.last_nozzle_temper_unreadable = temper.value().is_none();
            keep_new(&mut cache.last_nozzle_temper, &temper.value());
        }
        keep_new(
            &mut cache.last_nozzle_target_temper,
            &print.nozzle_target_temper,
        );
        keep_new(&mut cache.last_chamber_temper, &print.chamber_temper);
    }

    fn update_ams_cache(&mut self, print: &PrinterTelemetry) {
        let generation = Some(self.state.connection_generation);
        let cache = &mut self.state.cache;
        if print.ams_status.is_some() {
            cache.last_ams_status = print.ams_status;
            cache.last_ams_status_generation = generation;
        }
        // Merged field-by-field rather than replaced wholesale: a partial `print.ams` push
        // (confirmed via wire capture) can carry only a few fields with the unit/tray array
        // omitted entirely, and a partial id-only `vt_tray` push must not wipe cached
        // tray_type/tray_color/etc.
        merge_opt(&mut cache.last_ams, print.ams.as_deref());
        merge_opt(&mut cache.last_vt_tray, print.vt_tray.as_deref());
        // Per element by id, so a partial array carrying only one IDEX extruder's entry doesn't
        // drop the other cached entry.
        if let Some(incoming) = &print.vir_slot {
            let cached = cache.last_vir_slot.get_or_insert_with(Vec::new);
            merge_keyed(cached, incoming, |slot| slot.id.clone());
        }
    }

    fn update_fan_cache(&mut self, print: &PrinterTelemetry) {
        let cache = &mut self.state.cache;
        keep_new(&mut cache.last_cooling_fan_speed, &print.cooling_fan_speed);
        keep_new(&mut cache.last_big_fan1_speed, &print.big_fan1_speed);
        keep_new(&mut cache.last_big_fan2_speed, &print.big_fan2_speed);
        keep_new(
            &mut cache.last_heatbreak_fan_speed,
            &print.heatbreak_fan_speed,
        );
    }

    fn update_speed_and_signal_cache(&mut self, print: &PrinterTelemetry) {
        let cache = &mut self.state.cache;
        keep_new(&mut cache.last_spd_lvl, &print.spd_lvl);
        keep_new(&mut cache.last_spd_mag, &print.spd_mag);
        keep_new(&mut cache.last_wifi_signal, &print.wifi_signal);
        keep_new(
            &mut cache.last_net_conf,
            &print.net.as_ref().and_then(|net| net.conf),
        );
    }

    fn update_ipcam_cache(&mut self, print: &PrinterTelemetry) {
        merge_opt(&mut self.state.cache.last_ipcam, print.ipcam.as_deref());
    }

    fn update_xcam_cache(&mut self, print: &PrinterTelemetry) {
        merge_opt(&mut self.state.cache.last_xcam, print.xcam.as_deref());
    }

    /// Same as [`PrinterClient::poll_raw`](super::PrinterClient::poll_raw).
    pub async fn poll_raw(&mut self) -> Result<MqttMessage, Error> {
        // Before `ensure_mqtt()`, which drops a poisoned session along with its buffer.
        if let Some(entry) = self.client.as_mut().and_then(|mqtt| mqtt.take_pending()) {
            return Ok(entry.message);
        }
        self.ensure_mqtt().await?;
        self.client
            .as_mut()
            .unwrap()
            .poll_telemetry(self.timer)
            .await
    }
}
