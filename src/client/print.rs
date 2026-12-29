#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::MqttView;
use super::StorageKind;
use super::files::{INTERNAL_STORAGE_LABEL, no_progress, project_over_tunnel};
use super::transfer_keepalive::NoHook;
use super::{CommandHandle, PrinterClient};
use crate::ams::ids::normalize_ams_unit_id;
use crate::ams::mapping::{AMS_MAX_PROJECT_FILAMENTS, AmsMapping2Entry};
use crate::ams::mapping_check::{ExternalSpools, check_filament_mapping};
use crate::ams::{AmsMappingResult, MappingFinding};
use crate::error::Error;
use crate::file_tunnel::{FileKind, TunnelFile};
use crate::ftps::project::{PlateFilaments, plate_of_gcode_param};
use crate::ftps::project::{ProjectRead, ProjectReadOptions, SLICE_INFO_MAX_BYTES, VecArena};
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::models::PrinterModel;
use crate::mqtt::commands::CalibrationMode;
use crate::mqtt::commands::{
    AutoNozzleMappingReply, AutoNozzleMappingRequest, AutoNozzleMappingV0Input, IdleIgnoreScope,
    StandardCommand, is_sent_flat_channel,
};
use crate::mqtt::{AmsSource, JobFileLocation, PrintJobConfig, SlicedFor, StandardControlRequest};
use crate::quirks::{ModelQuirks, Support};
use crate::types::control::{CalibrationOption, PrintSpeed, PrintStatus};

/// Bit offset of the main status in `print.ams_status`, one byte wide (`MachineObject::_parse_ams_status`).
const AMS_MAIN_STATUS_SHIFT: u32 = 8;
/// Main status while filament loads or unloads, BambuStudio's `AMS_STATUS_MAIN_FILAMENT_CHANGE`.
pub(super) const AMS_MAIN_STATUS_FILAMENT_CHANGE: u8 = 1;
/// Main status during a cold pull, BambuStudio's `AMS_STATUS_MAIN_COLD_PULL`.
const AMS_MAIN_STATUS_COLD_PULL: u8 = 7;

/// `print.print_type` of a job the printer runs for itself, which is a calibration.
const PRINT_TYPE_SYSTEM: &str = "system";
/// `print.print_type` between jobs. It names no job, so with a busy print state it is left over.
const PRINT_TYPE_IDLE: &str = "idle";

/// What [`PrinterClient::start_print`] returns: the published command and what the material check found.
#[derive(Debug)]
#[non_exhaustive]
pub struct PrintStarted {
    /// The published start command.
    pub handle: CommandHandle,
    /// The non-blocking findings of the material check.
    ///
    /// Empty unless the config called
    /// [`require_matching_materials`](PrintJobConfig::require_matching_materials); the blocking
    /// ones refused the job instead.
    pub findings: Vec<MappingFinding>,
}

/// Refuses a config whose AMS routing is not a choice the caller made, before any telemetry or file is read.
///
/// See [`PrinterClient::start_print`]'s `# Errors`.
fn check_mapping_choice(config: &PrintJobConfig, quirks: &ModelQuirks) -> Result<(), Error> {
    // The unmatched list belongs to the mapping `with_ams_mapping_result` took; a caller who
    // has since assigned `config.ams` has made their own choice.
    let still_derived = matches!(
        &config.ams,
        Some(AmsSource::Structured(entries)) if *entries == config.unmatched_mapping
    );
    if !config.unmatched_filaments.is_empty() && still_derived {
        return Err(Error::InvalidArgument(
            format!(
                "the AMS mapping left filament(s) {:?} unmatched, and BambuStudio refuses to send \
                 such a mapping. Report them and ask for a mapping, send the user's own with \
                 PrintJobConfig::with_ams_mapping2, or choose PrintJobConfig::external_spool()",
                config.unmatched_filaments
            )
            .into(),
        ));
    }
    if let Some(filament) = config
        .ams
        .as_ref()
        .and_then(|ams| ams.mapped_past_limit(quirks))
    {
        return Err(Error::InvalidArgument(
            format!(
                "the AMS mapping names a tray for filament {filament}, but a printer takes at most \
                 {AMS_MAX_PROJECT_FILAMENTS} entries: an H3C or H2D hangs at the start of the \
                 print on a longer mapping, and cutting it would drop the filament"
            )
            .into(),
        ));
    }
    let nothing_mapped = match &config.ams {
        None => {
            if config.external_spool_chosen {
                return Ok(());
            }
            return Err(Error::InvalidArgument(
                "the job has no AMS mapping: pass one with PrintJobConfig::with_ams_mapping_result \
                 (from derive_ams_mapping) or with_ams_mapping2, or choose \
                 PrintJobConfig::external_spool() to print from the external spool"
                    .into(),
            ));
        }
        Some(AmsSource::Structured(entries)) => entries
            .iter()
            .all(|entry| *entry == AmsMapping2Entry::UNMAPPED),
        // A channel the command would send as `-1` maps nothing either.
        Some(AmsSource::Flat(flat)) => !flat
            .iter()
            .any(|&channel| is_sent_flat_channel(channel, |id| quirks.is_external_spool_id(id))),
    };
    if nothing_mapped {
        return Err(Error::InvalidArgument(
            "the AMS mapping maps no filament to a tray; BambuStudio refuses to send one. \
             Choose PrintJobConfig::external_spool() to print from the external spool"
                .into(),
        ));
    }
    Ok(())
}

/// Picks the listed file a job's `job_filename` names.
///
/// A config built by [`PrintJobConfig::for_file`] holds the listed absolute path, which
/// `by_path` matches against the listing's own `path`; any other config holds a name or a
/// card path, matched by its final component. An error says why no single file matched: none
/// is listed, or several share the name.
fn find_listed_model(
    files: Vec<TunnelFile>,
    job_filename: &str,
    by_path: bool,
) -> Result<TunnelFile, String> {
    if by_path {
        return files
            .into_iter()
            .find(|f| f.path.as_deref() == Some(job_filename))
            .ok_or_else(|| format!("{job_filename:?} is not in the printer's model listing"));
    }
    let name = job_filename.rsplit('/').next().unwrap_or(job_filename);
    let mut matches = files.into_iter().filter(|f| f.name == name);
    let first = matches
        .next()
        .ok_or_else(|| format!("{name:?} is not in the printer's model listing"))?;
    if matches.next().is_some() {
        return Err(format!(
            "several listed files are named {name:?}, so the file is ambiguous"
        ));
    }
    Ok(first)
}

/// Reads the sliced-for model id out of a read, or says why it can't be read.
fn sliced_for_of_read(read: Result<ProjectRead, Error>) -> Result<Option<String>, String> {
    let read = read.map_err(|e| format!("{e}"))?;
    read.sliced_for()
        .map_err(|e| format!("the model the file was sliced for can't be read: {e}"))
}

/// What a refusal of an unchecked file tells the caller to do.
const WAYS_FORWARD: &str = "Supply the id with PrintJobConfig::sliced_for (from \
                            PrinterFile::sliced_for after upload_file, or ftps::project::read_project with \
                            ProjectReadOptions::sliced_for on a local copy), or call PrintJobConfig::model_unchecked()";

/// Turns the outcome of reading a file's model id into the id, or the [`Error::ModelMismatch`] that refuses the start; `via` says how it was read.
fn lookup_outcome(
    model: PrinterModel,
    config: &PrintJobConfig,
    via: &str,
    read: Result<Option<String>, String>,
) -> Result<Option<String>, Error> {
    match read {
        Ok(id) => {
            log::debug!(
                "start_print: {via} says {} was sliced for {id:?}",
                config.job_filename
            );
            Ok(id)
        }
        Err(reason) => {
            log::debug!(
                "start_print: check of {} through {via} failed: {reason}",
                config.job_filename
            );
            Err(Error::ModelMismatch(
                format!(
                    "{} was not checked against this printer ({model}): reading what model it \
                     was sliced for through {via} failed ({reason}). {WAYS_FORWARD}",
                    config.job_filename
                )
                .into(),
            ))
        }
    }
}

/// Refuses a sliced file whose `printer_model_id` `model` doesn't accept, or that has none, naming `override_hint` as the way past it.
///
/// Shared by [`PrinterClient::start_print`] and [`PrinterClient::upload_file`]; see
/// [`SlicedFor`] for the incident (#657).
pub(super) fn refuse_unaccepted_model(
    model: PrinterModel,
    printer_model_id: Option<&str>,
    override_hint: &str,
) -> Result<(), Error> {
    match printer_model_id {
        Some(id) if model.quirks().accepts_sliced_for(id) => Ok(()),
        Some(id) => Err(Error::ModelMismatch(
            format!(
                "the file was sliced for printer model id {id:?}, which this printer ({model}) \
                 does not accept: its start G-code can command moves past this printer's \
                 travel (#657). \
                 Slice it for this printer, or override with {override_hint}"
            )
            .into(),
        )),
        None => Err(Error::ModelMismatch(
            format!(
                "the file records no printer_model_id, so it can't be checked against this \
                 printer ({model}). Slice it for this printer, or override with {override_hint}"
            )
            .into(),
        )),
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
    /// Pauses the currently active print job [REF-MQTT-LIFECYCLE].
    ///
    /// Deliberately **not** state-gated, unlike [`skip_objects`](Self::skip_objects). Pausing an
    /// idle printer is a firmware no-op rather than a misdirected command, neither BambuStudio
    /// nor bambuddy gates this on `gcode_state`, and the CLI's `probe` sends it while idle on
    /// purpose to document what the firmware does. See `stop_print` for the staleness argument
    /// that applies to any cache-backed gate on this path.
    pub async fn pause_print(&mut self) -> Result<CommandHandle, Error> {
        self.mqtt_view().pause_print().await
    }

    /// Resumes a paused print job [REF-MQTT-LIFECYCLE].
    ///
    /// Not gated on `gcode_state`, on the same terms as [`pause_print`](Self::pause_print), but a
    /// job that may only be resumed at the printer, such as a laser job, is refused, as
    /// BambuStudio does (`MachineObject::check_resume_condition`). The printer says so in
    /// `print.job_attr` ([`PrinterTelemetry::job_attr`](crate::types::PrinterTelemetry::job_attr)),
    /// read from the telemetry cache. **Poll telemetry first**, until
    /// [`has_full_report()`](crate::client::Telemetry::has_full_report): before a report carries
    /// `job_attr` the resume is sent, and whether the firmware refuses it itself is unrecorded.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when the job may only be resumed at the printer. Nothing is
    /// published.
    pub async fn resume_print(&mut self) -> Result<CommandHandle, Error> {
        self.mqtt_view().resume_print().await
    }

    /// Aborts/cancels the currently running print job queue [REF-MQTT-LIFECYCLE].
    ///
    /// Deliberately **ungated**, unlike [`skip_objects`](Self::skip_objects). A state gate reads
    /// the *cached* `gcode_state`, which is only as fresh as the last
    /// [`poll_telemetry()`](Self::poll_telemetry); a caller that has not polled since before the
    /// job started holds a stale `IDLE`. Refusing an abort on a stale reading would leave the
    /// printer running while reporting the stop as rejected — the wrong direction to fail for
    /// the abort path. Stop is idempotent, so a no-op stop costs nothing on the other side.
    ///
    /// To stop while another channel is busy, such as during a file download, use the MQTT view
    /// from [`channels()`](Self::channels) and send the stop through the view you read
    /// telemetry from. Await the send in full: a publish cancelled part-way may not go out, so
    /// put any timeout on [`await_ack()`](Self::await_ack) instead.
    ///
    /// It stops whatever is running. To stop a calibration and nothing else, use
    /// [`cancel_calibration`](Self::cancel_calibration).
    pub async fn stop_print(&mut self) -> Result<CommandHandle, Error> {
        self.mqtt_view().stop_print().await
    }

    /// Stops a calibration run, refusing when the printer reports that a print is running instead.
    ///
    /// Publishes the same `stop` as [`stop_print`](Self::stop_print), since the printer has no
    /// separate command. The difference is the refusal: a calibration can finish, and a print can
    /// start from elsewhere, while a "Cancel calibration" prompt is up. A calibration reports
    /// `print_type` `"system"`; a print reports `"local"` or `"cloud"`. [REF-MQTT-LIFECYCLE]
    ///
    /// Anything unknown still sends the stop, so a running calibration is not left going on
    /// missing telemetry. That covers a print state or `print_type` not reported on the current
    /// connection, and a `print_type` of `"idle"` with a busy print state: the printer goes back
    /// to `"idle"` between jobs, so it says nothing about the new one. **So this can't protect
    /// every print:** poll telemetry first, until
    /// [`has_full_report()`](crate::client::Telemetry::has_full_report).
    ///
    /// A calibration would be refused by mistake if its busy print state arrived before its
    /// `print_type` while the cache still held `"local"` or `"cloud"` from the previous job. No
    /// P1S capture shows that: `print_type` arrived with the busy state or before it, and went
    /// back to `"idle"` in the report that ended the job. Other models are unchecked. If it
    /// happens, the next report carrying `print_type` clears it, and `stop_print` always sends.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when the current connection reported both a busy print state
    /// ([`PrintStatus::is_busy`](crate::types::PrintStatus::is_busy)) and the `print_type` of
    /// another job. Nothing is published.
    pub async fn cancel_calibration(&mut self) -> Result<CommandHandle, Error> {
        self.mqtt_view().cancel_calibration().await
    }

    /// Clears active error codes from the printer's diagnostic fault register [REF-MQTT-LIFECYCLE].
    pub async fn clear_print_error(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(crate::mqtt::CleanPrintErrorRequest::new)
            .await
    }

    /// Ignores `error_code` and resumes the paused print (the error dialog's "Ignore and resume").
    ///
    /// Sends `ignore`, which skips the firmware's next re-check of that one fault. A plain
    /// [`resume_print`](Self::resume_print) means "fixed it, re-check", so a fault such as a wrong
    /// build plate is re-detected and pauses the print again a second later (bambuddy #1869).
    /// `error_code` is the `print_error` register value: pass the
    /// [`DecodedPrintError`](crate::diagnostics::DecodedPrintError) from
    /// [`active_fault()`](crate::client::Telemetry::active_fault), or its raw `code`. The cached `job_id` is echoed
    /// back, or an empty string before any telemetry carried one. [REF-MQTT-LIFECYCLE]
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when the job may only be resumed at the printer, as for
    /// [`resume_print`](Self::resume_print). Nothing is published.
    pub async fn ignore_error_and_resume(
        &mut self,
        error_code: impl Into<u32>,
    ) -> Result<CommandHandle, Error> {
        self.mqtt_view().ignore_error_and_resume(error_code).await
    }

    /// Resumes naming the fault being answered — BambuStudio's error-dialog form of `resume`.
    ///
    /// An opt-in alternative to [`resume_print`](Self::resume_print), which stays the default:
    /// bambuddy sends the plain shape from its own error dialog and has it confirmed on H2D/H2S.
    /// Takes the same `error_code` and cached `job_id` as
    /// [`ignore_error_and_resume`](Self::ignore_error_and_resume). [REF-MQTT-LIFECYCLE]
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when the job may only be resumed at the printer, as for
    /// [`resume_print`](Self::resume_print). Nothing is published.
    pub async fn resume_print_after_error(
        &mut self,
        error_code: impl Into<u32>,
    ) -> Result<CommandHandle, Error> {
        self.mqtt_view().resume_print_after_error(error_code).await
    }

    /// Stops naming the fault being answered — BambuStudio's error-dialog form of `stop`.
    ///
    /// An opt-in alternative to [`stop_print`](Self::stop_print), on the same terms as
    /// [`resume_print_after_error`](Self::resume_print_after_error). [REF-MQTT-LIFECYCLE]
    pub async fn stop_print_after_error(
        &mut self,
        error_code: impl Into<u32>,
    ) -> Result<CommandHandle, Error> {
        self.mqtt_view().stop_print_after_error(error_code).await
    }

    /// Dismisses a non-pausing warning without resuming anything (`idle_ignore`).
    ///
    /// `scope` dismisses this occurrence or suppresses the warning permanently.
    /// [REF-MQTT-LIFECYCLE]
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when the job may only be resumed at the printer, as for
    /// [`resume_print`](Self::resume_print): BambuStudio applies the same check to this command.
    /// Nothing is published.
    pub async fn dismiss_error(
        &mut self,
        error_code: impl Into<u32>,
        scope: IdleIgnoreScope,
    ) -> Result<CommandHandle, Error> {
        self.core.mqtt.check_remote_resume("dismiss_error")?;
        let error_code = error_code.into();
        self.dispatch(|seq| crate::mqtt::IdleIgnoreRequest::new(error_code, scope, seq))
            .await
    }

    /// Closes the `print_error` dialog on the printer's own screen (`system.uiop`).
    ///
    /// Separate from [`clear_print_error`](Self::clear_print_error), which clears the error
    /// latch but leaves the on-screen dialog; BambuStudio sends this once whenever its own copy
    /// of the dialog closes. [REF-MQTT-LIFECYCLE]
    pub async fn close_error_dialog(
        &mut self,
        error_code: impl Into<u32>,
    ) -> Result<CommandHandle, Error> {
        let error_code = error_code.into();
        self.dispatch(|seq| crate::mqtt::UiopRequest::close_print_error(error_code, seq))
            .await
    }

    /// Asks the printer to re-read its nozzle information (`refresh_nozzle`) [REF-MQTT-LIFECYCLE].
    pub async fn refresh_nozzle(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(|seq| StandardControlRequest::new(StandardCommand::RefreshNozzle, seq))
            .await
    }

    /// Turns off air purification (`close_air_filt`), the error dialog's "disable purification" [REF-MQTT-LIFECYCLE].
    pub async fn disable_air_purification(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(|seq| StandardControlRequest::new(StandardCommand::CloseAirFilter, seq))
            .await
    }

    /// Sends `auto_stop_ams_dry`, the error dialog's "stop drying" [REF-MQTT-LIFECYCLE].
    ///
    /// A different command from [`stop_drying`](Self::stop_drying), which sends
    /// `ams_filament_drying` for one unit. Whether the two are equivalent is not known, so this
    /// is offered alongside it rather than in place of it.
    pub async fn auto_stop_ams_drying(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(|seq| StandardControlRequest::new(StandardCommand::AutoStopAmsDry, seq))
            .await
    }

    /// Dynamically scales maximum velocity and acceleration limits during an active print [REF-MQTT-LIFECYCLE].
    pub async fn set_print_speed(&mut self, level: PrintSpeed) -> Result<CommandHandle, Error> {
        self.dispatch(|seq| crate::mqtt::commands::PrintSpeedRequest::new(level, seq))
            .await
    }

    /// Bypasses rendering of specific objects within an active multi-model print job [REF-MQTT-LIFECYCLE].
    ///
    /// `object_ids` are `identify_id` values from the `slice_info.config` inside the **currently
    /// loaded** job's 3MF. They reference nothing when no job is loaded, which is why this is
    /// gated more tightly than [`pause_print`](Self::pause_print).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when `object_ids` is empty — that would publish an empty
    /// `obj_list`, a command that cannot skip anything.
    ///
    /// [`Error::InvalidState`] unless the cached print state is `Running` or `Paused` (or not yet
    /// observed). This follows bambuddy, which gates on exactly those two
    /// (`bambu_mqtt.py`). Pausing to inspect a failed part, skipping it, then resuming is a
    /// legitimate workflow, so `Paused` belongs alongside `Running`.
    ///
    /// Deliberately **not** gated on `xcam.allow_skip_parts`: that field reads `false` in every
    /// capture, including hardware the vendor documents as supporting the feature, so gating on
    /// it would break skip-objects outright. bambuddy parses it and likewise does not gate on it.
    pub async fn skip_objects(&mut self, object_ids: Vec<u32>) -> Result<CommandHandle, Error> {
        if object_ids.is_empty() {
            return Err(Error::InvalidArgument(
                "skip_objects requires at least one object id".into(),
            ));
        }
        // `None`/`Unknown` pass: an unobserved or unrecognized state can't confirm the job is
        // gone, and refusing on it would fail a legitimate skip on a client that hasn't polled.
        if let Some(status) = self.telemetry().print_status()
            && !matches!(
                status,
                PrintStatus::Running | PrintStatus::Paused | PrintStatus::Unknown
            )
        {
            return Err(Error::InvalidState(
                format!(
                    "skip_objects requires a running or paused print (observed state: {status:?})"
                )
                .into(),
            ));
        }
        self.dispatch(|seq| crate::mqtt::SkipObjectsRequest::new(object_ids, seq))
            .await
    }

    /// Triggers automated physical calibration routines on the printer chassis [REF-MQTT-LIFECYCLE].
    ///
    /// Use `CalibrationOption` flags combined with `|` to select routines:
    /// ```rust,ignore
    /// client.start_calibration(
    ///     CalibrationOption::BED_LEVELING | CalibrationOption::VIBRATION_COMPENSATION
    /// ).await?;
    /// ```
    ///
    /// The returned [`CommandHandle`] tracks the published command, not a completion signal, but
    /// the run is observable while it happens (verified on a P1S, firmware `01.10.00.00`):
    ///
    /// - [`print_progress()`](crate::client::Telemetry::print_progress) tracks it.
    ///   `percent` ramps 0 to 100 and `remaining_secs` counts down. This is one aggregate bar
    ///   across the whole sweep — a single-routine run spans the same full range as a
    ///   multi-routine one, so per-routine progress cannot be derived from it.
    /// - Per-routine boundaries come from
    ///   [`current_stage()`](crate::types::telemetry::PrinterTelemetry::current_stage) and
    ///   [`stage_queue()`](crate::types::telemetry::PrinterTelemetry::stage_queue), which decode
    ///   `stg_cur`/`stg` into [`PrintStage`](crate::types::telemetry::PrintStage). Both wire
    ///   fields arrive in incremental pushes, so this tracks in real time.
    /// - A [`PrintStage::Idle`](crate::types::telemetry::PrintStage::Idle) mid-run is normal:
    ///   after the last queued stage finishes it reads idle for the rest of the run while
    ///   `percent` keeps climbing. Completion is `gcode_state`/`percent`, never the stage.
    /// - A calibration run is distinguishable from a user print by `print_type == "system"`
    ///   with `subtask_name == "auto_cali_for_user_param.gcode"`; `layer_num`/`total_layer_num`
    ///   stay 0 and are meaningless here.
    ///
    /// # Unsupported routines
    ///
    /// The firmware accepts every option bit, acknowledges the command `"result": "success"`,
    /// and silently queues nothing for a routine the hardware doesn't run — so the wire never
    /// reports the skip. This method masks the request against
    /// [`supported_calibration()`](crate::quirks::ModelQuirks::supported_calibration)
    /// instead of trusting that ack: unsupported routines are dropped with a `log::warn!` and the
    /// remaining routines still run.
    ///
    /// **Vibration compensation (bit 2) is kept on every model.** Both upstreams send the bit
    /// for any model: BambuStudio's calibration dialog offers Vibration Compensation with no
    /// model gate (`Calibration.cpp`, gates at `:225-260`), and bambuddy's
    /// `start_calibration` (`bambu_mqtt.py`) sets it unconditionally (#358). This is
    /// separate from the print job's `vibration_cali` field, which
    /// [`start_print`](Self::start_print) sends as `false` by default on every model (#375).
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when *none* of the requested routines are supported on this
    /// model, since that request would otherwise be a silent no-op reported as success. A
    /// partially-supported request is not an error — it proceeds with whatever the model runs.
    ///
    /// [`Error::InvalidState`] while the printer is busy. Nothing is published:
    ///
    /// - A job is preparing, slicing, running or paused
    ///   ([`PrintStatus::is_busy`](crate::types::PrintStatus::is_busy)), another calibration
    ///   included. BambuStudio disables its Calibration button then (`StatusPanel::update_cali`);
    ///   what the firmware does with a calibration sent during a print is not known.
    /// - Filament is loading or unloading, or a cold pull is running, as for
    ///   [`start_print`](Self::start_print). BambuStudio doesn't check this one: bambino refuses
    ///   because a calibration moves the toolhead.
    ///
    /// A state that hasn't been reported on the current connection doesn't refuse the run, so
    /// poll telemetry after connecting. To stop a run, use
    /// [`cancel_calibration`](Self::cancel_calibration).
    ///
    /// Wire observations are P1S firmware `01.10.00.00`. See `reference/03_mqtt_telemetry.md`
    /// for the wire detail and stage-ID mapping.
    pub async fn start_calibration(
        &mut self,
        options: CalibrationOption,
    ) -> Result<CommandHandle, Error> {
        // The firmware acks unsupported option bits as "success" and silently queues nothing for
        // them, so the wire cannot tell a caller their routine was skipped. Mask against what the
        // model actually runs and refuse only when nothing at all would execute — a partial
        // request still does useful work, so failing it outright would break a caller that ORs in
        // every flag defensively.
        let supported = self.quirks().supported_calibration();
        let effective = options.intersection(supported);

        if effective.is_empty() {
            return Err(Error::ModelMismatch(
                "no requested calibration routine is supported on this model".into(),
            ));
        }
        self.check_not_busy("start a calibration")?;
        if effective != options {
            log::warn!(
                "dropping calibration option bits unsupported on this model: {:#08b} (requested {:#08b}, running {:#08b})",
                options.difference(supported).bits(),
                options.bits(),
                effective.bits()
            );
        }

        self.dispatch(|seq| crate::mqtt::CalibrationRequest::new(effective.bits(), seq))
            .await
    }

    /// Submits a `.3mf` print job from MicroSD storage for execution [REF-MQTT-LIFECYCLE].
    ///
    /// The model's quirks engine gates `nozzle_offset_cali`: it resolves the default when the
    /// config left it `None`, and forces it off on a single-nozzle model even if the caller set
    /// it explicitly.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when the config sets
    /// [`pa_profile_shared_by_type`](PrintJobConfig::pa_profile_shared_by_type) and
    /// [`Capabilities::pa_mode_support`](crate::client::Capabilities::pa_mode_support) does not
    /// allow it. BambuStudio offers the switch only on a printer reporting that support.
    ///
    /// [`Error::ModelMismatch`] when flow calibration is `CalibrationMode::Auto` and
    /// [`Capabilities::pa_calibration_auto_support`](crate::client::Capabilities::pa_calibration_auto_support)
    /// does not allow it. BambuStudio offers Auto only where it does.
    ///
    /// [`Error::ModelMismatch`] when the config's [`sliced_for`](PrintJobConfig::sliced_for) names
    /// a printer model this printer doesn't accept
    /// ([`ModelQuirks::accepts_sliced_for`](crate::quirks::ModelQuirks::accepts_sliced_for)), or
    /// says the file records none. Nothing is published. An A1 file started on a P1S commanded X
    /// -48.2 with the soft endstops off, and the printer made loud grinding noises (#657).
    /// [`PrintJobConfig::model_unchecked`] overrides it, with a `log::warn!`.
    ///
    /// **Supply the id when you have it**: take it from
    /// [`PrinterFile::sliced_for`](crate::client::PrinterFile::sliced_for) after
    /// [`upload_file`](Self::upload_file), or from
    /// [`ProjectRead::sliced_for`](crate::ftps::project::ProjectRead::sliced_for) from
    /// [`read_project`](crate::ftps::project::read_project) on a local copy, and pass it to
    /// [`PrintJobConfig::sliced_for`].
    ///
    /// Without one, `start_print` looks it up on the printer. On a printer that serves the
    /// port-6000 file tunnel
    /// ([`Capabilities::file_tunnel_support`](crate::client::Capabilities::file_tunnel_support);
    /// needs [`.with_file_tunnel()`](Self::with_file_tunnel)) it does what BambuStudio does: it
    /// lists the models on the file's storage (the card, or `emmc` for
    /// [`from_internal_storage`](PrintJobConfig::from_internal_storage)), finds `job_filename`,
    /// and reads its `Metadata/slice_info.config` with `SUB_FILE`. The tunnel session is
    /// disconnected afterwards, including one the caller had opened with
    /// [`file_tunnel()`](Self::file_tunnel), as
    /// [`read_running_job_images`](Self::read_running_job_images) does. **This tunnel read is not
    /// verified on hardware (#637).**
    ///
    /// **A printer without the tunnel (P1 and A1 series) reads the card file over FTPS**, from
    /// `/` + `job_filename`: the model named at the front of the file answers when a supported
    /// model carries that name. Otherwise, since FTPS has no `REST` and the slicers write
    /// `slice_info.config` after the G-code, this streams the file from the front until that
    /// member has passed, which takes about as long as downloading the file (nearly all of one
    /// that is mostly G-code) at FTPS throughput. The MQTT session is kept alive meanwhile.
    /// Only the wanted member is kept (see [`read_project`](Self::read_project)), so it suits
    /// an embedded caller, and stopping the transfer ends the FTPS session; the next FTPS call
    /// reconnects. Internal storage isn't on FTPS, so it is refused here. **Supply
    /// [`sliced_for`](PrintJobConfig::sliced_for) to skip the read.** Its timing on a printer is
    /// not verified (#717).
    ///
    /// Then it applies the same check. Any failure of the read (no tunnel connection, not
    /// listed or listed twice, no such member, unreadable, or the FTPS read failing) is an
    /// [`Error::ModelMismatch`] naming the cause and both ways forward
    /// ([`sliced_for`](PrintJobConfig::sliced_for) and
    /// [`model_unchecked`](PrintJobConfig::model_unchecked)), and nothing is published.
    ///
    /// [`Error::InvalidState`], before anything is read, while the printer is busy. Nothing is
    /// published, and BambuStudio disables Send in each of these states:
    ///
    /// - A print is preparing, slicing, running or paused
    ///   ([`PrintStatus::is_busy`](crate::types::PrintStatus::is_busy)). A printer answers a second
    ///   job with error `0500_4004`, and **an A1 Mini cancelled the running print** (bambuddy issue
    ///   #2598).
    /// - Filament is loading or unloading, or a cold pull is running: main status `1` or `7` in
    ///   bits 8-15 of [`PrinterTelemetry::ams_status`](crate::types::PrinterTelemetry::ams_status).
    ///   The print state stays idle or finished meanwhile. A P3C refused a job sent during a load.
    ///
    /// Poll telemetry until the state changes, then call again. A state that hasn't been reported
    /// doesn't refuse the job, and neither does one from before a reconnect, or held by a poisoned
    /// session that the send is about to redial. **So this can't catch every second job:** poll
    /// after connecting, and note that a printer can keep reporting `FINISH` for tens of seconds
    /// after it accepted a job (same issue).
    ///
    /// [`Error::InvalidState`], before anything is read, on a printer with a hotend rack (H3C,
    /// P3C, H2C) while the last report says the rack is reading its hotends
    /// (`device.nozzle.state` reading count above 0) or its status (`device.holder.stat`) is
    /// neither idle nor unknown. Nothing is published. BambuStudio disables Send in both states
    /// (`SelectMachineDialog::CheckErrorRackStatus`). A rack that hasn't been reported doesn't
    /// refuse the job, and neither does a status or reading count from before a reconnect, or
    /// held by a poisoned session that the send is about to redial.
    ///
    /// [`Error::InvalidArgument`], before anything is read, for a
    /// [`JobFileLocation::Card`] job (what
    /// [`PrintJobConfig::new`] builds) whose `job_filename` is in a folder: its url would be
    /// `ftp://<path>`, which reaches only the card root (#765). Move the file to the root;
    /// [`PrintJobConfig::for_file`] also starts a folder file listed through the file tunnel,
    /// or over FTPS on a model whose card mount is known. Nothing is published.
    ///
    /// [`Error::ModelMismatch`], before anything is read, for a
    /// [`for_file`](PrintJobConfig::for_file) job in a card folder on a model whose
    /// [`card_mount_path`](crate::quirks::ModelQuirks::card_mount_path) isn't known: its url would
    /// be `ftp://<path>`, which reaches only the card root (#765). Nothing is published.
    ///
    /// [`Error::InvalidArgument`], before anything is read, when the job's AMS routing is
    /// unsafe to send. Nothing is published. BambuStudio keeps Send disabled until the mapping
    /// is valid (`SelectMachineDialog::update_show_status`; `DevMappingUtil::is_valid_mapping_result`,
    /// `DevMapping.cpp`: every filament must map to a tray the printer reports, an empty
    /// result is invalid, and there is no override). bambino refuses where it can tell:
    ///
    /// - the config has no mapping and did not choose [`external_spool`](PrintJobConfig::external_spool);
    /// - a [`with_ams_mapping_result`](PrintJobConfig::with_ams_mapping_result) mapping left a
    ///   filament unmatched, while `config.ams` is still that mapping (no override: a mapping
    ///   the user chose goes through [`with_ams_mapping2`](PrintJobConfig::with_ams_mapping2));
    /// - a mapping, from any source, names a tray past its 32nd entry. An H3C or H2D sent more
    ///   than 32 entries hangs at the start of the print. Unmapped entries past the 32nd are cut
    ///   and the job is sent;
    /// - a mapping, from any source, maps nothing (every entry unmapped, or empty). The external
    ///   spool is chosen with [`external_spool`](PrintJobConfig::external_spool).
    ///
    /// **A hand-picked mapping gets only the 32-entry and nothing-mapped checks and the
    /// slot-exists check below. One with some entries unmapped is sent:** an unmapped entry can't be told from a
    /// filament index the plate doesn't use, so the caller is responsible for covering every
    /// filament the plate uses.
    ///
    /// [`Error::InvalidState`], also before anything is read, when telemetry can't confirm the
    /// routing. Poll telemetry (or `request_pushall`) first:
    ///
    /// - no AMS report has been received (a printer without an AMS still reports an empty one);
    /// - a mapped `ams_mapping2` entry names a unit and slot the report doesn't have, or an
    ///   external spool the printer hasn't reported (`vt_tray` on a single-nozzle printer,
    ///   `vir_slot` otherwise). The slot needn't hold filament, as in Studio's send;
    /// - [`external_spool`](PrintJobConfig::external_spool) was chosen and the printer reports
    ///   no external spool.
    ///
    /// A flat [`with_ams`](PrintJobConfig::with_ams) mapping gets the first, the 32-entry and the
    /// "nothing mapped" checks only: a flat channel is a bare local slot with no unit, so this check can't
    /// match it to a reported tray.
    ///
    /// **Materials are checked only when the config asks.** A mapping that feeds a PETG filament
    /// from a tray of PLA, or from an empty tray, is otherwise sent. After the two checks above,
    /// a config that called
    /// [`require_matching_materials`](PrintJobConfig::require_matching_materials) runs
    /// [`check_ams_mapping`](Self::check_ams_mapping)'s comparison, which does resolve a flat
    /// channel to its tray where it names one:
    ///
    /// - [`Error::InvalidArgument`] when the filaments' plate isn't the plate of
    ///   [`plate_gcode_path`](PrintJobConfig::plate_gcode_path), or that path isn't
    ///   `Metadata/plate_<N>.gcode`.
    /// - [`Error::MappingMismatch`] holding the blocking findings (an unmapped filament, a tray
    ///   the printer doesn't report, an empty tray, a tray of another material). Nothing is
    ///   published. BambuStudio's tray picker refuses these (`AmsMapingPopup::on_left_down`,
    ///   `AmsMappingPopup.cpp`).
    ///
    /// The non-blocking findings (an external spool of another type, one spool shared by several
    /// kinds of filament, a flat channel that names no single tray) don't stop the job;
    /// BambuStudio asks the user to confirm the first two. They come back in
    /// [`PrintStarted::findings`].
    pub async fn start_print(&mut self, config: &PrintJobConfig) -> Result<PrintStarted, Error> {
        if config.run_flow_calibration == CalibrationMode::Auto {
            let support = self
                .telemetry()
                .capabilities()
                .pa_calibration_auto_support();
            if !support.is_supported() {
                return Err(Error::ModelMismatch(
                    format!(
                        "Auto flow dynamics calibration not available on this printer ({support:?})"
                    )
                    .into(),
                ));
            }
        }
        if config.pa_profile_shared_by_type.is_some() {
            let support = self.telemetry().capabilities().pa_mode_support();
            if !support.is_supported() {
                return Err(Error::ModelMismatch(
                    format!("PA profile sharing not available on this printer ({support:?})")
                        .into(),
                ));
            }
        }
        // Before the sliced-for check, which can read the file: what these refuse reads nothing.
        self.check_not_busy("start a print")?;
        self.check_rack_allows_print()?;
        self.check_card_path_reachable(config)?;
        check_mapping_choice(config, self.quirks())?;
        self.check_mapping_against_telemetry(config)?;
        let findings = match &config.required_filaments {
            Some(filaments) => self.check_required_materials(filaments, config)?,
            None => Vec::new(),
        };
        let model = self.core.config.identity.model;
        match &config.sliced_for {
            SlicedFor::NotSupplied => {
                let id = self.sliced_for_from_printer(config).await?;
                refuse_unaccepted_model(model, id.as_deref(), "PrintJobConfig::model_unchecked()")?
            }
            SlicedFor::Model(id) => {
                refuse_unaccepted_model(model, id.as_deref(), "PrintJobConfig::model_unchecked()")?
            }
            SlicedFor::Unchecked => log::warn!(
                "start_print: sending {} without checking the model it was sliced for \
                 (printer {model}); a file for another model can command moves past this \
                 printer's travel",
                config.job_filename
            ),
        }
        let handle = self
            .dispatch(|seq| {
                crate::mqtt::commands::ProjectFileRequest::from_config(config, seq, model)
            })
            .await?;
        Ok(PrintStarted { handle, findings })
    }

    /// Refuses to start a job during another job, a filament change or a cold pull.
    ///
    /// `action` names the refused job in the error. BambuStudio disables Send in all three
    /// (`SelectMachineDialog::update_show_status`), and Calibration in the first. As in
    /// [`check_rack_allows_print`](Self::check_rack_allows_print), a state that wasn't reported
    /// on the live session passes: this runs before the send redials, so refusing on it would
    /// never clear.
    fn check_not_busy(&self, action: &str) -> Result<(), Error> {
        if let Some(status) = self.telemetry().live_busy_status() {
            return Err(Error::InvalidState(
                format!(
                    "a print or calibration is in progress (print state {status:?}); a second \
                     job could cancel it, so refusing to {action} until it has ended"
                )
                .into(),
            ));
        }
        let activity = match self.ams_main_status() {
            Some(AMS_MAIN_STATUS_FILAMENT_CHANGE) => "loading or unloading filament",
            Some(AMS_MAIN_STATUS_COLD_PULL) => "doing a cold pull",
            _ => return Ok(()),
        };
        Err(Error::InvalidState(
            format!(
                "the printer is {activity} (print.ams_status); refusing to {action} until it has \
                 finished"
            )
            .into(),
        ))
    }

    /// The main status of `print.ams_status`, `None` unless it was reported on the live session.
    pub(super) fn ams_main_status(&self) -> Option<u8> {
        let telemetry = self.telemetry();
        let cache = &self.core.mqtt.cache;
        if !telemetry.on_live_session(cache.last_ams_status_generation) {
            return None;
        }
        cache
            .last_ams_status
            .map(|status| (status >> AMS_MAIN_STATUS_SHIFT) as u8)
    }

    /// Compares a job's AMS mapping with the plate's filaments and the cached trays, returning every finding.
    ///
    /// Does what [`PrintJobConfig::require_matching_materials`] makes `start_print` do, without
    /// sending, and returns the warnings too. Each finding names a filament (1-based, as
    /// [`PlateFilament::id`](crate::ftps::project::PlateFilament::id)) and what is wrong:
    /// [`is_blocking`](crate::ams::MappingIssue::is_blocking) separates what BambuStudio refuses
    /// (an unmapped filament, a tray the printer doesn't report, an empty tray, a tray of another
    /// material) from what it only asks the user to confirm (an external spool of another type, one
    /// spool shared by several kinds of filament) or what couldn't be checked (a flat channel that
    /// names no single tray).
    ///
    /// The file's material is compared exactly with the tray's, folded as
    /// [`derive_ams_mapping`](Self::derive_ams_mapping) folds it (`Sup.PLA` is `PLA-S`). A flat
    /// [`with_ams`](PrintJobConfig::with_ams) mapping is resolved to trays where its channel names
    /// one; `0..=3` with an AMS Lite on an A2L and a standard unit 0 both reported is ambiguous
    /// and reported as unresolved. Only the filaments in `filaments` are checked.
    ///
    /// A job that chose [`external_spool`](PrintJobConfig::external_spool) is every filament on
    /// the single-nozzle printer's external spool. **On a printer with more than one nozzle it
    /// returns no findings for that choice**, since no spool is named.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidState`] when no AMS report has been received. Poll telemetry (or
    /// `request_pushall`) first.
    pub fn check_ams_mapping(
        &self,
        filaments: &PlateFilaments,
        config: &PrintJobConfig,
    ) -> Result<Vec<MappingFinding>, Error> {
        let Some(ams) = self.telemetry().ams() else {
            return Err(Error::InvalidState(
                "no AMS report has been received, so the job's mapping can't be checked; \
                 poll telemetry (or request_pushall) first"
                    .into(),
            ));
        };
        let quirks = self.quirks();
        let external = if quirks.physical_nozzle_count() == 1 {
            ExternalSpools::Single(self.telemetry().vt_tray())
        } else {
            ExternalSpools::PerId(self.telemetry().vir_slot().unwrap_or(&[]))
        };
        Ok(check_filament_mapping(
            filaments,
            config.ams.as_ref(),
            config.external_spool_chosen,
            ams,
            &external,
            quirks,
        ))
    }

    /// Runs the material check for a job that asked for it: refuses a plate mismatch or a blocking finding, and returns the warnings.
    fn check_required_materials(
        &self,
        filaments: &PlateFilaments,
        config: &PrintJobConfig,
    ) -> Result<Vec<MappingFinding>, Error> {
        match plate_of_gcode_param(&config.plate_gcode_path) {
            Some(plate) if plate == filaments.plate => {}
            Some(plate) => {
                return Err(Error::InvalidArgument(
                    format!(
                        "require_matching_materials was given the filaments of plate {}, but the \
                         job prints plate {plate} ({})",
                        filaments.plate, config.plate_gcode_path
                    )
                    .into(),
                ));
            }
            None => {
                return Err(Error::InvalidArgument(
                    format!(
                        "require_matching_materials can't tell which plate {:?} prints; it must be \
                         Metadata/plate_<N>.gcode",
                        config.plate_gcode_path
                    )
                    .into(),
                ));
            }
        }
        let (blocking, warnings): (Vec<_>, Vec<_>) = self
            .check_ams_mapping(filaments, config)?
            .into_iter()
            .partition(|finding| finding.issue.is_blocking());
        if blocking.is_empty() {
            Ok(warnings)
        } else {
            Err(Error::MappingMismatch(blocking))
        }
    }

    /// Asks the printer's firmware which nozzle each filament of `plate` should use, as BambuStudio does before it sends a job to a printer with a nozzle rack.
    ///
    /// Returns the reply's `mapping`, one nozzle position per filament index, for
    /// [`PrintJobConfig::with_nozzle_mapping`]. The call sequence for a rack printer:
    ///
    /// 1. [`derive_ams_mapping`](Self::derive_ams_mapping), for `ams`.
    /// 2. `get_auto_nozzle_mapping`.
    /// 3. [`PrintJobConfig::with_nozzle_mapping`] with the result.
    /// 4. [`start_print`](Self::start_print).
    ///
    /// **Single-source (BambuStudio's `DevNozzleMappingCtrl`) and unverified on hardware**: no
    /// reply was ever captured. BambuStudio keeps Send disabled until this reply comes back, and
    /// a `fail` reply blocks Send too. bambino doesn't enforce that: a job started without the
    /// mapping leaves the choice to the firmware. The cached AMS, external spool and
    /// `device.nozzle` telemetry are what the request reads, so poll telemetry first.
    ///
    /// Which request goes out follows `plate`: version 1 (the plate's nozzle groups) when
    /// [`dynamic_nozzle_map`](PlateFilaments::dynamic_nozzle_map) is set, else version 0 (the
    /// filament sequence, the AMS mapping and the hotends). `filament_sequence` is
    /// [`ProjectRead::filament_sequence`](crate::ftps::project::ProjectRead::filament_sequence)'s
    /// result for the plate, and only version 0 reads it. See [`AutoNozzleMappingRequest::v0`] and
    /// [`AutoNozzleMappingRequest::v1`] for what each sends.
    ///
    /// `Ok(None)` means the printer wasn't asked, or didn't answer with a mapping, and the job
    /// should go without one:
    ///
    /// - version 1 with no `<nozzle>` element on the plate;
    /// - version 0 with no nozzle on the right extruder, or an empty `ams` mapping;
    /// - a reply with no `mapping`, or an empty one (logged at `warn`).
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidArgument`] when this printer has no nozzle rack. Nothing is sent.
    /// - [`Error::ProtocolViolation`] when the printer answers `result` `"fail"` or `"failed"`,
    ///   carrying its `reason` and `errno`. The crate has no variant for a refused command that
    ///   carries them, and the printer's reply is what broke the exchange.
    /// - [`Error::Timeout`] when no reply with this request's `sequence_id` arrives within
    ///   [`set_command_timeout`](Self::set_command_timeout).
    pub async fn get_auto_nozzle_mapping(
        &mut self,
        job: &PrintJobConfig,
        plate: &PlateFilaments,
        filament_sequence: &[u32],
        ams: &AmsMappingResult,
    ) -> Result<Option<Vec<i32>>, Error> {
        let Some(handle) = self
            .request_auto_nozzle_mapping(job, plate, filament_sequence, ams)
            .await?
        else {
            return Ok(None);
        };
        let msg = self.await_reply(&handle).await?;
        AutoNozzleMappingReply::from_reply(&msg.payload)
            .ok_or_else(|| {
                Error::ProtocolViolation(
                    "get_auto_nozzle_mapping reply did not read as a get_auto_nozzle_mapping reply"
                        .into(),
                )
            })??
            .into_mapping()
    }

    /// Sends the `get_auto_nozzle_mapping` request without waiting, returning the handle that names it.
    ///
    /// Takes the same arguments as
    /// [`get_auto_nozzle_mapping()`](Self::get_auto_nozzle_mapping) and builds the same request.
    /// `Ok(None)` when that method would send nothing.
    ///
    /// The reply arrives from [`poll_telemetry()`](Self::poll_telemetry) as
    /// [`TelemetryEvent::Command`](super::TelemetryEvent::Command) carrying this handle and the
    /// message. Decode the message with [`AutoNozzleMappingReply::from_reply`], then
    /// [`into_mapping()`](AutoNozzleMappingReply::into_mapping) for the verdict. The event's
    /// [`CommandOutcome`](super::CommandOutcome) is not that verdict.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when this printer has no nozzle rack. Nothing is sent.
    pub async fn request_auto_nozzle_mapping(
        &mut self,
        job: &PrintJobConfig,
        plate: &PlateFilaments,
        filament_sequence: &[u32],
        ams: &AmsMappingResult,
    ) -> Result<Option<CommandHandle>, Error> {
        if !self.quirks().has_nozzle_rack() {
            return Err(Error::InvalidArgument(
                format!(
                    "get_auto_nozzle_mapping: {} has no nozzle rack",
                    self.core.config.identity.model
                )
                .into(),
            ));
        }
        // Whether there is anything to ask doesn't depend on the sequence id, so build once
        // here and stamp the id the dispatch mints. The request reads cached telemetry, which
        // can't be borrowed across `dispatch`'s `&mut self`.
        let request = if plate.dynamic_nozzle_map {
            AutoNozzleMappingRequest::v1(plate, 0)
        } else {
            AutoNozzleMappingRequest::v0(
                &AutoNozzleMappingV0Input {
                    job,
                    plate,
                    filament_sequence,
                    ams,
                    ams_report: self.telemetry().ams(),
                    external_spools: self.telemetry().vir_slot().unwrap_or(&[]),
                    nozzles: self
                        .telemetry()
                        .device()
                        .and_then(|device| device.nozzle.as_ref()),
                },
                0,
            )
        };
        let Some(mut request) = request else {
            log::debug!("get_auto_nozzle_mapping: nothing to ask, no request sent");
            return Ok(None);
        };
        self.dispatch(|seq| {
            request.print.sequence_id = seq.into();
            request
        })
        .await
        .map(Some)
    }

    /// Finds what model an on-printer file was sliced for when the config doesn't say: through the file tunnel as BambuStudio does, or on a printer without one by streaming the card file over FTPS.
    ///
    /// The tunnel read is unverified on hardware (#637), and so is the full FTPS read's timing
    /// (#717). Every failure is an [`Error::ModelMismatch`] naming the cause and both ways
    /// forward.
    async fn sliced_for_from_printer(
        &mut self,
        config: &PrintJobConfig,
    ) -> Result<Option<String>, Error> {
        let model = self.core.config.identity.model;
        if !self
            .telemetry()
            .capabilities()
            .file_tunnel_support()
            .is_supported()
        {
            let read = self.read_sliced_for_over_ftps(config).await;
            return lookup_outcome(model, config, "FTPS", read);
        }
        // A printer that reports it doesn't serve these reads answers the member read with `2`,
        // so refuse now, before any tunnel traffic. Nothing reported: try, as before.
        if matches!(
            config.file_location,
            JobFileLocation::InternalStorage | JobFileLocation::DevicePath(StorageKind::Internal)
        ) && self
            .telemetry()
            .capabilities()
            .internal_model_read_support()
            == Support::Reported(false)
        {
            return Err(Error::ModelMismatch(
                format!(
                    "{} was not checked against this printer ({model}): the printer reports \
                     (fun2 bit 17) that it does not serve reads of internal-storage models, so \
                     what model the file was sliced for can't be read. {WAYS_FORWARD}",
                    config.job_filename
                )
                .into(),
            ));
        }
        let read = self.read_sliced_for_through_tunnel(config).await;
        // A session that failed mid-read can't be reused, and one that worked isn't needed again.
        self.disconnect_file_tunnel().await;
        lookup_outcome(model, config, "the file tunnel", read)
    }

    /// Streams the job's card file over FTPS until the model it was sliced for is known.
    ///
    /// `project_settings.config`'s `printer_model`, before the G-code, answers when a supported
    /// model carries that name, and the transfer stops at the first G-code; otherwise the read goes
    /// on to `slice_info.config`'s `printer_model_id` (#770). Both name the preset the file was
    /// exported with, so the check is the same either way.
    ///
    /// For a printer without the file tunnel (P1 and A1). The path is the file the start command
    /// will name: `url: "ftp://<job_filename>"` names a file at the card root
    /// (`check_card_path_reachable` has refused a folder path), and a `CardPath` job's `file://`
    /// url ends in the same card path. Internal storage isn't on FTPS, so
    /// that location is a failure here.
    async fn read_sliced_for_over_ftps(
        &mut self,
        config: &PrintJobConfig,
    ) -> Result<Option<String>, String> {
        if config.file_location == JobFileLocation::InternalStorage {
            return Err(String::from(
                "this printer has no file tunnel, and FTPS reaches only the card, not internal storage",
            ));
        }
        if matches!(config.file_location, JobFileLocation::DevicePath(_)) {
            return Err(String::from(
                "the file was listed through the file tunnel, which this printer isn't set up to use, and FTPS can't open a tunnel path",
            ));
        }
        let path = format!("/{}", config.job_filename.trim_start_matches('/'));
        let read = self
            .read_project_over_ftps(
                &path,
                &ProjectReadOptions::default().sliced_for(),
                VecArena::new(SLICE_INFO_MAX_BYTES),
                &mut no_progress,
            )
            .await;
        sliced_for_of_read(read)
    }

    /// Refuses a card job in a folder whose url would be `ftp://<path>`.
    ///
    /// `ftp://` reaches only the card root: on a P1S `ftp://cache/x.3mf` raised `0500_4003` with
    /// a same-named file at the root and `0500_C010` without one (#765). That url is what a
    /// [`JobFileLocation::Card`] job sends, and a [`JobFileLocation::CardPath`] job on a model
    /// whose card mount isn't known. A root file is sent, since `ftp://<name>` is what the
    /// slicers send for one.
    fn check_card_path_reachable(&self, config: &PrintJobConfig) -> Result<(), Error> {
        if !config.job_filename.trim_start_matches('/').contains('/') {
            return Ok(());
        }
        match config.file_location {
            JobFileLocation::Card => {
                return Err(Error::InvalidArgument(
                    format!(
                        "{} is in a card folder, and PrintJobConfig::new starts it as ftp://, \
                         which reaches the card root alone; move it to the root \
                         (PrintJobConfig::for_file also starts a folder file listed through \
                         the file tunnel, or over FTPS where the model's card mount is known)",
                        config.job_filename
                    )
                    .into(),
                ));
            }
            JobFileLocation::CardPath if self.quirks().card_mount_path().is_none() => {}
            _ => return Ok(()),
        }
        Err(Error::ModelMismatch(
            format!(
                "{} is in a card folder, and this printer's ({}) card mount isn't known, so it \
                 can only be started as ftp://, which reaches the card root alone; move the file \
                 to the root",
                config.job_filename, self.core.config.identity.model
            )
            .into(),
        ))
    }

    /// Refuses a mapping the cached telemetry can't confirm: no AMS report yet, or a mapped entry naming a unit and slot (or external spool) the printer doesn't report.
    fn check_mapping_against_telemetry(&self, config: &PrintJobConfig) -> Result<(), Error> {
        let Some(ams) = self.telemetry().ams() else {
            return Err(Error::InvalidState(
                "no AMS report has been received, so the job's mapping can't be checked; \
                 poll telemetry (or request_pushall) first"
                    .into(),
            ));
        };
        let quirks = self.quirks();
        let single_nozzle = quirks.physical_nozzle_count() == 1;
        let external_reported = |id: Option<u8>| {
            if single_nozzle {
                self.telemetry().vt_tray().is_some()
            } else {
                self.telemetry().vir_slot().is_some_and(|trays| {
                    trays.iter().any(|tray| {
                        let tray_id = tray.id.trim().parse::<u8>().ok();
                        tray_id.is_some() && (id.is_none() || tray_id == id)
                    })
                })
            }
        };
        match &config.ams {
            None => {
                // `check_mapping_choice` has already established that the external spool was chosen.
                if !external_reported(None) {
                    return Err(Error::InvalidState(
                        "external_spool() chosen, but the printer has reported no external spool; \
                         poll telemetry (or request_pushall) first"
                            .into(),
                    ));
                }
            }
            Some(AmsSource::Structured(entries)) => {
                for entry in entries.iter().filter(|e| **e != AmsMapping2Entry::UNMAPPED) {
                    let present = if quirks.is_external_spool_id(entry.ams_id) {
                        external_reported(Some(entry.ams_id))
                    } else {
                        ams.tray(normalize_ams_unit_id(entry.ams_id), entry.slot_id)
                            .is_some()
                    };
                    if !present {
                        return Err(Error::InvalidState(
                            format!(
                                "the mapping names ams_id {} slot {}, which the printer's last \
                                 report doesn't have; poll telemetry (or request_pushall) first, \
                                 or fix the mapping",
                                entry.ams_id, entry.slot_id
                            )
                            .into(),
                        ));
                    }
                }
            }
            // A flat channel is a bare local slot with no unit, so no tray can be named from it.
            Some(AmsSource::Flat(_)) => {}
        }
        Ok(())
    }

    /// Lists the models on the job's storage, finds the job's file and parses its `slice_info.config`, over the file tunnel.
    async fn read_sliced_for_through_tunnel(
        &mut self,
        config: &PrintJobConfig,
    ) -> Result<Option<String>, String> {
        // Studio's file browser sends no storage for the External tab and the printer's label for
        // the Internal one (reference/08_file_service.md, `REQUEST_MEDIA_ABILITY`).
        let storage = match config.file_location {
            JobFileLocation::Card
            | JobFileLocation::CardPath
            | JobFileLocation::DevicePath(StorageKind::External) => None,
            JobFileLocation::InternalStorage
            | JobFileLocation::DevicePath(StorageKind::Internal) => Some(INTERNAL_STORAGE_LABEL),
        };
        let by_path = matches!(config.file_location, JobFileLocation::DevicePath(_));
        let mut tunnel = self
            .file_tunnel()
            .await
            .map_err(|e| format!("the connection failed: {e}"))?;
        let files = tunnel
            .list_files(FileKind::Model, storage)
            .await
            .map_err(|e| format!("listing the models failed: {e}"))?;
        let file = find_listed_model(files, &config.job_filename, by_path)?;
        let read = project_over_tunnel(
            &mut tunnel,
            &file,
            &ProjectReadOptions::default().slice_info(),
            &mut NoHook,
            &mut no_progress,
            VecArena::new(SLICE_INFO_MAX_BYTES),
        )
        .await;
        sliced_for_of_read(read)
    }
}

impl<MqttRawIO, MqttTls, MqttFactory, Timer> MqttView<'_, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
{
    /// Same as [`PrinterClient::pause_print`](super::PrinterClient::pause_print).
    pub async fn pause_print(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(StandardControlRequest::pause).await
    }

    /// Same as [`PrinterClient::resume_print`](super::PrinterClient::resume_print).
    pub async fn resume_print(&mut self) -> Result<CommandHandle, Error> {
        self.state.check_remote_resume("resume_print")?;
        self.dispatch(StandardControlRequest::resume).await
    }

    /// Same as [`PrinterClient::stop_print`](super::PrinterClient::stop_print).
    pub async fn stop_print(&mut self) -> Result<CommandHandle, Error> {
        self.dispatch(StandardControlRequest::stop).await
    }

    /// Same as [`PrinterClient::cancel_calibration`](super::PrinterClient::cancel_calibration).
    pub async fn cancel_calibration(&mut self) -> Result<CommandHandle, Error> {
        let telemetry = self.telemetry();
        // Only a job the live session names as another one refuses; anything unknown sends.
        if let Some(status) = telemetry.live_busy_status()
            && let Some(print_type) = telemetry.live_print_type()
            && !matches!(print_type, PRINT_TYPE_SYSTEM | PRINT_TYPE_IDLE | "")
        {
            return Err(Error::InvalidState(
                format!(
                    "the running job is not a calibration (print_type {print_type:?}, print state \
                     {status:?}); use stop_print to end it"
                )
                .into(),
            ));
        }
        self.dispatch(StandardControlRequest::stop).await
    }

    /// Same as [`PrinterClient::ignore_error_and_resume`](super::PrinterClient::ignore_error_and_resume).
    pub async fn ignore_error_and_resume(
        &mut self,
        error_code: impl Into<u32>,
    ) -> Result<CommandHandle, Error> {
        self.state.check_remote_resume("ignore_error_and_resume")?;
        let error_code = error_code.into();
        let job_id = self.state.cache.last_job_id.clone();
        self.dispatch(|seq| {
            crate::mqtt::HmsActionRequest::ignore(error_code, job_id.as_deref(), seq)
        })
        .await
    }

    /// Same as [`PrinterClient::resume_print_after_error`](super::PrinterClient::resume_print_after_error).
    pub async fn resume_print_after_error(
        &mut self,
        error_code: impl Into<u32>,
    ) -> Result<CommandHandle, Error> {
        self.state.check_remote_resume("resume_print_after_error")?;
        let error_code = error_code.into();
        let job_id = self.state.cache.last_job_id.clone();
        self.dispatch(|seq| {
            crate::mqtt::HmsActionRequest::resume(error_code, job_id.as_deref(), seq)
        })
        .await
    }

    /// Same as [`PrinterClient::stop_print_after_error`](super::PrinterClient::stop_print_after_error).
    pub async fn stop_print_after_error(
        &mut self,
        error_code: impl Into<u32>,
    ) -> Result<CommandHandle, Error> {
        let error_code = error_code.into();
        let job_id = self.state.cache.last_job_id.clone();
        self.dispatch(|seq| crate::mqtt::HmsActionRequest::stop(error_code, job_id.as_deref(), seq))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(name: &str, path: &str) -> TunnelFile {
        TunnelFile {
            name: String::from(name),
            path: Some(String::from(path)),
            time: 0,
            size: 1,
            storage: None,
        }
    }

    #[test]
    fn find_listed_model_by_path_tells_same_named_files_apart() {
        let files = || {
            alloc_vec([
                listed("x.gcode.3mf", "/media/usb0/x.gcode.3mf"),
                listed("x.gcode.3mf", "/media/usb0/cache/x.gcode.3mf"),
            ])
        };
        let picked = find_listed_model(files(), "/media/usb0/cache/x.gcode.3mf", true).unwrap();
        assert_eq!(
            picked.path.as_deref(),
            Some("/media/usb0/cache/x.gcode.3mf")
        );
        assert!(find_listed_model(files(), "/media/usb0/none.3mf", true).is_err());
        // A config from `new` holds a bare name, and two files of that name are ambiguous.
        assert!(find_listed_model(files(), "x.gcode.3mf", false).is_err());
    }

    fn alloc_vec<const N: usize>(files: [TunnelFile; N]) -> Vec<TunnelFile> {
        Vec::from(files)
    }
}
