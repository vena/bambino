//! Whether the printer lets this client control it, worked out from what the connection has shown.

use core::fmt;

use crate::types::TelemetryReport;

/// Whether the printer accepts this client's control commands.
///
/// Returned by [`connect_mqtt()`](super::PrinterClient::connect_mqtt) and delivered by
/// [`poll_telemetry()`](super::PrinterClient::poll_telemetry) as
/// [`TelemetryEvent::ControlAccess`](super::TelemetryEvent::ControlAccess) when it changes. It is
/// information only: commands are sent whatever it says, and a printer that refuses one answers
/// with a [`CommandRefusal`](super::CommandRefusal).
///
/// The [`Display`](fmt::Display) text is written for a user to read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ControlAccess {
    /// Developer Mode is on, so the printer accepts commands.
    Full,
    /// The printer refuses most control commands; status, files and the camera still work.
    ReadOnly(ReadOnlyReason),
    /// The printer hasn't shown yet whether Developer Mode is on.
    ///
    /// Usual right after connecting to a printer that reports the mode, since that comes with its
    /// first full report. P1 and A1 printers never report it. On those, `connect_mqtt()` and
    /// `connect_all()` ask with a harmless query, which needs a real clock
    /// ([`with_timer()`](super::PrinterClient::with_timer)). A client that connects lazily, or
    /// gets no answer, learns it from the printer's reply to a command, or from the caller
    /// ([`with_developer_mode_override()`](super::PrinterClient::with_developer_mode_override)).
    /// Don't read it as [`Full`](Self::Full).
    #[default]
    Unknown,
}

impl fmt::Display for ControlAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full => f.write_str("full control: Developer Mode is on"),
            Self::ReadOnly(reason) => write!(f, "read-only: {reason}"),
            Self::Unknown => f.write_str(
                "control access unknown: the printer hasn't shown whether Developer Mode is on",
            ),
        }
    }
}

/// Why a printer is read-only for this client.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadOnlyReason {
    /// Developer Mode is off, so the printer wants commands signed, and this client doesn't sign them.
    SigningKeyRequired,
}

impl fmt::Display for ReadOnlyReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SigningKeyRequired => f.write_str(
                "Developer Mode is off, so the printer refuses most control commands unless they \
                 are signed. Turn on Developer Mode on the printer to control it without signing",
            ),
        }
    }
}

/// What one MQTT connection has shown about whether Developer Mode is on.
///
/// HMS `0500_0500_0001_0007` is not here: a P1S kept it while Developer Mode was on and commands
/// were accepted (`reference/07_diagnostics_hms.md`).
#[derive(Debug, Default)]
struct Evidence {
    /// `fun` bit 29.
    fun: Option<bool>,
    /// The latest reply to a command of ours that showed it, in wire order.
    reply: Option<bool>,
}

/// Works out the [`ControlAccess`] and remembers the last one the consumer was given.
///
/// Evidence is stamped with the connection generation it was seen on, and evidence from any other
/// generation reads as none.
#[derive(Debug, Default)]
pub(crate) struct AccessTracker {
    generation: u32,
    evidence: Evidence,
    told: ControlAccess,
}

impl AccessTracker {
    /// The evidence of connection `generation`, emptied first if it is from another one.
    fn evidence_mut(&mut self, generation: u32) -> &mut Evidence {
        if self.generation != generation {
            self.generation = generation;
            self.evidence = Evidence::default();
        }
        &mut self.evidence
    }

    /// Takes in one report.
    pub(crate) fn note_report(&mut self, generation: u32, report: &TelemetryReport) {
        if let Some(developer_mode) = report.is_developer_mode() {
            self.evidence_mut(generation).fun = Some(developer_mode);
        }
    }

    /// Takes in what a reply to a command of ours showed; call in wire order, since the latest wins.
    pub(crate) fn note_reply(&mut self, generation: u32, developer_mode: bool) {
        self.evidence_mut(generation).reply = Some(developer_mode);
    }

    /// The access on connection `generation`, `developer_mode` being the consumer's own setting.
    pub(crate) fn current(&self, generation: u32, developer_mode: Option<bool>) -> ControlAccess {
        let detected = || {
            if self.generation != generation {
                return None;
            }
            self.evidence.fun.or(self.evidence.reply)
        };
        match developer_mode.or_else(detected) {
            Some(true) => ControlAccess::Full,
            Some(false) => ControlAccess::ReadOnly(ReadOnlyReason::SigningKeyRequired),
            None => ControlAccess::Unknown,
        }
    }

    /// Returns the current access, recording that the consumer has it.
    ///
    /// Call only where nothing can keep the value from being returned: no await after it.
    pub(crate) fn tell(&mut self, generation: u32, developer_mode: Option<bool>) -> ControlAccess {
        self.told = self.current(generation, developer_mode);
        self.told.clone()
    }

    /// [`tell`](Self::tell), but `None` when the consumer already has the current access.
    pub(crate) fn tell_change(
        &mut self,
        generation: u32,
        developer_mode: Option<bool>,
    ) -> Option<ControlAccess> {
        (self.current(generation, developer_mode) != self.told)
            .then(|| self.tell(generation, developer_mode))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "std"))]
    use alloc::string::ToString;

    use super::*;

    const DEVELOPER_MODE_ON: &str = r#"{"print":{"fun":"0"}}"#;
    const DEVELOPER_MODE_OFF: &str = r#"{"print":{"fun":"20000000"}}"#;
    const READ_ONLY: ControlAccess = ControlAccess::ReadOnly(ReadOnlyReason::SigningKeyRequired);

    fn note(tracker: &mut AccessTracker, generation: u32, report: &str) -> ControlAccess {
        tracker.note_report(generation, &serde_json::from_str(report).unwrap());
        tracker.current(generation, None)
    }

    #[test]
    fn test_each_source_gives_its_access() {
        let mut tracker = AccessTracker::default();
        assert_eq!(tracker.current(0, None), ControlAccess::Unknown);
        assert_eq!(
            note(&mut tracker, 0, DEVELOPER_MODE_ON),
            ControlAccess::Full
        );
        assert_eq!(note(&mut tracker, 0, DEVELOPER_MODE_OFF), READ_ONLY);
        // The setting outranks everything reported.
        assert_eq!(tracker.current(0, Some(true)), ControlAccess::Full);

        let mut tracker = AccessTracker::default();
        tracker.note_reply(0, false);
        assert_eq!(tracker.current(0, None), READ_ONLY);
        assert_eq!(tracker.current(0, Some(true)), ControlAccess::Full);
        // The latest reply wins.
        tracker.note_reply(0, true);
        assert_eq!(tracker.current(0, None), ControlAccess::Full);
    }

    #[test]
    fn test_fun_outranks_a_reply_in_either_order() {
        for (fun, access, reply) in [
            (DEVELOPER_MODE_ON, ControlAccess::Full, false),
            (DEVELOPER_MODE_OFF, READ_ONLY, true),
        ] {
            let mut tracker = AccessTracker::default();
            tracker.note_reply(0, reply);
            assert_eq!(note(&mut tracker, 0, fun), access);
            tracker.note_reply(0, reply);
            assert_eq!(tracker.current(0, None), access);
        }
    }

    /// A P1S held this alert while Developer Mode was on and it accepted commands.
    #[test]
    fn test_the_verify_alert_is_not_evidence() {
        let raised = r#"{"print":{"hms":[{"attr":83887360,"code":65543}]}}"#;
        let mut tracker = AccessTracker::default();
        assert_eq!(note(&mut tracker, 0, raised), ControlAccess::Unknown);
        // Nor does it appearing or clearing discard what was known.
        tracker.note_reply(0, false);
        assert_eq!(note(&mut tracker, 0, r#"{"print":{"hms":[]}}"#), READ_ONLY);
        assert_eq!(note(&mut tracker, 0, raised), READ_ONLY);
    }

    #[test]
    fn test_evidence_of_another_connection_never_counts() {
        let mut tracker = AccessTracker::default();
        note(&mut tracker, 1, DEVELOPER_MODE_ON);
        tracker.note_reply(1, true);
        assert_eq!(tracker.current(2, None), ControlAccess::Unknown);
        tracker.note_reply(2, false);
        assert_eq!(tracker.current(2, None), READ_ONLY);
        assert_eq!(tracker.current(3, Some(false)), READ_ONLY);
    }

    #[test]
    fn test_a_change_is_told_once_and_the_initial_unknown_never() {
        let mut tracker = AccessTracker::default();
        assert_eq!(tracker.tell_change(0, None), None);
        note(&mut tracker, 0, DEVELOPER_MODE_OFF);
        assert_eq!(tracker.tell_change(0, None), Some(READ_ONLY));
        assert_eq!(tracker.tell_change(0, None), None);
        assert_eq!(tracker.tell(0, Some(true)), ControlAccess::Full);
        assert_eq!(tracker.tell_change(0, Some(true)), None);
        assert_eq!(tracker.tell_change(0, None), Some(READ_ONLY));
        assert_eq!(tracker.tell_change(1, None), Some(ControlAccess::Unknown));
    }

    #[test]
    fn test_read_only_text_names_signing_and_developer_mode() {
        let text = READ_ONLY.to_string();
        assert!(text.starts_with("read-only: "), "{text}");
        assert!(text.contains("signed"), "{text}");
        assert!(text.contains("Turn on Developer Mode"), "{text}");
    }
}
