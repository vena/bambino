#![cfg(feature = "cli")]

//! # Ack-Correlation Test Harness
//!
//! Answers one question per command, against real hardware: does the printer echo a response
//! carrying *the same `sequence_id` we sent*, distinct from the background `push_status`
//! telemetry stream (which runs its own independent, low-valued `sequence_id` counter
//! [REF-MQTT-ACK])?
//!
//! This is the evidence gate for `ACK_CORRELATED_COMMANDS` (`src/mqtt/client/mod.rs`): a command
//! on that allowlist gets strict `sequence_id`-correlated write-zombie detection, and a command
//! off it degrades to the permissive "any PUBLISH clears the timer" behavior. Adding a command
//! there on assumption rather than evidence is exactly the bug that shipped once already
//! (`pushall`, which has no ack at all, hung `bambino-cli monitor` against a real P1S), so
//! entries move onto the list only after a run of this harness reports `ACK` for them.
//!
//! A positive result is narrow on purpose: it means the printer *answers*, not that the command
//! does anything. The P1S sweep behind issue #26 acked `set_airduct` and `buzzer_ctrl` with
//! `result: "success"` on a machine that has neither an airduct damper nor a buzzer
//! [REF-MQTT-ACK]. Write-zombie detection needs exactly that narrow fact and nothing more.
//!
//! Unlike `probe.rs` — which captures whole response *windows* to characterize firmware
//! behavior — this harness cares about exactly one bit per command, and so builds each request
//! struct directly (rather than going through `PrinterClient`'s high-level wrappers) to pin the
//! `sequence_id` it must correlate against.

use std::io::{self, Write};
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use bambino::Error;
use bambino::client::{
    AirPurificationMode, BuzzerMode, DoorOpenCheck, NozzleBlobDetectMode, PrintStatus,
    XcamHaltSensitivity, XcamModule,
};
use bambino::diagnostics::ExtrusionCaliGetRequest;
use bambino::io::tokio::TokioTimer;
use bambino::mqtt::commands::{
    AirPrintDetectRequest, AirPurificationRequest, AmsControlOp, AmsFilamentSettingRequest,
    AutoRecoveryRequest, ChangeTemps, DoorOpenCheckRequest, FilamentBackupRequest, FilamentSpec,
    FilamentTangleDetectRequest, IdleHeatingProtectionRequest, NozzleBlobDetectRequest,
    SmartNozzleBlobDetectRequest, StoreSentFilesRequest, XcamControlRequest,
};
use bambino::mqtt::{
    AirductMode, AirductRequest, AmsChangeFilamentRequest, AmsControlRequest, AmsGetRfidRequest,
    BuzzerRequest, ClampedTaskId, GetAccessCodeRequest, PromptSoundRequest, SkipObjectsRequest,
    echo_key,
};
use bambino::types::VirtualTray;
use serde::{Deserialize, Serialize};

use crate::connection::{
    FULL_REPORT_MIN_KEYS, Printer, RESPONSE_TIMEOUT_SECS, Target, poll_raw_for, unix_now_secs,
    warn_of_held_access, write_report,
};
use crate::error::CliError;
use crate::redact::redact_secrets;

/// Default per-command listening window. Comfortably longer than the sub-second ack latency
/// `probe.rs` runs have observed on a P1S, while keeping a full default sweep short enough to
/// watch interactively.
pub(crate) const DEFAULT_ACK_WINDOW_SECS: u64 = 5;
/// Wire name of the print-start command, which the library sends only from `start_print`.
const PROJECT_FILE_COMMAND: &str = "project_file";
/// The `project_file` test's request, with placeholder ids. `project_file` *starts a print job*, so it
/// names a file that cannot exist on the SD card rather than a real one — nothing prints.
///
/// This does **not** make the test consequence-free, and the original claim here that "the
/// firmware rejects it" was wrong. The ack is receipt-only [REF-MQTT-ACK]: the printer returns
/// `result: "success"`, then asynchronously tries to fetch the file, fails to read it, and
/// raises a panel-latched `0500_C010` MicroSD read/write exception well after the capture window
/// has closed — the same failure mode [REF-FTPS-FLUSH] documents for a file dispatched before
/// its write buffers flushed. Observed on a real P1S. [`clear_project_file_error`] sends
/// `clean_print_error` afterwards to clear it.
///
/// The library doesn't expose this request, so it is kept as JSON.
/// `test_ack_probe_request_matches_from_config` (`src/mqtt/commands/mod.rs`) fails when it differs
/// from what `start_print` sends for a default job on a P1S.
const PROJECT_FILE_REQUEST: &str = include_str!("../../mqtt/commands/ack_probe_project_file.json");
/// How long to let `0500_C010` latch before clearing it. The error surfaces asynchronously,
/// after the ack; clearing too eagerly leaves it to appear once the harness has already exited.
const PROJECT_FILE_ERROR_SETTLE_SECS: u64 = 10;
/// Diameter the `extrusion_cali_get` test asks for when the printer reports none.
///
/// BambuStudio falls back to the same one for a model that lists no diameters [REF-DIAG-KPROF].
const DEFAULT_NOZZLE_DIAMETER: &str = "0.4";
/// `ams_id` of the main external spool, which a single-nozzle printer reports as `vt_tray`.
///
/// `PrinterClient::set_tray_filament` addresses it the same way.
const EXTERNAL_SPOOL_AMS_ID: i32 = 255;

/// Verdict strings recorded per entry and printed in the summary table.
mod verdict {
    /// A response echoing our exact `sequence_id` arrived — eligible for `ACK_CORRELATED_COMMANDS`.
    pub const ACK: &str = "ack_correlated";
    /// No response echoed our `sequence_id`, but other traffic did arrive — the connection was
    /// alive and the printer still said nothing, which is real evidence of "no ack".
    pub const NO_ACK: &str = "no_ack";
    /// Nothing at all arrived during the window. Says nothing about the command — the session
    /// may simply have been quiet (or dead). Re-run rather than recording this as evidence.
    pub const NO_TRAFFIC: &str = "inconclusive_no_traffic";
    /// The PUBLISH itself failed; the command never reached the printer.
    pub const PUBLISH_FAILED: &str = "publish_failed";
    /// The listening loop errored out mid-window.
    pub const CAPTURE_FAILED: &str = "capture_failed";
    /// A message echoed our `sequence_id` but identified itself as `push_status`. Should be
    /// impossible (the two counters are disjoint [REF-MQTT-ACK]); treated as unusable rather
    /// than silently counted as an ack.
    pub const AMBIGUOUS: &str = "ambiguous_push_status_collision";
    /// Nothing was published, because the printer didn't report what the request needs.
    pub const SKIPPED: &str = "skipped";
}

/// One command under test.
///
/// Results on a P1S, which back `ACK_CORRELATED_COMMANDS`: the first eight acked under issue
/// #26, `GetAccessCode` under #140, and every `print_option` test plus
/// `set_against_continued_heating_mode` on 2026-10-07. `xcam_control_set`, `set_door_stat` and
/// `print_cache_set` drew no reply on that model, which lacks all three features.
/// `extrusion_cali_get` and `ams_filament_setting` acked on a P1S (01.10.00.00) in both modes
/// (#907): with Developer Mode off each is refused with `err_code` 84033543 and no `result`; with
/// it on, the first answers `result: "fail"` when no profiles are stored and the second succeeds.
///
/// Entries stay here rather than being deleted: that evidence is model-specific, so the same
/// sweep is what confirms (or refutes) the allowlist on any other model, and re-running it is
/// the cheap way to re-verify after a firmware update. Add a variant for any future command
/// before putting it on the allowlist, never after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AckTest {
    AmsControl,
    AmsGetRfid,
    AmsChangeFilament,
    SkipObjects,
    ProjectFile,
    SetAirduct,
    PrintOption,
    BuzzerCtrl,
    GetAccessCode,
    XcamControlSet,
    SetDoorStat,
    SetAgainstContinuedHeatingMode,
    PrintCacheSet,
    PrintOptionAutoRecovery,
    PrintOptionFilamentBackup,
    PrintOptionTangleDetect,
    PrintOptionNozzleBlobDetect,
    PrintOptionSmartNozzleBlobDetect,
    PrintOptionAirPrintDetect,
    PrintOptionAirPurification,
    ExtrusionCaliGet,
    AmsFilamentSetting,
}

/// What the printer reported that some tests build their request from.
#[derive(Debug, Default)]
struct PayloadInputs {
    /// The installed nozzle's diameter, e.g. `"0.4"`.
    nozzle_diameter: Option<String>,
    /// The `print` object of a full status report, read just before the request is built.
    full_report: Option<serde_json::Value>,
    /// Whether the printer takes a slot's colour from `cols`/`ctype` (`fun2` bit 23).
    takes_color_list: bool,
}

/// Why a test has no request to publish.
#[derive(Debug)]
enum PayloadError {
    /// The printer didn't report what the request needs, so the test is skipped.
    Skip(String),
    Failed(CliError),
}

impl AckTest {
    /// The `command` string the printer sees, and the exact literal that would be added to
    /// `ACK_CORRELATED_COMMANDS` on a positive result. Also the `-t`/`--tests` selector for every
    /// test whose wire name is unique — see [`selector`](Self::selector).
    fn wire_command(&self) -> &'static str {
        match self {
            Self::AmsControl => AmsControlRequest::COMMAND,
            Self::AmsGetRfid => AmsGetRfidRequest::COMMAND,
            Self::AmsChangeFilament => AmsChangeFilamentRequest::COMMAND,
            Self::SkipObjects => SkipObjectsRequest::COMMAND,
            Self::ProjectFile => PROJECT_FILE_COMMAND,
            Self::SetAirduct => AirductRequest::COMMAND,
            Self::PrintOption => PromptSoundRequest::COMMAND,
            Self::BuzzerCtrl => BuzzerRequest::COMMAND,
            Self::GetAccessCode => GetAccessCodeRequest::COMMAND,
            Self::XcamControlSet => XcamControlRequest::COMMAND,
            Self::SetDoorStat => DoorOpenCheckRequest::COMMAND,
            Self::SetAgainstContinuedHeatingMode => IdleHeatingProtectionRequest::COMMAND,
            Self::PrintCacheSet => StoreSentFilesRequest::COMMAND,
            Self::PrintOptionAutoRecovery
            | Self::PrintOptionFilamentBackup
            | Self::PrintOptionTangleDetect
            | Self::PrintOptionNozzleBlobDetect
            | Self::PrintOptionSmartNozzleBlobDetect
            | Self::PrintOptionAirPrintDetect
            | Self::PrintOptionAirPurification => AutoRecoveryRequest::COMMAND,
            Self::ExtrusionCaliGet => ExtrusionCaliGetRequest::COMMAND,
            Self::AmsFilamentSetting => AmsFilamentSettingRequest::COMMAND,
        }
    }

    /// The `-t`/`--tests` name, unique per test.
    ///
    /// The wire command for most; the `print_option` tests after prompt sound share that wire
    /// name, so each is `print_option.<setting field>`.
    fn selector(&self) -> &'static str {
        match self {
            Self::PrintOptionAutoRecovery => "print_option.auto_recovery",
            Self::PrintOptionFilamentBackup => "print_option.auto_switch_filament",
            Self::PrintOptionTangleDetect => "print_option.filament_tangle_detect",
            Self::PrintOptionNozzleBlobDetect => "print_option.nozzle_blob_detect",
            Self::PrintOptionSmartNozzleBlobDetect => "print_option.nozzle_blob_detect_v2",
            Self::PrintOptionAirPrintDetect => "print_option.air_print_detect",
            Self::PrintOptionAirPurification => "print_option.air_purification",
            _ => self.wire_command(),
        }
    }

    fn description(&self) -> &'static str {
        match self {
            Self::AmsControl => "AMS feed resume (inert while idle)",
            Self::AmsGetRfid => {
                "RFID scan of AMS 0 slot 0 — advances filament to the reader node; a \"no tag\" \
                 response still answers the ack question, no genuine Bambu spool required"
            }
            Self::AmsChangeFilament => {
                "Unload from AMS 0 (slot/target 255, firmware-chosen temps). PHYSICAL: actuates \
                 the feeder and may heat the nozzle"
            }
            Self::SkipObjects => "Skip object index 1 (inert while no print is active)",
            Self::ProjectFile => {
                "Start a print of a deliberately nonexistent file. PHYSICAL: this is the \
                 print-start command, and it latches a 0500_C010 SD read/write error on the \
                 panel, which this harness clears afterwards"
            }
            Self::SetAirduct => {
                "Airduct damper to cooling — may be unsupported on P1/A1 (no chamber damper); a \
                 rejection response is a valid ack, silence means not-applicable"
            }
            Self::PrintOption => {
                "Prompt sound on (A1/A1 Mini/A2L feature). SETTING: enables notification sounds \
                 on a printer that has them"
            }
            Self::BuzzerCtrl => "Buzzer to silent/disarmed (H2-series feature)",
            Self::GetAccessCode => {
                "Ask the printer to report its own LAN access code (issue #140). Read-only: it \
                 queries a value the caller already had to know to connect, and changes nothing. \
                 A `system`-wrapped reply echoing our sequence_id is the evidence sought"
            }
            Self::XcamControlSet => {
                "Spaghetti detection on at medium (issue #616). SETTING: on a printer with the \
                 detector, this enables it at the firmware default; `xcam`-wrapped request, so \
                 the reply's wrapper is part of what is sought"
            }
            Self::SetDoorStat => {
                "Door-open check to pause the print (issue #617). SETTING: overwrites the \
                 door-open check on a printer with a door sensor"
            }
            Self::SetAgainstContinuedHeatingMode => {
                "Idle heating protection on (issue #618). SETTING: overwrites it on a printer \
                 that supports it"
            }
            Self::PrintCacheSet => {
                "Keep sent print files on external storage (issue #619). SETTING: overwrites it \
                 on a printer that supports it"
            }
            Self::PrintOptionAutoRecovery => {
                "Step-loss auto-recovery on, sending `option` and `auto_recovery` (#615). \
                 SETTING; supported on the P1S"
            }
            Self::PrintOptionFilamentBackup => {
                "AMS Filament Backup on (#615). SETTING; supported on the P1S"
            }
            Self::PrintOptionTangleDetect => "Filament tangle detection on (#615). SETTING",
            Self::PrintOptionNozzleBlobDetect => "Nozzle blob detection on (#615). SETTING",
            Self::PrintOptionSmartNozzleBlobDetect => {
                "Smart nozzle blob detection to on (#615). SETTING"
            }
            Self::PrintOptionAirPrintDetect => {
                "Non-visual air-printing detection on (#615). SETTING"
            }
            Self::PrintOptionAirPurification => {
                "End-of-print air purification to inside (#615). SETTING"
            }
            Self::ExtrusionCaliGet => {
                "List the stored K-profiles for the installed nozzle diameter (#907). Read-only. \
                 Sent twice, because the firmware ignores the first one on a connection; the \
                 second is the one tested"
            }
            Self::AmsFilamentSetting => {
                "Re-send the external spool's reported filament unchanged (#907). SETTING. Skipped \
                 when the printer reports no filament for it, or not all of its values"
            }
        }
    }

    /// True for commands that overwrite a persistent user setting on a printer that has the feature.
    ///
    /// Excluded from the default sweep, like the physically actuating ones, but needs no
    /// confirmation: each turns its feature on (prompt sound being the one that isn't
    /// protective), and on a printer without the feature it does nothing. `ams_filament_setting`
    /// instead writes back the values the printer just reported.
    fn changes_setting(&self) -> bool {
        matches!(
            self,
            Self::PrintOption
                | Self::XcamControlSet
                | Self::SetDoorStat
                | Self::SetAgainstContinuedHeatingMode
                | Self::PrintCacheSet
                | Self::PrintOptionAutoRecovery
                | Self::PrintOptionFilamentBackup
                | Self::PrintOptionTangleDetect
                | Self::PrintOptionNozzleBlobDetect
                | Self::PrintOptionSmartNozzleBlobDetect
                | Self::PrintOptionAirPrintDetect
                | Self::PrintOptionAirPurification
                | Self::AmsFilamentSetting
        )
    }

    /// True for commands that can actuate hardware or start a job even with the inert-most
    /// arguments this harness can give them. Excluded from the default sweep and gated behind
    /// an interactive confirmation, so `ack-probe` with no `-t` is safe to run unattended on an
    /// idle machine.
    fn is_physically_actuating(&self) -> bool {
        matches!(
            self,
            Self::AmsGetRfid | Self::AmsChangeFilament | Self::ProjectFile
        )
    }

    fn all_known() -> &'static [AckTest] {
        &[
            Self::AmsControl,
            Self::AmsGetRfid,
            Self::AmsChangeFilament,
            Self::SkipObjects,
            Self::ProjectFile,
            Self::SetAirduct,
            Self::PrintOption,
            Self::BuzzerCtrl,
            Self::GetAccessCode,
            Self::XcamControlSet,
            Self::SetDoorStat,
            Self::SetAgainstContinuedHeatingMode,
            Self::PrintCacheSet,
            Self::PrintOptionAutoRecovery,
            Self::PrintOptionFilamentBackup,
            Self::PrintOptionTangleDetect,
            Self::PrintOptionNozzleBlobDetect,
            Self::PrintOptionSmartNozzleBlobDetect,
            Self::PrintOptionAirPrintDetect,
            Self::PrintOptionAirPurification,
            Self::ExtrusionCaliGet,
            Self::AmsFilamentSetting,
        ]
    }

    /// Tests run when `-t`/`--tests` is omitted — everything except the physically actuating
    /// and setting-changing commands, which must be named explicitly.
    fn default_set() -> Vec<AckTest> {
        Self::all_known()
            .iter()
            .copied()
            .filter(|t| !t.is_physically_actuating() && !t.changes_setting())
            .collect()
    }

    /// Builds this test's wire payload with `seq` as its `sequence_id`.
    ///
    /// Arguments are chosen to be the least consequential ones the command accepts — the point
    /// is to observe the *response envelope*, not to make the command succeed. A firmware
    /// rejection is just as good an ack as a success [REF-MQTT-ACK].
    fn build_payload(
        &self,
        seq: u64,
        inputs: &PayloadInputs,
    ) -> Result<serde_json::Value, PayloadError> {
        let value = match self {
            Self::AmsControl => {
                serde_json::to_value(AmsControlRequest::new(AmsControlOp::Resume, seq))
            }
            Self::AmsGetRfid => serde_json::to_value(AmsGetRfidRequest::new(0, 0, seq)),
            Self::AmsChangeFilament => serde_json::to_value(AmsChangeFilamentRequest::unload(
                0,
                ChangeTemps::FIRMWARE,
                None,
                seq,
            )),
            Self::SkipObjects => serde_json::to_value(SkipObjectsRequest::new(vec![1], seq)),
            Self::ProjectFile => project_file_payload(seq),
            Self::SetAirduct => {
                serde_json::to_value(AirductRequest::new(AirductMode::Cooling, seq))
            }
            Self::PrintOption => serde_json::to_value(PromptSoundRequest::new(true, seq)),
            Self::BuzzerCtrl => serde_json::to_value(BuzzerRequest::new(BuzzerMode::Silent, seq)),
            Self::GetAccessCode => serde_json::to_value(GetAccessCodeRequest::new(seq)),
            Self::XcamControlSet => serde_json::to_value(XcamControlRequest::new(
                XcamModule::SpaghettiDetector,
                true,
                Some(XcamHaltSensitivity::Medium),
                seq,
            )),
            Self::SetDoorStat => {
                serde_json::to_value(DoorOpenCheckRequest::new(DoorOpenCheck::PausePrint, seq))
            }
            Self::SetAgainstContinuedHeatingMode => {
                serde_json::to_value(IdleHeatingProtectionRequest::new(true, seq))
            }
            Self::PrintCacheSet => serde_json::to_value(StoreSentFilesRequest::new(true, seq)),
            Self::PrintOptionAutoRecovery => {
                serde_json::to_value(AutoRecoveryRequest::new(true, seq))
            }
            Self::PrintOptionFilamentBackup => {
                serde_json::to_value(FilamentBackupRequest::new(true, seq))
            }
            Self::PrintOptionTangleDetect => {
                serde_json::to_value(FilamentTangleDetectRequest::new(true, seq))
            }
            Self::PrintOptionNozzleBlobDetect => {
                serde_json::to_value(NozzleBlobDetectRequest::new(true, seq))
            }
            Self::PrintOptionSmartNozzleBlobDetect => serde_json::to_value(
                SmartNozzleBlobDetectRequest::new(NozzleBlobDetectMode::On, seq),
            ),
            Self::PrintOptionAirPrintDetect => {
                serde_json::to_value(AirPrintDetectRequest::new(true, seq))
            }
            Self::PrintOptionAirPurification => serde_json::to_value(AirPurificationRequest::new(
                AirPurificationMode::Inside,
                seq,
            )),
            Self::ExtrusionCaliGet => serde_json::to_value(ExtrusionCaliGetRequest::new(
                None,
                Some(
                    inputs
                        .nozzle_diameter
                        .as_deref()
                        .unwrap_or(DEFAULT_NOZZLE_DIAMETER),
                ),
                seq,
            )),
            Self::AmsFilamentSetting => serde_json::to_value(
                external_spool_resend(inputs, seq).map_err(PayloadError::Skip)?,
            ),
        };

        value.map_err(|e| {
            PayloadError::Failed(CliError::Other(format!(
                "failed to serialize {} payload: {e}",
                self.wire_command()
            )))
        })
    }
}

/// Builds an `ams_filament_setting` holding exactly what the external spool reports, or says why it can't.
///
/// The command overwrites everything it carries, so a value the printer doesn't report is never
/// replaced with a default. The fields and address are those of BambuStudio's
/// `MachineObject::command_ams_filament_settings` (`DeviceManager.cpp`), plus `tray_sub_brands`,
/// which bambuddy's `_probe_developer_mode` (`bambu_mqtt.py`) sends too. Like bambuddy, it leaves
/// `setting_id` out when the printer reports none.
fn external_spool_resend(
    inputs: &PayloadInputs,
    seq: u64,
) -> Result<AmsFilamentSettingRequest, String> {
    let report = inputs
        .full_report
        .as_ref()
        .ok_or("no full status report arrived")?;
    let spool = main_external_spool(report)?;

    let preset = reported(spool.tray_info_idx.as_deref(), "tray_info_idx")?;
    let material = reported(spool.tray_type.as_deref(), "tray_type")?;
    let color = reported_color(spool.tray_color.as_deref(), "tray_color")?;
    let nozzle_temp_min = reported_temp(spool.nozzle_temp_min.as_deref(), "nozzle_temp_min")?;
    let nozzle_temp_max = reported_temp(spool.nozzle_temp_max.as_deref(), "nozzle_temp_max")?;
    // An empty sub-brand is a value to keep. Only a missing one stops the resend, because the
    // request would then carry the library's `"<material> Basic"` default.
    let sub_brands = spool
        .tray_sub_brands
        .as_deref()
        .ok_or("the external spool reports no tray_sub_brands")?;

    let mut request = AmsFilamentSettingRequest::new(
        EXTERNAL_SPOOL_AMS_ID,
        0,
        FilamentSpec {
            preset,
            material,
            nozzle_temp_min,
            nozzle_temp_max,
        },
        seq,
    )
    .with_sub_brands(sub_brands);
    if let Some(setting_id) = spool
        .filament_setting_id
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        request = request.with_setting_id(setting_id);
    }
    request.print.tray_color = color.to_owned();

    let cols = spool.cols.as_deref().unwrap_or_default();
    if inputs.takes_color_list {
        if cols.is_empty() {
            return Err("the external spool reports no cols".to_owned());
        }
        for col in cols {
            reported_color(Some(col), "cols")?;
        }
        request.print.cols = Some(cols.to_vec());
        request.print.ctype = Some(spool.ctype.ok_or("the external spool reports no ctype")?);
    } else if cols.iter().any(|col| col != color) {
        return Err(
            "the external spool reports more colours than this printer takes back".to_owned(),
        );
    }
    Ok(request)
}

/// Returns the main external spool from a full report's `print` object.
///
/// That is the `vir_slot` entry with id `255`, or the one `vt_tray` of a printer that sends no
/// `vir_slot`, whatever id it reports: a P1S says `254`.
fn main_external_spool(print: &serde_json::Value) -> Result<VirtualTray, String> {
    let slots = print.get("vir_slot").and_then(serde_json::Value::as_array);
    let raw = match slots {
        Some(slots) if !slots.is_empty() => slots.iter().find(|slot| {
            slot["id"]
                .as_str()
                .and_then(|id| id.parse().ok())
                .or_else(|| slot["id"].as_i64())
                == Some(i64::from(EXTERNAL_SPOOL_AMS_ID))
        }),
        _ => print.get("vt_tray").filter(|tray| tray.is_object()),
    }
    .ok_or("the printer reports no external spool")?;
    VirtualTray::deserialize(raw).map_err(|e| format!("the external spool doesn't parse: {e}"))
}

/// Returns `value` unless it is missing or empty.
fn reported<'a>(value: Option<&'a str>, field: &str) -> Result<&'a str, String> {
    match value {
        None => Err(format!("the external spool reports no {field}")),
        Some("") => Err(format!(
            "the external spool's {field} is empty (no filament set)"
        )),
        Some(value) => Ok(value),
    }
}

/// Returns a colour the printer will read back as the same one: `RRGGBBAA`, uppercase.
///
/// The firmware stores lowercase hex letters as `0` (`AmsFilamentSettingRequest::with_color`).
fn reported_color<'a>(value: Option<&'a str>, field: &str) -> Result<&'a str, String> {
    let color = reported(value, field)?;
    let valid = color.len() == 8
        && color
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'));
    valid
        .then_some(color)
        .ok_or_else(|| format!("the external spool's {field} {color:?} is not RRGGBBAA"))
}

/// Returns a nozzle temperature, refusing the `0` an unset spool reports.
fn reported_temp(value: Option<&str>, field: &str) -> Result<u32, String> {
    let text = reported(value, field)?;
    match text.parse() {
        Ok(0) => Err(format!("the external spool's {field} is 0 (not set)")),
        Ok(temp) => Ok(temp),
        Err(_) => Err(format!(
            "the external spool's {field} {text:?} is not a whole number"
        )),
    }
}

/// [`PROJECT_FILE_REQUEST`] with `seq` as its `sequence_id` and as the job's shared task id.
///
/// `start_print` can't serve the test, which has to choose the `sequence_id` it listens for.
fn project_file_payload(seq: u64) -> serde_json::Result<serde_json::Value> {
    let mut request: serde_json::Value = serde_json::from_str(PROJECT_FILE_REQUEST)?;
    let id = ClampedTaskId::from(seq).to_string();
    for key in ["sequence_id", "subtask_id", "project_id", "task_id"] {
        request["print"][key] = id.as_str().into();
    }
    Ok(request)
}

/// Lets clap parse `-t` and list the tests, from the same name and description tables.
impl clap::ValueEnum for AckTest {
    fn value_variants<'a>() -> &'a [Self] {
        Self::all_known()
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        let help = if self.is_physically_actuating() {
            format!(
                "{} (actuates hardware — not run by default)",
                self.description()
            )
        } else if self.changes_setting() {
            format!(
                "{} (changes a persistent setting — not run by default)",
                self.description()
            )
        } else {
            self.description().to_owned()
        };
        Some(clap::builder::PossibleValue::new(self.selector()).help(help))
    }
}

#[derive(Serialize)]
struct ObservedMessage {
    elapsed_ms: u64,
    payload: serde_json::Value,
}

#[derive(Serialize)]
struct AckEntry {
    /// The `-t` name, which tells apart tests sharing a `wire_command`.
    test: String,
    wire_command: String,
    description: String,
    /// The `sequence_id` actually put on the wire, as a string (matching the wire encoding).
    /// Left out, with `sent_payload`, when the test was skipped.
    #[serde(skip_serializing_if = "Option::is_none")]
    sequence_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sent_payload: Option<serde_json::Value>,
    window_secs: u64,
    verdict: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    skip_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    publish_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture_error: Option<String>,
    /// The full correlated response, verbatim, when one arrived.
    #[serde(skip_serializing_if = "Option::is_none")]
    ack: Option<ObservedMessage>,
    /// Top-level wrapper key of the correlated response (`print`/`system`/`info`/…).
    #[serde(skip_serializing_if = "Option::is_none")]
    ack_wrapper: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ack_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ack_result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ack_reason: Option<String>,
    /// Every message seen during the window that did *not* echo our `sequence_id`. A non-zero
    /// count is what makes a `no_ack` verdict meaningful rather than inconclusive.
    uncorrelated_message_count: usize,
    /// Distinct `command` names among those uncorrelated messages, for the report reader.
    uncorrelated_commands: Vec<String>,
    /// The last HMS list that arrived during the window; `null` when no message carried one.
    hms: Option<serde_json::Value>,
}

impl AckEntry {
    /// An entry for a test that hasn't published anything yet.
    fn new(test: AckTest, window: Duration, verdict: &'static str) -> Self {
        Self {
            test: test.selector().to_string(),
            wire_command: test.wire_command().to_string(),
            description: test.description().to_string(),
            sequence_id: None,
            sent_payload: None,
            window_secs: window.as_secs(),
            verdict,
            skip_reason: None,
            publish_error: None,
            capture_error: None,
            ack: None,
            ack_wrapper: None,
            ack_command: None,
            ack_result: None,
            ack_reason: None,
            uncorrelated_message_count: 0,
            uncorrelated_commands: Vec::new(),
            hms: None,
        }
    }

    fn skipped(test: AckTest, window: Duration, reason: String) -> Self {
        Self {
            skip_reason: Some(reason),
            ..Self::new(test, window, verdict::SKIPPED)
        }
    }
}

/// No `serial` field, deliberately — same reasoning as `ProbeReport` in `probe.rs`: the serial
/// is a credential, `-o/--output` takes an arbitrary path outside `.gitignore`'s
/// `ack_probe_report*.json` glob, and stderr conveys it to the operator without writing it down.
#[derive(Serialize)]
struct AckReport {
    model: String,
    timestamp: u64,
    window_secs: u64,
    /// The HMS list before the first test; `null` when the printer reported none, `[]` when it
    /// reported an empty one.
    hms_at_start: Option<serde_json::Value>,
    tests: Vec<AckEntry>,
    /// The HMS list in a full report requested after the last test; `null` when none arrived.
    hms_at_end: Option<serde_json::Value>,
}

/// Returns the payload's top-level wrapper object (`print`/`system`/`pushing`/`info`), for the report's `ack_wrapper`/`result`/`reason` fields.
///
/// Correlation itself goes through the library's `echo_key`, the code whose behavior this
/// harness exists to justify, rather than a copy of its traversal.
fn wrapper_object(
    payload: &serde_json::Value,
) -> Option<(&str, &serde_json::Map<String, serde_json::Value>)> {
    payload
        .as_object()?
        .iter()
        .find_map(|(key, inner)| Some((key.as_str(), inner.as_object()?)))
}

fn inner_str<'a>(
    inner: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Option<&'a str> {
    inner.get(key)?.as_str()
}

/// The one response that echoed our `sequence_id`, decomposed into the fields the report
/// records — the ack envelope's shape varies by command family [REF-MQTT-ACK], so `result`
/// and `reason` are optional even on a genuine ack.
struct AckObservation {
    message: ObservedMessage,
    wrapper: String,
    command: Option<String>,
    result: Option<String>,
    reason: Option<String>,
}

/// Outcome of one listening window.
struct Capture {
    ack: Option<AckObservation>,
    uncorrelated_count: usize,
    uncorrelated_commands: Vec<String>,
    hms: Option<serde_json::Value>,
    error: Option<String>,
}

/// Listens for `window` after a command was published, returning the first response whose
/// wrapper object echoes `expected_seq` plus a tally of everything else that arrived.
///
/// Keeps listening for the full window even after a match so `uncorrelated_commands` reflects
/// the whole window — the report reader needs to see that background telemetry was flowing
/// alongside the ack, which is what distinguishes a real correlated ack from a lucky read.
async fn capture_ack(client: &mut Printer, expected_seq: u32, window: Duration) -> Capture {
    let start = Instant::now();
    let mut ack = None;
    let mut uncorrelated_count = 0usize;
    let mut uncorrelated_commands: Vec<String> = Vec::new();
    let mut hms = None;

    // poll_raw() rather than poll_telemetry(): a rejection ack for an unsupported command may
    // not deserialize into a typed telemetry event at all, and the raw envelope is exactly what
    // the correlation logic under test operates on.
    let polled = poll_raw_for(client, window, |message| {
        let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&message.payload) else {
            return ControlFlow::Continue(());
        };
        let Some((wrapper, inner)) = wrapper_object(&payload) else {
            return ControlFlow::Continue(());
        };
        let command = inner_str(inner, "command").map(str::to_string);
        if let Some(list) = inner.get("hms") {
            hms = Some(redact_secrets(list.clone()));
        }

        if echo_key(&message.payload).is_some_and(|key| key.sequence_id == expected_seq) {
            if ack.is_none() {
                ack = Some(AckObservation {
                    message: ObservedMessage {
                        elapsed_ms: start.elapsed().as_millis() as u64,
                        payload: redact_secrets(payload.clone()),
                    },
                    wrapper: wrapper.to_string(),
                    command,
                    result: inner_str(inner, "result").map(str::to_string),
                    reason: inner_str(inner, "reason").map(str::to_string),
                });
            }
            return ControlFlow::Continue(());
        }

        uncorrelated_count += 1;
        if let Some(command) = command
            && !uncorrelated_commands.contains(&command)
        {
            uncorrelated_commands.push(command);
        }
        ControlFlow::Continue(())
    })
    .await;

    Capture {
        ack,
        uncorrelated_count,
        uncorrelated_commands,
        hms,
        error: polled.err().map(|e| e.to_string()),
    }
}

/// Requests a full status report and returns its `print` object, or `None` when none arrives in time.
///
/// Reads raw messages, so a field the printer left out stays missing instead of coming from the
/// client's merged cache.
async fn read_full_report(client: &mut Printer) -> Result<Option<serde_json::Value>, Error> {
    client.request_pushall().await?;
    let mut report = None;
    poll_raw_for(
        client,
        Duration::from_secs(RESPONSE_TIMEOUT_SECS),
        |message| {
            let print = serde_json::from_slice::<serde_json::Value>(&message.payload)
                .ok()
                .and_then(|mut json| json.get_mut("print").map(serde_json::Value::take))
                .filter(|print| {
                    print
                        .as_object()
                        .is_some_and(|print| print.len() > FULL_REPORT_MIN_KEYS)
                });
            match print {
                Some(print) => {
                    report = Some(print);
                    ControlFlow::Break(())
                }
                None => ControlFlow::Continue(()),
            }
        },
    )
    .await?;
    Ok(report)
}

/// Collects what `test`'s request is built from, asking the printer only when the test needs it.
async fn payload_inputs(client: &mut Printer, test: AckTest) -> Result<PayloadInputs, Error> {
    let full_report = if test == AckTest::AmsFilamentSetting {
        read_full_report(client).await?
    } else {
        None
    };
    let telemetry = client.telemetry();
    Ok(PayloadInputs {
        nozzle_diameter: telemetry
            .legacy_nozzle()
            .0
            .filter(|diameter| !diameter.is_empty())
            .map(str::to_owned),
        full_report,
        takes_color_list: telemetry
            .capabilities()
            .manual_multi_color_support()
            .is_supported(),
    })
}

/// Publishes an already-encoded request on the client's MQTT session.
async fn publish(client: &mut Printer, payload: &[u8]) -> Result<u16, Error> {
    client
        .mqtt()
        .await?
        .publish_command(payload, &TokioTimer::new())
        .await
}

/// Records `test` as skipped, saying so on stderr.
fn skip(idx: usize, total: usize, test: AckTest, window: Duration, reason: String) -> AckEntry {
    eprintln!(
        "[{}/{}] {} skipped, nothing sent: {reason}",
        idx + 1,
        total,
        test.selector()
    );
    AckEntry::skipped(test, window, reason)
}

async fn run_one(
    client: &mut Printer,
    idx: usize,
    total: usize,
    test: AckTest,
    window: Duration,
) -> Result<AckEntry, CliError> {
    let inputs = match payload_inputs(client, test).await {
        Ok(inputs) => inputs,
        Err(e) => {
            let reason = format!("reading the printer's status failed: {e}");
            return Ok(skip(idx, total, test, window, reason));
        }
    };
    // Taken before the tested request's id, so a reply to it can't match.
    let prime_seq = (test == AckTest::ExtrusionCaliGet).then(|| client.next_sequence_id());
    let seq = client.next_sequence_id();
    let payload_value = match test.build_payload(seq, &inputs) {
        Ok(payload) => payload,
        Err(PayloadError::Skip(reason)) => return Ok(skip(idx, total, test, window, reason)),
        Err(PayloadError::Failed(e)) => return Err(e),
    };
    // The clamped sequence_id the constructor actually wrote, not the raw counter — these
    // differ once the counter wraps TASK_ID_MAX, and it is the wire value we must match.
    let payload_bytes = serde_json::to_vec(&payload_value).map_err(|e| {
        CliError::Other(format!(
            "failed to encode {} payload: {e}",
            test.wire_command()
        ))
    })?;
    let sequence_id = echo_key(&payload_bytes)
        .ok_or_else(|| {
            CliError::Other(format!(
                "{} payload has no sequence_id to correlate against",
                test.wire_command()
            ))
        })?
        .sequence_id;

    eprint!(
        "[{}/{}] {} (seq {}, {}s window)... ",
        idx + 1,
        total,
        test.selector(),
        sequence_id,
        window.as_secs()
    );
    io::stderr().flush().unwrap_or(());

    // The firmware ignores the first `extrusion_cali_get` of a connection
    // (`ExtrusionCaliGetRequest`), which would read as "no ack". So one goes first, as
    // `PrinterClient::request_k_profiles` does; a reply to it counts as uncorrelated.
    let primed = match prime_seq {
        Some(prime_seq) => {
            let mut prime = payload_value.clone();
            prime["print"]["sequence_id"] = ClampedTaskId::from(prime_seq).to_string().into();
            publish(client, prime.to_string().as_bytes())
                .await
                .map(drop)
        }
        None => Ok(()),
    };
    let publish_result = match primed {
        Ok(()) => publish(client, &payload_bytes).await,
        Err(e) => Err(e),
    };

    let mut entry = AckEntry {
        sequence_id: Some(sequence_id.to_string()),
        // Redacted like every other JSON value reaching the report, even though no current
        // `build_payload` arm emits a credential. The module invites new `AckTest` variants
        // ("add a variant for any future command before putting it on the allowlist"), and
        // these reports are written expressly to be attached to bug reports — so the guarantee
        // has to hold structurally rather than by each future author remembering it.
        sent_payload: Some(redact_secrets(payload_value)),
        ..AckEntry::new(test, window, verdict::PUBLISH_FAILED)
    };

    if let Err(e) = publish_result {
        eprintln!("publish failed: {e}");
        entry.publish_error = Some(e.to_string());
        return Ok(entry);
    }

    let capture = capture_ack(client, sequence_id, window).await;
    entry.uncorrelated_message_count = capture.uncorrelated_count;
    entry.uncorrelated_commands = capture.uncorrelated_commands;
    entry.capture_error = capture.error;
    entry.hms = capture.hms;

    entry.verdict = match capture.ack {
        Some(observation) => {
            let ambiguous = observation.command.as_deref() == Some("push_status");
            entry.ack_wrapper = Some(observation.wrapper);
            entry.ack_command = observation.command;
            entry.ack_result = observation.result;
            entry.ack_reason = observation.reason;
            entry.ack = Some(observation.message);
            if ambiguous {
                verdict::AMBIGUOUS
            } else {
                verdict::ACK
            }
        }
        None if entry.capture_error.is_some() => verdict::CAPTURE_FAILED,
        None if entry.uncorrelated_message_count > 0 => verdict::NO_ACK,
        None => verdict::NO_TRAFFIC,
    };

    eprintln!(
        "{}{} ({} uncorrelated message{})",
        entry.verdict,
        entry
            .ack
            .as_ref()
            .map(|a| format!(
                " [{}.{} result={} in {}ms]",
                entry.ack_wrapper.as_deref().unwrap_or("?"),
                entry.ack_command.as_deref().unwrap_or("?"),
                entry.ack_result.as_deref().unwrap_or("?"),
                a.elapsed_ms
            ))
            .unwrap_or_default(),
        entry.uncorrelated_message_count,
        if entry.uncorrelated_message_count == 1 {
            ""
        } else {
            "s"
        }
    );

    Ok(entry)
}

/// Refuses to run against a printer that is printing, preparing, or paused.
///
/// Not politeness: `skip_objects` and `project_file` are only *inert* while idle — skipping an
/// object mid-print destroys the job, and [REF-MQTT-REPLAY] documents a `project_file` dispatch
/// during an active print halting the motion controller with `0500_4003`. Bails rather than
/// silently skipping those two tests, since a run started mid-print says nothing trustworthy
/// about the other commands' ack behavior either.
///
/// Requests a `pushall` first rather than just waiting on the incremental stream: an idle
/// printer's deltas frequently carry no `gcode_state` field at all, so polling alone leaves the
/// cache empty and the gate refuses a perfectly idle machine. `monitor` and `probe` both open
/// the same way.
async fn refuse_if_busy(client: &mut Printer) -> Result<(), CliError> {
    client
        .refresh_state(Duration::from_secs(RESPONSE_TIMEOUT_SECS))
        .await?;

    match client.telemetry().print_status() {
        Some(status) if status.is_busy() => Err(CliError::Other(format!(
            "printer is busy (gcode_state={status:?}) — ack-probe refuses to run during a \
                 print; skip_objects and project_file are destructive in that state"
        ))),
        // An unrecognized state is not confirmed idle. Upstream treats it as not busy (BambuStudio
        // `MachineObject::is_in_printing_status`, bambuddy `_ACTIVE_PRINT_STATES`), but only to gate
        // print starts the firmware refuses itself; this sends actuating commands it doesn't, and
        // `PrintStatus::is_busy` leaves that burden on safety callers.
        Some(PrintStatus::Unknown) | None => Err(CliError::Other(format!(
            "no recognized gcode_state received within {RESPONSE_TIMEOUT_SECS}s of a pushall — \
             cannot confirm the printer is idle, refusing to run"
        ))),
        Some(_) => Ok(()),
    }
}

/// Waits for a full status report and returns the HMS list the printer has reported, if any.
///
/// [`refuse_if_busy`] has already asked for the report.
async fn hms_at_start(client: &mut Printer) -> Result<Option<serde_json::Value>, CliError> {
    client
        .poll_telemetry_until(Duration::from_secs(RESPONSE_TIMEOUT_SECS), |telemetry| {
            telemetry.has_full_report()
        })
        .await?;
    warn_of_held_access(client).await;
    client
        .telemetry()
        .hms()
        .map(serde_json::to_value)
        .transpose()
        .map_err(|e| CliError::Other(format!("failed to serialize the HMS list: {e}")))
}

/// Clears the `0500_C010` the `project_file` test induces (see [`PROJECT_FILE_REQUEST`]).
///
/// The error latches on the printer's panel asynchronously, after the ack the test correlates
/// against — leaving it set would strand the operator with a hardware fault raised by a
/// diagnostic tool. Waits before clearing so the clear cannot race ahead of the error appearing.
///
/// Best-effort and deliberately non-fatal: this runs after every test has already been recorded,
/// so a failure here must not cost the caller the report. Says so on stderr instead.
async fn clear_project_file_error(client: &mut Printer) {
    eprint!(
        "\nClearing the 0500_C010 induced by project_file (waiting {}s for it to latch)... ",
        PROJECT_FILE_ERROR_SETTLE_SECS
    );
    io::stderr().flush().unwrap_or(());

    tokio::time::sleep(Duration::from_secs(PROJECT_FILE_ERROR_SETTLE_SECS)).await;

    match client.clear_print_error().await {
        Ok(_) => eprintln!("sent."),
        Err(e) => eprintln!(
            "failed: {e}\n  Clear it manually: bambino-cli control <IP> <SERIAL> clear-error"
        ),
    }

    eprintln!(
        "  clean_print_error is confirmed to clear this on a P1S; if the panel still shows \
         0500_C010, reinsert the MicroSD card."
    );
}

fn confirm_actuating_tests(tests: &[AckTest]) -> Result<bool, CliError> {
    let actuating: Vec<&str> = tests
        .iter()
        .filter(|t| t.is_physically_actuating())
        .map(|t| t.selector())
        .collect();
    if actuating.is_empty() {
        return Ok(true);
    }

    crate::prompt::confirm(&format!(
        "\
WARNING: the following selected tests actuate hardware or dispatch a print job:

  {}

`ams_change_filament` moves the feeder and may heat the nozzle.

`project_file` is the print-start command. It targets a deliberately nonexistent file, so
nothing prints — but the ack is receipt-only, and the printer then fails to read that file and
latches a `0500_C010` MicroSD read/write exception on its panel. This harness sends
`clean_print_error` afterwards to clear it, which is confirmed to work on a P1S. If that clear
does not take, run `bambino-cli control <IP> <SERIAL> clear-error`, or reinsert the card.

Clear the build plate, make sure no print is queued, and type 'yes' to continue.
",
        actuating.join("\n  ")
    ))
}

/// Prints the verdict table plus the copy-paste line for `ACK_CORRELATED_COMMANDS`.
fn print_summary(report: &AckReport) {
    eprintln!("\nack-probe summary ({}):", report.model);
    for entry in &report.tests {
        eprintln!(
            "  {:<36} {:<32} {}",
            entry.test,
            entry.verdict,
            match (&entry.skip_reason, &entry.ack_result) {
                (Some(reason), _) => reason.clone(),
                (None, Some(result)) => format!("result={result}"),
                (None, None) => format!("{} uncorrelated", entry.uncorrelated_message_count),
            }
        );
    }

    let mut confirmed: Vec<&str> = Vec::new();
    for entry in report.tests.iter().filter(|e| e.verdict == verdict::ACK) {
        // The print_option tests share a wire name; list it once.
        if !confirmed.contains(&entry.wire_command.as_str()) {
            confirmed.push(&entry.wire_command);
        }
    }
    if confirmed.is_empty() {
        eprintln!("\nNothing confirmed this run — ACK_CORRELATED_COMMANDS unchanged.");
    } else {
        eprintln!(
            "\nConfirmed ack-correlated — add to ACK_CORRELATED_COMMANDS (src/mqtt/client/mod.rs),\n\
             citing this report as the evidence source:\n    {}",
            confirmed
                .iter()
                .map(|c| format!("\"{c}\","))
                .collect::<Vec<_>>()
                .join("\n    ")
        );
    }

    if report
        .tests
        .iter()
        .any(|e| e.verdict == verdict::NO_TRAFFIC)
    {
        eprintln!(
            "\nSome tests saw no traffic at all — that is inconclusive, not evidence of \
             \"no ack\". Re-run those with a longer --window."
        );
    }
}

pub async fn run(
    target: &Target,
    output: &str,
    tests: Option<Vec<AckTest>>,
    window_secs: u64,
) -> Result<(), CliError> {
    let tests = tests.unwrap_or_else(AckTest::default_set);
    // `main` bounds --window to 1..=3600, so `capture_ack`'s `Instant + window` can't overflow.
    let window = Duration::from_secs(window_secs);

    if !confirm_actuating_tests(&tests)? {
        return Ok(());
    }

    let mut client = target.connect_mqtt().await?;

    refuse_if_busy(&mut client).await?;
    let hms_at_start = hms_at_start(&mut client).await?;

    eprintln!(
        "Probing {} command(s) for sequence_id-correlated acks...\n",
        tests.len()
    );

    let model = client.model();
    let serial_owned = client.serial().to_string();
    let timestamp = unix_now_secs();

    // A failing `run_one` stops the loop but must not skip the error clear or the report:
    // `project_file` latches 0500_C010 on the printer, and the entries so far are the result.
    // `AckEntry` needs a sequence_id and payload that a `run_one` failure may precede, so the
    // error is kept and returned after the report is written.
    let mut entries = Vec::new();
    let mut run_error = None;
    for (idx, test) in tests.iter().enumerate() {
        match run_one(&mut client, idx, tests.len(), *test, window).await {
            Ok(entry) => entries.push(entry),
            Err(e) => {
                eprintln!("\n{} failed: {e}; stopping the sweep", test.selector());
                run_error = Some(e);
                break;
            }
        }
    }

    let hms_at_end = match read_full_report(&mut client).await {
        Ok(report) => report.and_then(|print| print.get("hms").cloned().map(redact_secrets)),
        Err(e) => {
            eprintln!("\nReading the HMS list after the last test failed: {e}");
            None
        }
    };

    if tests.contains(&AckTest::ProjectFile) {
        clear_project_file_error(&mut client).await;
    }

    eprintln!("Probing {model} (serial {serial_owned})");

    let report = AckReport {
        model: format!("{:?}", model),
        timestamp,
        window_secs: window.as_secs(),
        hms_at_start,
        tests: entries,
        hms_at_end,
    };

    print_summary(&report);
    let written = write_report(output, &report);
    match run_error {
        Some(e) => Err(e),
        None => written,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const SEQ: u64 = 31337;

    fn spool() -> Value {
        json!({
            "id": "254",
            "tray_info_idx": "GFG99",
            "tray_type": "PETG",
            "tray_sub_brands": "",
            "tray_color": "0A1B2CFF",
            "nozzle_temp_min": "220",
            "nozzle_temp_max": "270",
        })
    }

    fn vt_tray(tray: Value) -> PayloadInputs {
        PayloadInputs {
            full_report: Some(json!({ "vt_tray": tray })),
            ..PayloadInputs::default()
        }
    }

    fn resend(inputs: &PayloadInputs) -> Value {
        AckTest::AmsFilamentSetting
            .build_payload(SEQ, inputs)
            .expect("a fully reported spool is re-sent")
    }

    fn skip_reason(inputs: &PayloadInputs) -> String {
        match AckTest::AmsFilamentSetting.build_payload(SEQ, inputs) {
            Err(PayloadError::Skip(reason)) => reason,
            other => panic!("expected a skip, got {other:?}"),
        }
    }

    #[test]
    fn test_filament_resend_carries_reported_values_unchanged() {
        // Compared whole, so a field the library adds later can't slip in with a default.
        assert_eq!(
            resend(&vt_tray(spool())),
            json!({ "print": {
                "command": "ams_filament_setting",
                "sequence_id": "31337",
                "ams_id": 255,
                "slot_id": 0,
                "tray_id": 254,
                "tray_info_idx": "GFG99",
                "tray_type": "PETG",
                "tray_sub_brands": "",
                "tray_color": "0A1B2CFF",
                "nozzle_temp_min": 220,
                "nozzle_temp_max": 270,
            } })
        );
    }

    #[test]
    fn test_filament_resend_keeps_setting_id_and_sub_brand() {
        let mut tray = spool();
        tray["setting_id"] = "GFSG99_01".into();
        tray["tray_sub_brands"] = "PETG HF".into();
        let sent = resend(&vt_tray(tray));
        assert_eq!(sent["print"]["setting_id"], "GFSG99_01");
        assert_eq!(sent["print"]["tray_sub_brands"], "PETG HF");
    }

    #[test]
    fn test_filament_resend_takes_the_main_spool_from_vir_slot() {
        let mut left = spool();
        left["tray_info_idx"] = "GFA00".into();
        let mut main = spool();
        main["id"] = "255".into();
        let inputs = |slots: Value| PayloadInputs {
            full_report: Some(json!({ "vir_slot": slots })),
            ..PayloadInputs::default()
        };
        let sent = resend(&inputs(json!([left.clone(), main])));
        assert_eq!(sent["print"]["ams_id"], 255);
        assert_eq!(sent["print"]["tray_info_idx"], "GFG99");
        skip_reason(&inputs(json!([left])));
    }

    #[test]
    fn test_filament_resend_color_list() {
        let mut tray = spool();
        tray["cols"] = json!(["0A1B2CFF", "FFFFFFFF"]);
        let mut inputs = vt_tray(tray.clone());
        assert!(skip_reason(&inputs).contains("colours"));

        inputs.takes_color_list = true;
        assert!(skip_reason(&inputs).contains("ctype"));

        tray["ctype"] = 0.into();
        inputs = vt_tray(tray);
        inputs.takes_color_list = true;
        let sent = resend(&inputs);
        assert_eq!(sent["print"]["cols"], json!(["0A1B2CFF", "FFFFFFFF"]));
        assert_eq!(sent["print"]["ctype"], 0);

        inputs = vt_tray(spool());
        inputs.takes_color_list = true;
        assert!(skip_reason(&inputs).contains("cols"));
    }

    #[test]
    fn test_filament_resend_skips_without_a_spool() {
        skip_reason(&PayloadInputs::default());
        for report in [
            json!({}),
            json!({ "vt_tray": null }),
            json!({ "vir_slot": [] }),
        ] {
            let reason = skip_reason(&PayloadInputs {
                full_report: Some(report),
                ..PayloadInputs::default()
            });
            assert!(reason.contains("no external spool"), "{reason}");
        }
    }

    #[test]
    fn test_filament_resend_skips_an_unset_spool() {
        // An unset P1S external spool, as in `tests/mocks/P1S.json`.
        let reason = skip_reason(&vt_tray(json!({
            "id": "254",
            "tray_info_idx": "",
            "tray_type": "",
            "tray_sub_brands": "",
            "tray_color": "FFFFFF00",
            "nozzle_temp_min": "0",
            "nozzle_temp_max": "0",
        })));
        assert!(reason.contains("empty"), "{reason}");
    }

    #[test]
    fn test_filament_resend_skips_on_any_unusable_field() {
        let cases = [
            ("tray_info_idx", json!("")),
            ("tray_type", json!("")),
            ("tray_color", json!("")),
            ("tray_color", json!("0a1b2cff")),
            ("tray_color", json!("0A1B2C")),
            ("nozzle_temp_min", json!("0")),
            ("nozzle_temp_max", json!("hot")),
        ];
        for (field, value) in cases {
            let mut tray = spool();
            tray[field] = value;
            let reason = skip_reason(&vt_tray(tray));
            assert!(reason.contains(field), "{field}: {reason}");
        }
        for field in [
            "tray_info_idx",
            "tray_type",
            "tray_sub_brands",
            "tray_color",
            "nozzle_temp_min",
            "nozzle_temp_max",
        ] {
            let mut tray = spool();
            tray.as_object_mut().unwrap().remove(field);
            let reason = skip_reason(&vt_tray(tray));
            assert!(reason.contains(field), "{field}: {reason}");
        }
    }

    #[test]
    fn test_extrusion_cali_get_uses_reported_diameter_or_default() {
        for (reported, sent) in [(Some("0.6"), "0.6"), (None, "0.4")] {
            let inputs = PayloadInputs {
                nozzle_diameter: reported.map(str::to_owned),
                ..PayloadInputs::default()
            };
            let payload = AckTest::ExtrusionCaliGet
                .build_payload(SEQ, &inputs)
                .unwrap();
            assert_eq!(
                payload,
                json!({ "print": {
                    "command": "extrusion_cali_get",
                    "sequence_id": "31337",
                    "nozzle_diameter": sent,
                } })
            );
        }
    }

    #[test]
    fn test_default_set() {
        assert!(AckTest::AmsFilamentSetting.changes_setting());
        assert!(!AckTest::AmsFilamentSetting.is_physically_actuating());
        assert_eq!(
            AckTest::default_set(),
            [
                AckTest::AmsControl,
                AckTest::SkipObjects,
                AckTest::SetAirduct,
                AckTest::BuzzerCtrl,
                AckTest::GetAccessCode,
                AckTest::ExtrusionCaliGet,
            ]
        );
    }

    #[test]
    fn test_skipped_entry_records_reason_and_no_payload() {
        let entry = AckEntry::skipped(
            AckTest::AmsFilamentSetting,
            Duration::from_secs(5),
            "no spool".to_owned(),
        );
        let entry = serde_json::to_value(entry).unwrap();
        assert_eq!(entry["verdict"], "skipped");
        assert_eq!(entry["skip_reason"], "no spool");
        assert!(entry.get("sent_payload").is_none());
        assert!(entry.get("sequence_id").is_none());
        // Written as null, so "not reported" can't be read as an empty list.
        assert_eq!(entry.get("hms"), Some(&Value::Null));
    }
}
