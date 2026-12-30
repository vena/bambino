//! # Command Handles and Outcomes
//!
//! Every fire-and-forget [`PrinterClient`](super::PrinterClient) command returns a
//! [`CommandHandle`] naming the `sequence_id` it was published under. The printer answers every
//! command except `pushall` with an echo carrying that id [REF-MQTT-ACK].
//! [`poll_telemetry()`](super::PrinterClient::poll_telemetry) decodes that echo into a
//! [`CommandOutcome`] and delivers it as
//! [`TelemetryEvent::Command`](super::TelemetryEvent::Command); when no echo arrives it
//! reports the command as timed out or lost to a disconnect instead, so every echoing command
//! ends in exactly one outcome, as long as the caller polls. A caller that never does has only
//! the 200 newest undelivered timeouts and disconnects held for it; an older one is dropped
//! with a warning, and its command gets no outcome.
//! [`await_ack()`](super::PrinterClient::await_ack) waits for one command's outcome inline.
//!
//! **An accepted command is a received command, not an executed one.** On a P1S,
//! `set_airduct` and `buzzer_ctrl` ack `result: "success"` on hardware the printer does not
//! have, and `project_file` acks success for a file that does not exist
//! (`reference/03_mqtt_telemetry.md` §REF-MQTT-ACK). Whether a command took effect shows up in
//! later telemetry, and which field depends on the command — see that section's effect-signal
//! table.

#[cfg(not(feature = "std"))]
use alloc::collections::VecDeque;
#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};
#[cfg(feature = "std")]
use std::collections::VecDeque;

use serde::Deserialize;

use crate::diagnostics::{DecodedPrintError, ExtrusionCaliGetRequest, decode_print_error};
use crate::mqtt::client::MQTT_IN_FLIGHT_LIMIT;

/// Upper bound on commands awaiting an echo, matching the MQTT layer's own in-flight bound.
///
/// Reaching it resolves the oldest entry as [`CommandOutcome::TimedOut`] rather than growing
/// without limit on a link where echoes never arrive and the caller never polls.
pub(crate) const PENDING_COMMAND_LIMIT: usize = MQTT_IN_FLIGHT_LIMIT;

/// Upper bound on outcomes produced without a message and not yet delivered.
///
/// Reaching it drops the oldest, so a caller that sends commands but never polls can't grow the
/// queue without limit. Not below [`PENDING_COMMAND_LIMIT`]: one disconnect resolves that many
/// commands at once.
pub(crate) const READY_OUTCOME_LIMIT: usize = PENDING_COMMAND_LIMIT;

/// How many already-delivered outcomes [`await_ack()`](super::PrinterClient::await_ack) can still answer from.
pub(crate) const RESOLVED_OUTCOME_LIMIT: usize = 32;

/// The `command` a printer's own state push carries.
pub(crate) const PUSH_STATUS_COMMAND: &str = "push_status";

/// `command` values carried by genuine telemetry pushes rather than by a command echo.
const TELEMETRY_COMMANDS: &[&str] = &[PUSH_STATUS_COMMAND, crate::mqtt::PushAllRequest::COMMAND];

/// Whether `command` marks a telemetry push rather than a command echo.
///
/// The one test both `poll_telemetry`'s classifier and [`parse_command_echo`] apply, so the two
/// cannot disagree about whether a frame is a report or an echo.
pub(crate) fn is_telemetry_command(command: &str) -> bool {
    TELEMETRY_COMMANDS.contains(&command)
}

/// Whether the printer answers a command with an echo of its `sequence_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AckExpectation {
    /// The printer echoes the command.
    ///
    /// Confirmed on a P1S for every command bambino sends except `pushall`
    /// (`reference/03_mqtt_telemetry.md` §REF-MQTT-ACK); other models are unmeasured.
    Echoes,
    /// The printer sends no echo, so publishing is the whole outcome.
    ///
    /// `pushall` is the one such command: it triggers a state dump instead
    /// [REF-MQTT-LIFECYCLE].
    SettlesOnPublish,
}

/// Names a command this client published, for matching the printer's answer to it.
///
/// Only a [`PrinterClient`](super::PrinterClient) mints one, so a handle always refers to a
/// `sequence_id` this client actually sent.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandHandle {
    command: String,
    sequence_id: u32,
    ack: AckExpectation,
}

impl CommandHandle {
    pub(crate) fn new(command: String, sequence_id: u32, ack: AckExpectation) -> Self {
        Self {
            command,
            sequence_id,
            ack,
        }
    }

    /// Returns the wire command name, e.g. `"gcode_line"` or `"ams_filament_drying"`.
    pub fn command(&self) -> &str {
        &self.command
    }

    /// Returns the `sequence_id` the command was published under, which the printer echoes back.
    pub fn sequence_id(&self) -> u32 {
        self.sequence_id
    }

    /// Returns whether an echo is coming for this command.
    pub fn ack(&self) -> AckExpectation {
        self.ack
    }

    pub(crate) fn is_answered_by(&self, echo: &CommandEcho) -> bool {
        echo.command == self.command && echo.sequence_id == Some(self.sequence_id)
    }
}

/// The terminal outcome of one published command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOutcome {
    /// The printer echoed the command with `result: "success"` and no error code.
    ///
    /// Confirms receipt only, not that the command had any effect — see the module docs.
    Accepted,
    /// The printer echoed the command with a failure verdict.
    Refused(CommandRefusal),
    /// The printer echoed the command without any verdict.
    ///
    /// bambuddy #2732 records a P1S (01.10.00.00) answering commands it refused with a bare
    /// `{command, sequence_id}` and neither `result` nor `err_code`. Receipt is all
    /// this proves; it is not success.
    NoVerdict,
    /// No echo arrived before the command's deadline.
    ///
    /// Not evidence of rejection: the command may still have been executed. Deadlines are
    /// [`set_command_timeout()`](super::PrinterClient::set_command_timeout) from publish, and are
    /// only measured with a real clock ([`with_timer()`](super::PrinterClient::with_timer)).
    TimedOut,
    /// The MQTT session ended between publish and echo, so no echo can arrive.
    ///
    /// Sessions use Clean Session and subscribe afresh, and an echo arrives within milliseconds
    /// while a reconnect takes seconds, so an answer addressed to the old session is never
    /// delivered on the new one. The command may still have been executed.
    ConnectionLost,
    /// The command never echoes ([`AckExpectation::SettlesOnPublish`]), so publishing was the
    /// whole outcome.
    SettledOnPublish,
}

/// The printer's stated reasons for refusing a command.
///
/// Every field is as the printer sent it, and any of them may be absent: `result`/`reason` are
/// the generic pair, `err_code` a device error code, and `errno` a per-command code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRefusal {
    /// The echoed `result` string (`"fail"`, `"failed"`, …), when present.
    pub result: Option<String>,
    /// The echoed free-text `reason`, e.g. `"mqtt message verify failed"` when LAN developer
    /// mode is off. `None` when absent or empty.
    pub reason: Option<String>,
    /// Non-zero device error code.
    ///
    /// BambuStudio shows it through the same dialog as the `print_error` register
    /// (`DeviceManager.cpp`), so it decodes the same way — see
    /// [`decoded_error()`](Self::decoded_error).
    pub err_code: Option<u32>,
    /// Non-zero per-command code.
    ///
    /// For `ams_change_filament`, `-2` means the chamber and `-4` the AMS is too hot to load the
    /// filament without softening it; the echo's `soft_temp` field, when present, is the limit
    /// in °C (BambuStudio `DeviceManager.cpp`).
    pub errno: Option<i32>,
}

/// `err_code` of a command refused because it wasn't signed.
const ERR_CODE_NOT_SIGNED: u32 = 84_033_543;

/// What a signature refusal's `reason` contains, when it has one (`"mqtt message verify failed"`).
const SIGNING_REFUSAL_REASON: &str = "verify failed";

/// How many replies [`CommandTracker::track_silent`] keeps an eye out for.
const SILENT_COMMAND_LIMIT: usize = 8;

/// Why the printer refused a command over its signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SigningRefusal {
    /// The command wasn't signed, and with Developer Mode off the printer requires it.
    NotSigned,
}

impl core::fmt::Display for SigningRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotSigned => f.write_str(
                "the command wasn't signed, which the printer requires while Developer Mode is off",
            ),
        }
    }
}

impl CommandRefusal {
    /// Returns why the printer refused the command over its signature, or `None` for any other refusal.
    ///
    /// Decided by the [`err_code`](Self::err_code), unless the printer gave a
    /// [`reason`](Self::reason) that isn't about verification: BambuStudio's H2D catalog
    /// (`hms_en_094.json`) gives the same code an unrelated filament-loading text. A P1S refuses
    /// an unsigned command with the code alone, and no reason or an empty one.
    pub fn signing_refusal(&self) -> Option<SigningRefusal> {
        let other_reason = self
            .reason
            .as_deref()
            .is_some_and(|reason| !reason.is_empty() && !reason.contains(SIGNING_REFUSAL_REASON));
        match self.err_code {
            Some(ERR_CODE_NOT_SIGNED) if !other_reason => Some(SigningRefusal::NotSigned),
            _ => None,
        }
    }

    /// Decodes [`err_code`](Self::err_code) into its `MMMM_CCCC` short code.
    pub fn decoded_error(&self) -> Option<DecodedPrintError> {
        self.err_code.and_then(decode_print_error)
    }
}

/// A command paired with its terminal outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResolution {
    /// The command, as returned when it was published.
    pub handle: CommandHandle,
    /// What became of it.
    pub outcome: CommandOutcome,
}

/// The fields a command echo carries inside its `print`/`system`/`info` wrapper.
///
/// Everything but `command` is a raw [`serde_json::Value`] so an unexpected type in one field
/// degrades that field rather than failing the whole echo.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct EchoFields {
    command: Option<String>,
    sequence_id: Option<serde_json::Value>,
    result: Option<serde_json::Value>,
    reason: Option<serde_json::Value>,
    err_code: Option<serde_json::Value>,
    errno: Option<serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
struct EchoEnvelope {
    print: Option<EchoFields>,
    system: Option<EchoFields>,
    info: Option<EchoFields>,
    // `xcam_control_set` is published under `xcam`. BambuStudio reads its reply's `module_name`
    // under `print` (`ParseDetectionV1_0`), so an `xcam` reply is unconfirmed; checking the
    // wrapper costs nothing and keeps one from reading as an empty telemetry report.
    xcam: Option<EchoFields>,
}

/// A command echo read off the report topic — a frame whose wrapper names a command other than a telemetry push.
#[derive(Debug)]
pub(crate) struct CommandEcho {
    command: String,
    /// `None` when absent or not a decimal number; such an echo can never match a handle.
    sequence_id: Option<u32>,
    fields: EchoFields,
}

impl CommandEcho {
    /// The echoed wire command name.
    pub(crate) fn command(&self) -> &str {
        &self.command
    }

    /// Whether this reply to a command of ours shows Developer Mode on or off; `None` when it shows neither.
    ///
    /// `sent_in_print` is whether the command went out in the `print` wrapper: a P1S accepts
    /// `system` and `info` ones with Developer Mode off. A bare echo ([`CommandOutcome::NoVerdict`])
    /// never counts.
    ///
    /// `extrusion_cali_get` is read further. It answers `result: "fail"` when nothing is stored, so
    /// any `result` that comes with no error code and isn't a verification failure means the
    /// printer ran it.
    pub(crate) fn developer_mode(
        &self,
        verdict: &CommandOutcome,
        sent_in_print: bool,
    ) -> Option<bool> {
        match verdict {
            CommandOutcome::Refused(refusal) if refusal.signing_refusal().is_some() => Some(false),
            CommandOutcome::Accepted if sent_in_print => Some(true),
            CommandOutcome::Refused(refusal)
                if self.command == ExtrusionCaliGetRequest::COMMAND =>
            {
                // Read off the wire, so that a code in an unexpected type isn't taken for none.
                let no_code = self
                    .fields
                    .err_code
                    .as_ref()
                    .is_none_or(|code| code.is_null() || code.as_u64() == Some(0));
                let verify_failed = refusal
                    .reason
                    .as_deref()
                    .is_some_and(|reason| reason.contains(SIGNING_REFUSAL_REASON));
                (refusal.result.is_some() && no_code && !verify_failed).then_some(true)
            }
            _ => None,
        }
    }
}

/// Reads `payload` as a command echo, or returns `None` for anything else (telemetry, non-JSON).
///
/// Checks every wrapper a command echo arrives under (`print`, `system`, `info`, `xcam`), not only
/// `print`: a `system`-wrapped `ledctrl` echo otherwise deserializes as an empty telemetry
/// report.
pub(crate) fn parse_command_echo(payload: &[u8]) -> Option<CommandEcho> {
    let envelope: EchoEnvelope = serde_json::from_slice(payload).ok()?;
    [
        envelope.print,
        envelope.system,
        envelope.info,
        envelope.xcam,
    ]
    .into_iter()
    .flatten()
    .find_map(|mut fields| {
        let command = fields.command.take()?;
        if is_telemetry_command(&command) {
            return None;
        }
        let sequence_id = fields
            .sequence_id
            .as_ref()
            .and_then(crate::mqtt::client::parse_sequence_id);
        Some(CommandEcho {
            command,
            sequence_id,
            fields,
        })
    })
}

/// Decodes the verdict an echo carries.
///
/// A refusal is any of: a `result` beginning with `fail` in any case (BambuStudio's
/// `DevCalib.cpp` checks `"fail"`; the signature-verify refusal sends `"failed"`), a non-zero
/// numeric `err_code` (BambuStudio raises its error dialog on one regardless of `result`), or a
/// non-zero numeric `errno`. `result` compares case-insensitively because the inbound
/// `project_file` push spells it `"SUCCESS"`. Anything else without `result: "success"` is
/// [`CommandOutcome::NoVerdict`].
pub(crate) fn decode_verdict(echo: &CommandEcho) -> CommandOutcome {
    let fields = &echo.fields;
    let result = fields.result.as_ref().and_then(|v| v.as_str());
    let err_code = fields
        .err_code
        .as_ref()
        .and_then(|v| v.as_u64())
        .filter(|&code| code != 0)
        .and_then(|code| u32::try_from(code).ok());
    let errno = fields
        .errno
        .as_ref()
        .and_then(|v| v.as_i64())
        .filter(|&code| code != 0)
        .and_then(|code| i32::try_from(code).ok());
    let failed = result.is_some_and(|r| {
        r.get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("fail"))
    });

    if failed || err_code.is_some() || errno.is_some() {
        return CommandOutcome::Refused(CommandRefusal {
            result: result.map(ToString::to_string),
            reason: fields
                .reason
                .as_ref()
                .and_then(|v| v.as_str())
                .filter(|r| !r.is_empty())
                .map(ToString::to_string),
            err_code,
            errno,
        });
    }
    match result {
        Some(r) if r.eq_ignore_ascii_case("success") => CommandOutcome::Accepted,
        _ => CommandOutcome::NoVerdict,
    }
}

struct PendingCommand {
    handle: CommandHandle,
    /// Monotonic `now_millis()` after which the command resolves as timed out; `None` without a
    /// real clock or with the command timeout disabled.
    deadline_ms: Option<u64>,
    /// Whether it was published in the `print` wrapper, which its reply's wrapper needn't match.
    in_print: bool,
}

/// Bookkeeping that gives every echoing command at most one [`CommandOutcome`].
///
/// Commands wait in `pending` (publish order) until an echo matches, their deadline passes, or
/// the connection ends. Outcomes produced without a message — timeouts, disconnects, evictions
/// — queue in `ready` for `poll_telemetry()` to hand out, where the oldest is dropped past
/// [`READY_OUTCOME_LIMIT`]. Every delivered outcome is also kept
/// briefly in `resolved`, so `await_ack()` can answer for a command whose outcome the caller's
/// event loop already consumed. `silent` holds the client's own queries, whose replies the caller
/// never sees and which get no outcome.
#[derive(Default)]
pub(crate) struct CommandTracker {
    pending: VecDeque<PendingCommand>,
    ready: VecDeque<CommandResolution>,
    resolved: VecDeque<CommandResolution>,
    silent: VecDeque<CommandHandle>,
}

impl CommandTracker {
    /// Starts tracking `handle` if its command echoes; `in_print` is whether it went out in the `print` wrapper.
    pub(crate) fn track(
        &mut self,
        handle: &CommandHandle,
        deadline_ms: Option<u64>,
        in_print: bool,
    ) {
        if handle.ack != AckExpectation::Echoes {
            return;
        }
        if self.pending.len() >= PENDING_COMMAND_LIMIT
            && let Some(oldest) = self.pending.pop_front()
        {
            log::warn!(
                "{} commands awaiting an echo; resolving the oldest ({} seq {}) as timed out",
                PENDING_COMMAND_LIMIT,
                oldest.handle.command,
                oldest.handle.sequence_id
            );
            self.queue_ready(oldest.handle, CommandOutcome::TimedOut);
        }
        self.pending.push_back(PendingCommand {
            handle: handle.clone(),
            deadline_ms,
            in_print,
        });
    }

    /// Remembers a `print` query of the client's own, whose reply must not reach the caller.
    ///
    /// Call before publishing it, so that a cancelled wait still hides the reply.
    pub(crate) fn track_silent(&mut self, handle: CommandHandle) {
        if self.silent.len() >= SILENT_COMMAND_LIMIT {
            self.silent.pop_front();
        }
        self.silent.push_back(handle);
    }

    /// Whether `echo` answers a query [`track_silent`](Self::track_silent) remembers.
    pub(crate) fn is_silent(&self, echo: &CommandEcho) -> bool {
        self.silent.iter().any(|handle| handle.is_answered_by(echo))
    }

    /// Removes and returns the pending command `echo` answers, if any.
    pub(crate) fn take_answered(&mut self, echo: &CommandEcho) -> Option<CommandHandle> {
        let index = self
            .pending
            .iter()
            .position(|p| p.handle.is_answered_by(echo))?;
        self.pending.remove(index).map(|p| p.handle)
    }

    /// Returns the next outcome that needs no message: a queued one first, else the oldest pending command past its deadline.
    pub(crate) fn next_unanswered(&mut self, now_ms: Option<u64>) -> Option<CommandResolution> {
        if let Some(resolution) = self.ready.pop_front() {
            return Some(resolution);
        }
        let now_ms = now_ms?;
        let index = self
            .pending
            .iter()
            .position(|p| p.deadline_ms.is_some_and(|deadline| now_ms >= deadline))?;
        self.pending.remove(index).map(|p| CommandResolution {
            handle: p.handle,
            outcome: CommandOutcome::TimedOut,
        })
    }

    /// Returns the earliest deadline among the pending commands, or `None` when none has one.
    pub(crate) fn next_deadline_ms(&self) -> Option<u64> {
        self.pending.iter().filter_map(|p| p.deadline_ms).min()
    }

    /// Resolves every pending command as [`CommandOutcome::ConnectionLost`].
    pub(crate) fn connection_ended(&mut self) {
        self.silent.clear();
        for lost in core::mem::take(&mut self.pending) {
            self.queue_ready(lost.handle, CommandOutcome::ConnectionLost);
        }
    }

    /// Queues an outcome for `poll_telemetry()`, dropping the oldest at [`READY_OUTCOME_LIMIT`].
    fn queue_ready(&mut self, handle: CommandHandle, outcome: CommandOutcome) {
        if self.ready.len() >= READY_OUTCOME_LIMIT
            && let Some(dropped) = self.ready.pop_front()
        {
            log::warn!(
                "{} command outcomes undelivered; dropping the oldest ({} seq {}: {:?})",
                READY_OUTCOME_LIMIT,
                dropped.handle.command,
                dropped.handle.sequence_id,
                dropped.outcome
            );
        }
        self.ready.push_back(CommandResolution { handle, outcome });
    }

    /// Records an outcome that has been handed to the caller.
    pub(crate) fn remember(&mut self, resolution: &CommandResolution) {
        if self.resolved.len() >= RESOLVED_OUTCOME_LIMIT {
            self.resolved.pop_front();
        }
        self.resolved.push_back(resolution.clone());
    }

    /// Returns `handle`'s outcome if it is already known — queued but undelivered (removed, so it is not delivered twice) or delivered recently.
    pub(crate) fn take_known(&mut self, handle: &CommandHandle) -> Option<CommandOutcome> {
        if let Some(index) = self.ready.iter().position(|r| r.handle == *handle) {
            return self.ready.remove(index).map(|r| r.outcome);
        }
        self.resolved
            .iter()
            .find(|r| r.handle == *handle)
            .map(|r| r.outcome.clone())
    }

    /// Whether the command of ours that `echo` answers went out in the `print` wrapper.
    ///
    /// `None` when it answers none of ours, or one no longer awaiting an echo.
    pub(crate) fn sent_in_print(&self, echo: &CommandEcho) -> Option<bool> {
        if self.is_silent(echo) {
            return Some(true);
        }
        self.pending
            .iter()
            .find(|p| p.handle.is_answered_by(echo))
            .map(|p| p.in_print)
    }

    /// Whether `handle` is still awaiting an echo.
    pub(crate) fn is_pending(&self, handle: &CommandHandle) -> bool {
        self.pending.iter().any(|p| p.handle == *handle)
    }

    /// Stops tracking `handle` without producing an outcome event.
    pub(crate) fn forget(&mut self, handle: &CommandHandle) {
        self.pending.retain(|p| p.handle != *handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo(payload: &str) -> CommandEcho {
        parse_command_echo(payload.as_bytes()).expect("payload should read as a command echo")
    }

    fn handle(command: &str, sequence_id: u32) -> CommandHandle {
        CommandHandle::new(command.to_string(), sequence_id, AckExpectation::Echoes)
    }

    #[test]
    fn test_telemetry_pushes_are_not_echoes() {
        assert!(
            parse_command_echo(br#"{"print":{"command":"push_status","sequence_id":"58"}}"#)
                .is_none()
        );
        assert!(parse_command_echo(br#"{"print":{"command":"pushall"}}"#).is_none());
        assert!(parse_command_echo(br#"{"device":{}}"#).is_none());
        assert!(parse_command_echo(b"not json").is_none());
    }

    #[test]
    fn test_echo_found_under_every_command_wrapper() {
        for wrapper in ["print", "system", "info", "xcam"] {
            let payload =
                format!(r#"{{"{wrapper}":{{"command":"ledctrl","sequence_id":"30001"}}}}"#);
            let parsed = echo(&payload);
            assert!(
                handle("ledctrl", 30001).is_answered_by(&parsed),
                "wrapper {wrapper}"
            );
        }
    }

    #[test]
    fn test_verdict_success_in_any_case_is_accepted() {
        for result in ["success", "SUCCESS"] {
            let payload = format!(
                r#"{{"print":{{"command":"pause","sequence_id":"1","result":"{result}","reason":"success"}}}}"#
            );
            assert_eq!(decode_verdict(&echo(&payload)), CommandOutcome::Accepted);
        }
    }

    #[test]
    fn test_verdict_fail_spellings_are_refusals_with_reason() {
        for result in ["fail", "failed", "FAILED"] {
            let payload = format!(
                r#"{{"print":{{"command":"ams_filament_setting","sequence_id":"1","result":"{result}","reason":"mqtt message verify failed"}}}}"#
            );
            let CommandOutcome::Refused(refusal) = decode_verdict(&echo(&payload)) else {
                panic!("result {result} must be a refusal");
            };
            assert_eq!(refusal.result.as_deref(), Some(result));
            assert_eq!(
                refusal.reason.as_deref(),
                Some("mqtt message verify failed")
            );
        }
    }

    fn refusal(fields: &str) -> CommandRefusal {
        let payload = format!(r#"{{"print":{{"command":"pause","sequence_id":"1"{fields}}}}}"#);
        match decode_verdict(&echo(&payload)) {
            CommandOutcome::Refused(refusal) => refusal,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn test_signing_refusal_needs_the_code_and_no_other_reason() {
        let not_signed = Some(SigningRefusal::NotSigned);
        for (fields, expected) in [
            // Both shapes a P1S on 01.10.00.00 sent with Developer Mode off.
            (r#","err_code":84033543"#, not_signed),
            (r#","err_code":84033543,"reason":"""#, not_signed),
            (
                r#","result":"failed","err_code":84033543,"reason":"mqtt message verify failed""#,
                not_signed,
            ),
            // An H2D uses the same code for a filament-loading fault.
            (
                r#","result":"failed","err_code":84033543,"reason":"failed to load filament""#,
                None,
            ),
            (r#","err_code":83935249"#, None),
            (
                r#","result":"failed","reason":"mqtt message verify failed""#,
                None,
            ),
        ] {
            assert_eq!(refusal(fields).signing_refusal(), expected, "{fields}");
        }
    }

    #[test]
    fn test_what_a_reply_shows_about_developer_mode() {
        let shows = |command: &str, fields: &str, sent_in_print: bool| {
            let parsed = echo(&format!(
                r#"{{"print":{{"command":"{command}","sequence_id":"1"{fields}}}}}"#
            ));
            parsed.developer_mode(&decode_verdict(&parsed), sent_in_print)
        };
        let accepted = r#","result":"success""#;
        assert_eq!(shows("pause", accepted, true), Some(true));
        assert_eq!(shows("xcam_control_set", accepted, false), None);
        assert_eq!(shows("pause", "", true), None);
        assert_eq!(
            shows("pause", r#","result":"fail","reason":"""#, true),
            None
        );
        assert_eq!(shows("pause", r#","err_code":84033543"#, true), Some(false));

        // A P1S with no profiles stored fails the query with Developer Mode on.
        let query = "extrusion_cali_get";
        assert_eq!(
            shows(query, r#","result":"fail","reason":"""#, true),
            Some(true)
        );
        assert_eq!(
            shows(query, r#","result":"fail","reason":"Not find""#, true),
            Some(true)
        );
        assert_eq!(shows(query, accepted, true), Some(true));
        assert_eq!(shows(query, r#","err_code":84033543"#, true), Some(false));
        for unclear in [
            "",
            r#","result":"failed","reason":"mqtt message verify failed""#,
            r#","result":"fail","err_code":83935249"#,
            r#","result":"fail","err_code":"84033543""#,
        ] {
            assert_eq!(shows(query, unclear, true), None, "{unclear}");
        }
    }

    #[test]
    fn test_verdict_err_code_refuses_even_with_success_result() {
        let parsed = echo(
            r#"{"print":{"command":"project_file","sequence_id":"1","result":"success","err_code":83935249}}"#,
        );
        let CommandOutcome::Refused(refusal) = decode_verdict(&parsed) else {
            panic!("a non-zero err_code must be a refusal");
        };
        assert_eq!(refusal.err_code, Some(83935249));
        assert_eq!(
            refusal.decoded_error().map(|e| e.short_code),
            Some("0500_C011".to_string())
        );
    }

    #[test]
    fn test_verdict_errno_refuses_and_zero_codes_do_not() {
        let parsed = echo(
            r#"{"print":{"command":"ams_change_filament","sequence_id":"1","result":"success","errno":-2,"soft_temp":45}}"#,
        );
        assert!(matches!(
            decode_verdict(&parsed),
            CommandOutcome::Refused(CommandRefusal {
                errno: Some(-2),
                ..
            })
        ));
        let zero = echo(
            r#"{"print":{"command":"ams_change_filament","sequence_id":"1","result":"success","errno":0,"err_code":0}}"#,
        );
        assert_eq!(decode_verdict(&zero), CommandOutcome::Accepted);
    }

    #[test]
    fn test_verdict_bare_echo_is_no_verdict() {
        let parsed = echo(r#"{"print":{"command":"ams_filament_setting","sequence_id":"3"}}"#);
        assert_eq!(decode_verdict(&parsed), CommandOutcome::NoVerdict);
    }

    #[test]
    fn test_echo_must_match_command_and_sequence_id() {
        let parsed = echo(r#"{"print":{"command":"gcode_line","sequence_id":"30001"}}"#);
        assert!(handle("gcode_line", 30001).is_answered_by(&parsed));
        assert!(!handle("gcode_line", 30002).is_answered_by(&parsed));
        assert!(!handle("pause", 30001).is_answered_by(&parsed));
    }

    #[test]
    fn test_tracker_resolves_each_command_once() {
        let mut tracker = CommandTracker::default();
        let answered = handle("gcode_line", 30001);
        let expiring = handle("pause", 30002);
        let lost = handle("resume", 30003);
        tracker.track(&answered, Some(1_000), true);
        tracker.track(&expiring, Some(1_000), true);
        tracker.track(&lost, None, true);

        let parsed = echo(r#"{"print":{"command":"gcode_line","sequence_id":"30001"}}"#);
        assert_eq!(tracker.take_answered(&parsed), Some(answered.clone()));
        assert_eq!(
            tracker.take_answered(&parsed),
            None,
            "an echo resolves its command once"
        );

        assert!(
            tracker.next_unanswered(Some(999)).is_none(),
            "deadline not reached"
        );
        let timed_out = tracker
            .next_unanswered(Some(1_000))
            .expect("deadline reached");
        assert_eq!(timed_out.handle, expiring);
        assert_eq!(timed_out.outcome, CommandOutcome::TimedOut);

        tracker.connection_ended();
        let resolution = tracker
            .next_unanswered(None)
            .expect("disconnect queues an outcome");
        assert_eq!(resolution.handle, lost);
        assert_eq!(resolution.outcome, CommandOutcome::ConnectionLost);
        assert!(tracker.next_unanswered(Some(u64::MAX)).is_none());
    }

    #[test]
    fn test_tracker_ignores_commands_that_settle_on_publish() {
        let mut tracker = CommandTracker::default();
        let pushall = CommandHandle::new(
            "pushall".to_string(),
            30001,
            AckExpectation::SettlesOnPublish,
        );
        tracker.track(&pushall, Some(0), true);
        assert!(!tracker.is_pending(&pushall));
        assert!(tracker.next_unanswered(Some(u64::MAX)).is_none());
    }

    #[test]
    fn test_tracker_evicts_oldest_as_timed_out_at_the_limit() {
        let mut tracker = CommandTracker::default();
        for seq in 0..=PENDING_COMMAND_LIMIT as u32 {
            tracker.track(&handle("gcode_line", 30_000 + seq), None, true);
        }
        let evicted = tracker
            .next_unanswered(None)
            .expect("eviction queues an outcome");
        assert_eq!(evicted.handle, handle("gcode_line", 30_000));
        assert_eq!(evicted.outcome, CommandOutcome::TimedOut);
        assert!(tracker.is_pending(&handle("gcode_line", 30_000 + PENDING_COMMAND_LIMIT as u32)));
    }

    /// A caller that sends commands but never polls must not grow the undelivered queue without
    /// limit, through evictions or disconnects; the newest outcomes are the ones kept (#866).
    #[test]
    fn test_tracker_drops_oldest_undelivered_outcomes_at_the_limit() {
        let mut tracker = CommandTracker::default();
        let limit = READY_OUTCOME_LIMIT as u32;
        let sent = PENDING_COMMAND_LIMIT as u32 + limit + 10;
        for seq in 0..sent {
            tracker.track(&handle("gcode_line", 30_000 + seq), None, true);
        }
        assert_eq!(tracker.ready.len(), READY_OUTCOME_LIMIT);
        assert_eq!(tracker.ready[0].handle, handle("gcode_line", 30_010));

        tracker.connection_ended();
        assert_eq!(tracker.ready.len(), READY_OUTCOME_LIMIT);
        let newest = handle("gcode_line", 30_000 + sent - 1);
        assert_eq!(
            tracker.take_known(&newest),
            Some(CommandOutcome::ConnectionLost)
        );
        assert_eq!(tracker.take_known(&handle("gcode_line", 30_010)), None);
    }

    #[test]
    fn test_take_known_consumes_queued_but_keeps_delivered() {
        let mut tracker = CommandTracker::default();
        let queued = handle("pause", 30001);
        tracker.track(&queued, None, true);
        tracker.connection_ended();
        assert_eq!(
            tracker.take_known(&queued),
            Some(CommandOutcome::ConnectionLost)
        );
        assert!(
            tracker.next_unanswered(None).is_none(),
            "taken outcome is not delivered again"
        );

        let delivered = CommandResolution {
            handle: handle("resume", 30002),
            outcome: CommandOutcome::Accepted,
        };
        tracker.remember(&delivered);
        assert_eq!(
            tracker.take_known(&delivered.handle),
            Some(CommandOutcome::Accepted)
        );
        assert_eq!(
            tracker.take_known(&delivered.handle),
            Some(CommandOutcome::Accepted)
        );
    }
}
