//! # Error Types
//!
//! [`enum@Error`] is the single error type returned by all fallible operations in the
//! crate. It covers network failures, TLS handshake issues, protocol violations,
//! authentication rejections, timeouts, and model capability mismatches.
//!
//! One `core::fmt::Display` and one `core::error::Error` impl serve every target: `std`,
//! `alloc`-only and embassy alike.

#[cfg(feature = "std")]
use std::borrow::Cow;

#[cfg(all(not(feature = "std"), feature = "alloc"))]
use alloc::{borrow::Cow, boxed::Box, string::String, vec::Vec};

/// Unified error type for the `bambino` crate.
///
/// This enum wraps all protocol, serialization, and transport-level failures. `Network` and
/// `TimerFailure` return the wrapped I/O error from `source()`, and `UploadIncomplete` its cause.
///
/// It is `#[non_exhaustive]`: a `match` on it needs a wildcard arm, so a new variant isn't a
/// breaking change (#769).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Error {
    /// Encapsulates direct socket-level failures on TCP, UDP, or TLS streams.
    ///
    /// A failed TLS handshake arrives here too. A rejected certificate is
    /// [`SocketError::CertificateInvalid`](crate::io::SocketError::CertificateInvalid), which
    /// says why; any other handshake failure is the `SocketError` kind that fits it best.
    Network(crate::io::SocketError),

    /// Encapsulates platform timer/sleep scheduling failures (e.g. ESP-IDF FreeRTOS timer resource exhaustion).
    TimerFailure(crate::io::TimerError),

    /// Emitted when a printer violates expected protocol states or emits illegal data lines.
    ///
    /// The printer's fault, not the caller's: a misconfigured client is [`Error::NotConfigured`],
    /// a bad argument [`Error::InvalidArgument`], a missing capability [`Error::ModelMismatch`].
    ProtocolViolation(Cow<'static, str>),

    /// A payload failed to serialize (outbound) or deserialize (inbound), with serde's message.
    Serialization(Cow<'static, str>),

    /// The client was not configured for the channel a call needs (no `.with_ftps()`, no camera,
    /// no address on a `from_mqtt()` client).
    ///
    /// A code change fixes this, not a retry or a reconnect.
    NotConfigured(Cow<'static, str>),

    /// The MQTT connection failed a liveness check — see [`Liveness`](crate::mqtt::Liveness).
    ///
    /// Both conditions mean the connection is unusable; reconnect rather than retry.
    Liveness(crate::mqtt::Liveness),

    /// Emitted when the broker refuses the connection with MQTT CONNACK code 4 or 5.
    ///
    /// Both codes mean the printer refused the credentials. Usually the 8-character LAN access
    /// code is wrong or has been rotated (a factory reset regenerates it); on some firmware the
    /// serial used as the username is the part it rejected, so a caller reporting this should
    /// name both rather than only the access code. Confirmed against bambuddy, which maps
    /// CONNACK 4 and 5 to one auth-rejected state on the same reasoning.
    ///
    /// A field report (ha-bambulab issue #1863) also attributes code 5 to a printer that is
    /// powered off or still booting. That is **not** corroborated by either reference client and
    /// is recorded here as reported, not established — do not present it to a user as a known
    /// cause without checking it independently.
    AccessDenied,

    /// Handshake, read, or write negotiations exceeded designated timeouts.
    Timeout,

    /// Upload verification failed — printer reported unexpected file size after transfer.
    DiskWriteFailure,

    /// The printer's FTP server answered a command with a reply code other than the one it needed.
    ///
    /// Carries the server's own code and text, so a `550 No such file` and a `553 Permission
    /// denied` stay distinguishable. The control channel is still in sync after this error (the
    /// reply was read in full), so the client remains usable.
    FtpReply {
        /// The FTP command that was rejected (`"STOR"`, `"MKD"`, ...).
        command: &'static str,
        /// The server's three-digit reply code.
        code: u16,
        /// The server's reply text, after the code.
        text: Cow<'static, str>,
    },

    /// The printer's port-6000 file tunnel answered a request with a failure `result`.
    ///
    /// Carries the printer's code; [`file_tunnel::result_name`](crate::file_tunnel::result_name)
    /// names the ones BambuStudio defines (`10` is `FILE_NO_EXIST`, `17` `STORAGE_UNAVAILABLE`).
    /// The reply was read in full, so the tunnel session is still in sync and usable.
    TunnelReply {
        /// The request that failed (`"LIST_INFO"`, `"FILE_DOWNLOAD"`, ...).
        command: &'static str,
        /// The printer's `result` code.
        result: i64,
    },

    /// Emitted when requesting capabilities (e.g. door sensor checking on an open-frame printer) not present on the active model target.
    ModelMismatch(Cow<'static, str>),

    /// The unacknowledged QoS 1 command queue is full; the command was not sent.
    ///
    /// Distinct from [`Error::Timeout`] on purpose: saturation is not a transient stall, so the
    /// natural retry-on-timeout policy is exactly the wrong response — a caller that keeps
    /// retrying spins against a queue only inbound PUBACKs (or the in-flight entries aging out)
    /// can drain.
    Backpressure,

    /// Emitted when a caller-supplied argument fails client-side validation (e.g. an unknown
    /// axis name) before any command is sent to the printer.
    InvalidArgument(Cow<'static, str>),

    /// The `.3mf` is not a sliced file: it has no `Metadata/slice_info.config`, or that member
    /// lists no sliced plate.
    ///
    /// A project saved with the slicer's Save holds no G-code, so there is nothing to print and no
    /// `printer_model_id` to check. Export it sliced instead (Bambu Studio's "Export plate sliced
    /// file"). Distinct from [`Error::InvalidArgument`] (a bad name or buffer) and from
    /// [`Error::InvalidProjectFile`] (a `slice_info.config` that can't be read).
    NotSliced(Cow<'static, str>),

    /// The `.3mf`'s own bytes are faulty or unsupported, whichever route read them.
    ///
    /// Not a ZIP archive this crate follows (Zip64, multi-disk, an encrypted member, a method
    /// other than stored or deflate), a member that fails to inflate or fails its size or CRC-32,
    /// a file that ends inside its structure, a member over its own read cap (bambino's memory
    /// bound, not a format limit), or markup or JSON the parsers can't read. Retrying the same
    /// file, or giving it a larger buffer, gives the same error. Distinct from
    /// [`Error::InvalidArgument`] (a buffer too small for what was asked: retry with more room),
    /// [`Error::NotSliced`] (a readable project with nothing sliced) and
    /// [`Error::ProtocolViolation`] (the printer misbehaved).
    InvalidProjectFile(Cow<'static, str>),

    /// A job's AMS mapping feeds a filament from a tray that can't print it, and the job asked for the check.
    ///
    /// Returned by [`start_print`](crate::client::PrinterClient::start_print) for a config that
    /// called [`require_matching_materials`](crate::mqtt::PrintJobConfig::require_matching_materials).
    /// Holds only the blocking findings: an unmapped filament, an unreported or empty tray, or a
    /// tray of another material. Nothing was published.
    MappingMismatch(Vec<crate::ams::MappingFinding>),

    /// Emitted when a command is refused because the printer's observed state cannot act on it.
    ///
    /// For example, skipping objects with no job loaded, or extruding while the printer switches
    /// extruders.
    ///
    /// Distinct from [`Error::InvalidArgument`]: the caller's arguments are well-formed, the
    /// machine is simply in the wrong state. Distinct from [`Error::ModelMismatch`], which is a
    /// permanent capability gap rather than a transient one — retrying after the printer reaches
    /// the right state is the correct response to this error, and is not for `ModelMismatch`.
    ///
    /// These gates read `PrinterClient`'s *cached* telemetry, so they are only as fresh as
    /// the last `poll_telemetry()`. A caller that has not polled recently can be refused on a
    /// stale reading; poll and retry rather than treating it as final.
    InvalidState(Cow<'static, str>),

    /// A drying start was refused because the AMS unit reports a reason it won't dry.
    ///
    /// Returned by [`DryingCycle::send`](crate::client::DryingCycle::send); nothing was published.
    /// Holds the reason most worth showing;
    /// [`AmsUnit::dry_block_reasons`](crate::types::telemetry::AmsUnit::dry_block_reasons) has them
    /// all. [`needs_user_action`](crate::types::telemetry::DryBlockReason::needs_user_action) tells
    /// one that clears on its own from one that needs the user. Like [`Error::InvalidState`], it
    /// rests on cached telemetry, so poll before retrying.
    DryingBlocked(crate::types::telemetry::DryBlockReason),

    /// The caller stopped the call through the progress callback it passed.
    ///
    /// Returned by [`read_project_with_progress`](crate::client::PrinterClient::read_project_with_progress)
    /// when its `progress` returns [`ControlFlow::Break`](core::ops::ControlFlow::Break). The
    /// client stays usable; that method's docs say what the stop left behind.
    ///
    /// A sink or [`UploadSource`](crate::upload::UploadSource) of the caller's may return it
    /// too, to stop a download or upload of its own: over the file tunnel it then keeps the
    /// session, which the cancel left working, where another error closes it.
    Cancelled,

    /// An upload failed after the printer accepted it, so a file may remain under `path`.
    ///
    /// Over FTPS the printer accepted it by answering `STOR` with `150`; over the file tunnel, by
    /// answering the init with `CONTINUE` or `FILE_EXIST`. What the printer holds under `path`
    /// afterwards is unknown: nothing, part of the file, or all of it (a final reply that never
    /// came may hide a complete write). bambino never deletes it, as no upstream client does
    /// outside its own cancel (`reference/02_ftps.md` [REF-FTPS-PARTIAL-UPLOAD]); remove it with
    /// [`PrinterClient::delete_file`](crate::client::PrinterClient::delete_file) if wanted. A
    /// failure before the printer accepted the upload is returned unwrapped, and the printer's
    /// storage is unchanged.
    ///
    /// [`upload_cause`](Error::upload_cause) returns `cause` for matching on what went wrong.
    UploadIncomplete {
        /// The name the upload wrote to: the FTPS path (`/<name>`), or the bare name on the tunnel.
        path: String,
        /// Whether an earlier file of the same name may be gone.
        ///
        /// Always `true` over FTPS: the printer's server truncates the target when it answers
        /// `STOR` (vsFTPd behaviour, inferred, not observed on a printer). Over the tunnel `true`
        /// only when the init answered `FILE_EXIST`, meaning a file of that name existed; when
        /// it was replaced is unknown.
        may_have_replaced: bool,
        /// The error that ended the upload.
        cause: Box<Error>,
    },
}

impl Error {
    /// Returns the error that ended an upload: `cause` for an [`Error::UploadIncomplete`], else `self`.
    pub fn upload_cause(&self) -> &Error {
        match self {
            Error::UploadIncomplete { cause, .. } => cause,
            other => other,
        }
    }

    /// Wraps a failure after the printer accepted an upload of `path` in [`Error::UploadIncomplete`].
    pub(crate) fn upload_incomplete(path: &str, may_have_replaced: bool, cause: Error) -> Self {
        Error::UploadIncomplete {
            path: String::from(path),
            may_have_replaced,
            cause: Box::new(cause),
        }
    }
}

impl From<crate::io::SocketError> for Error {
    fn from(e: crate::io::SocketError) -> Self {
        Error::Network(e)
    }
}

impl From<crate::mqtt::Liveness> for Error {
    fn from(l: crate::mqtt::Liveness) -> Self {
        Error::Liveness(l)
    }
}

impl From<crate::io::TimerError> for Error {
    fn from(e: crate::io::TimerError) -> Self {
        Error::TimerFailure(e)
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Network(e) => write!(f, "Network transport failure: {e}"),
            Error::TimerFailure(e) => write!(f, "Timer scheduling failure: {e}"),
            Error::ProtocolViolation(s) => write!(f, "Protocol violation: {s}"),
            Error::Serialization(s) => write!(f, "JSON serialization failure: {s}"),
            Error::NotConfigured(s) => write!(f, "Not configured: {s}"),
            Error::Liveness(l) => write!(f, "MQTT connection not live: {l}"),
            Error::AccessDenied => {
                f.write_str("Authentication credentials rejected (access denied)")
            }
            Error::Timeout => f.write_str("Operational transaction timed out"),
            Error::DiskWriteFailure => {
                f.write_str("File upload verification failed (possible SD card write error)")
            }
            Error::FtpReply {
                command,
                code,
                text,
            } => write!(f, "FTP {command} rejected: {code} {text}"),
            Error::TunnelReply { command, result } => {
                match crate::file_tunnel::result_name(*result) {
                    Some(name) => write!(f, "file tunnel {command} failed: {result} ({name})"),
                    None => write!(f, "file tunnel {command} failed: {result}"),
                }
            }
            Error::ModelMismatch(s) => write!(f, "Model capability mismatch: {s}"),
            Error::Backpressure => {
                f.write_str("Command queue saturated with unacknowledged commands")
            }
            Error::InvalidArgument(s) => write!(f, "Invalid argument: {s}"),
            Error::NotSliced(s) => write!(f, "Not a sliced file: {s}"),
            Error::InvalidProjectFile(s) => write!(f, "Invalid .3mf file: {s}"),
            Error::MappingMismatch(findings) => {
                f.write_str("AMS mapping refused: ")?;
                for (i, finding) in findings.iter().enumerate() {
                    if i > 0 {
                        f.write_str("; ")?;
                    }
                    write!(f, "{finding}")?;
                }
                Ok(())
            }
            Error::InvalidState(s) => write!(f, "Invalid printer state: {s}"),
            Error::DryingBlocked(reason) => write!(f, "The AMS unit won't dry: {reason}"),
            Error::Cancelled => f.write_str("Stopped by the caller"),
            Error::UploadIncomplete {
                path,
                may_have_replaced,
                cause,
            } => {
                write!(f, "Upload to {path} failed after the printer accepted it; ")?;
                if *may_have_replaced {
                    f.write_str("a partial file may remain there and an earlier file of that name may be gone")?;
                } else {
                    f.write_str("a partial file may remain there")?;
                }
                write!(f, ": {cause}")
            }
        }
    }
}

impl core::error::Error for Error {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Error::Network(e) => Some(e),
            Error::TimerFailure(e) => Some(e),
            Error::UploadIncomplete { cause, .. } => Some(cause.as_ref()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::error::Error as _;

    #[test]
    fn test_io_errors_display_and_chain() {
        let err = Error::Network(crate::io::SocketError::TimedOut);
        assert_eq!(err.to_string(), "Network transport failure: timed out");
        assert!(err.source().is_some());

        let err = Error::TimerFailure(crate::io::TimerError::Other(
            "esp_timer failed: 0x101".into(),
        ));
        assert_eq!(
            err.to_string(),
            "Timer scheduling failure: esp_timer failed: 0x101"
        );
        assert!(Error::Timeout.source().is_none());
    }
}
