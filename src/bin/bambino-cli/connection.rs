#![cfg(feature = "cli")]

use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use bambino::client::dummy::{DummyFactory, DummyRawIo, DummyTls};
use bambino::client::{ControlAccess, PrinterClient, TelemetryEvent};
use bambino::identity::PrinterIdentity;
use bambino::mqtt::MqttMessage;

use bambino::io::tokio::{TokioRawStreamFactory, TokioTimer, TokioTlsConnector};
use bambino::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector, TlsVersions, TokioIo};

use crate::error::CliError;
use crate::trust::build_cli_tls_connector;

const CONNECT_TIMEOUT_SECS: u64 = 5;

/// How long a subcommand waits for the printer to answer a request it expects a reply to (a
/// `pushall` snapshot, a `get_version`) before reporting a timeout.
pub(crate) const RESPONSE_TIMEOUT_SECS: u64 = 10;

/// Bounds one connect-phase await (TCP dial or TLS handshake) by `CONNECT_TIMEOUT_SECS`.
///
/// For the diagnostics that dial outside `PrinterClient` and so don't get its connect timeout:
/// a port that accepts TCP but never answers TLS would otherwise hang them indefinitely.
pub(crate) async fn with_connect_timeout<T>(
    what: &str,
    fut: impl Future<Output = Result<T, CliError>>,
) -> Result<T, CliError> {
    ::tokio::time::timeout(std::time::Duration::from_secs(CONNECT_TIMEOUT_SECS), fut)
        .await
        .map_err(|_| CliError::Network(format!("{what} timed out after {CONNECT_TIMEOUT_SECS}s")))?
}

/// TLS stream `dial_and_handshake` returns.
pub(crate) type TlsStream =
    <TokioTlsConnector as TlsConnector<TokioIo<::tokio::net::TcpStream>>>::Stream;

/// Dials `ip:port` and completes a TLS handshake through `connector`, sending `serial` as the SNI.
///
/// Goes through the library's own `TokioRawStreamFactory` and `TokioTlsConnector`, so a
/// diagnostic exercises the same dial path `PrinterClient` uses. The connector is returned
/// alongside the stream for `peer_chain_der`.
pub(crate) async fn dial_and_handshake(
    ip: &str,
    serial: &str,
    port: u16,
    connector: TokioTlsConnector,
) -> Result<(TokioTlsConnector, TlsStream), CliError> {
    let raw_stream = with_connect_timeout(&format!("TCP connect to {ip} port {port}"), async {
        TokioRawStreamFactory.dial(ip, port).await.map_err(|e| {
            CliError::Network(format!(
                "TCP connect to {ip} port {port} failed: {}",
                bambino::Error::from(e)
            ))
        })
    })
    .await?;

    let stream = with_connect_timeout(&format!("TLS handshake with {ip} port {port}"), async {
        connector.connect(serial, raw_stream).await.map_err(|e| {
            CliError::Network(format!(
                "TLS handshake with {ip} port {port} (SNI={serial}) failed: {}",
                bambino::Error::from(e)
            ))
        })
    })
    .await?;

    Ok((connector, stream))
}

/// Environment variable consulted as a fallback source for the access code when the positional `access_code` CLI argument is omitted or empty.
/// Lets scripted/CI usage avoid putting the access code in shell history; the positional arg still
/// takes precedence when non-empty.
const ACCESS_CODE_ENV_VAR: &str = "BAMBINO_ACCESS_CODE";

/// Resolves the access code to actually use: the positional CLI argument if non-empty, otherwise the `BAMBINO_ACCESS_CODE` environment variable (empty string if unset), letting `validate_params`'s existing empty-check produce a consistent error either way.
fn resolve_access_code(access_code: &str) -> String {
    if access_code.is_empty() {
        std::env::var(ACCESS_CODE_ENV_VAR).unwrap_or_default()
    } else {
        access_code.to_owned()
    }
}

/// Printer address and credentials, flattened into every printer-facing subcommand.
///
/// No `Debug` derive: it would print the access code.
#[derive(clap::Args)]
pub struct Target {
    pub ip: String,
    pub serial: String,
    /// Falls back to the BAMBINO_ACCESS_CODE env var if omitted or empty
    #[arg(default_value = "")]
    access_code: String,
}

impl Target {
    /// Validates the target and builds a not-yet-connected printer client for it.
    pub(crate) fn printer(&self) -> Result<Printer, CliError> {
        create_printer(
            &self.ip,
            &self.serial,
            &resolve_access_code(&self.access_code),
        )
    }

    /// [`printer`](Self::printer) with a TLS connector the caller built.
    pub(crate) fn printer_with_tls<Tls>(&self, tls: Tls) -> Result<PrinterWith<Tls>, CliError>
    where
        Tls: TlsConnector<TokioIo<::tokio::net::TcpStream>>,
    {
        create_printer_with(
            &self.ip,
            &self.serial,
            &resolve_access_code(&self.access_code),
            tls,
        )
    }

    /// Builds a printer client and connects its MQTT channel, reporting progress on stderr.
    pub(crate) async fn connect_mqtt(&self) -> Result<Printer, CliError> {
        eprintln!(
            "Connecting to {} port {}...",
            self.ip,
            bambino::mqtt::MQTTS_PORT
        );
        let mut client = self.printer()?;
        let access = client.connect_mqtt().await?;
        eprintln!("Connected.");
        warn_if_read_only(&access);
        Ok(client)
    }
}

/// Says on stderr that the printer refuses commands, and why; prints nothing for any other access.
pub(crate) fn warn_if_read_only(access: &ControlAccess) {
    if matches!(access, ControlAccess::ReadOnly(_)) {
        eprintln!("Warning: the printer is {access}.");
    }
}

/// Runs [`warn_if_read_only`] on an access change the client still holds, after a wait that kept its events.
///
/// `poll_telemetry()` returns a held change on its first poll, before it reads, so no time is
/// given beyond that. With none held, the poll may read a message, which the cache then has.
pub(crate) async fn warn_of_held_access<Raw, Tls, Factory, Timer, FtpsRaw, FtpsTls, FtpsFactory>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer, FtpsRaw, FtpsTls, FtpsFactory>,
) where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
    FtpsRaw: AsyncIo,
    FtpsTls: TlsConnector<FtpsRaw>,
    FtpsFactory: RawStreamFactory<FtpsRaw>,
{
    if let Ok(Ok(TelemetryEvent::ControlAccess(access))) =
        ::tokio::time::timeout(Duration::ZERO, client.poll_telemetry()).await
    {
        warn_if_read_only(&access);
    }
}

/// A `print` object with more keys than this is a full status report.
///
/// Mirrors the library's `FULL_REPORT_MIN_KEYS` (`src/types/telemetry/mod.rs`), which is
/// `pub(crate)` and so unreachable from this binary. Keep the two equal.
pub(crate) const FULL_REPORT_MIN_KEYS: usize = 30;

/// Whether `event` came from a full status report rather than one with only what changed.
pub(crate) fn is_full_report(event: &TelemetryEvent) -> bool {
    event
        .raw()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw.payload).ok())
        .and_then(|json| json.get("print")?.as_object().map(|print| print.len()))
        .is_some_and(|keys| keys > FULL_REPORT_MIN_KEYS)
}

pub type Printer = PrinterWith<TokioTlsConnector>;

/// The CLI's client over TCP, with `Tls` for its MQTT channel and no other channel configured.
pub type PrinterWith<Tls> = PrinterClient<
    TokioIo<::tokio::net::TcpStream>,
    Tls,
    TokioRawStreamFactory,
    TokioTimer,
    DummyRawIo,
    DummyTls,
    DummyFactory,
>;

/// Feeds every telemetry event to `on_event` until it returns `Break`, `window` elapses, or a poll fails; returns whether `on_event` broke.
///
/// Goes through `poll_telemetry()`, so the cache warms as events arrive and `on_event` sees it
/// already updated. `window` is a hard wall-clock bound. Unlike
/// `PrinterClient::poll_telemetry_until`, which drops the events it reads, this hands each one
/// to `on_event`, which the probes need to record them. A changed control access isn't handed on:
/// it is reported here, through [`warn_if_read_only`].
pub(crate) async fn poll_events_for<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    window: Duration,
    mut on_event: impl FnMut(
        &PrinterClient<Raw, Tls, Factory, Timer>,
        TelemetryEvent,
    ) -> ControlFlow<()>,
) -> Result<bool, bambino::Error>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let deadline = Instant::now() + window;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let Ok(event) = ::tokio::time::timeout(remaining, client.poll_telemetry()).await else {
            return Ok(false);
        };
        let event = event?;
        if let TelemetryEvent::ControlAccess(access) = &event {
            warn_if_read_only(access);
            continue;
        }
        if on_event(client, event).is_break() {
            return Ok(true);
        }
    }
}

/// [`poll_events_for`] over undecoded messages (`poll_raw()`), for callers that need payloads typed telemetry can't represent.
pub(crate) async fn poll_raw_for(
    client: &mut Printer,
    window: Duration,
    mut on_message: impl FnMut(MqttMessage) -> ControlFlow<()>,
) -> Result<bool, bambino::Error> {
    let deadline = Instant::now() + window;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let Ok(message) = ::tokio::time::timeout(remaining, client.poll_raw()).await else {
            return Ok(false);
        };
        if on_message(message?).is_break() {
            return Ok(true);
        }
    }
}

/// Seconds since the Unix epoch, for report timestamps.
pub(crate) fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Writes `report` to `path` as pretty-printed JSON and says where on stderr.
pub(crate) fn write_report(path: &str, report: &impl serde::Serialize) -> Result<(), CliError> {
    let json = serde_json::to_string_pretty(report)
        .map_err(|e| CliError::Other(format!("failed to serialize report: {e}")))?;
    std::fs::write(path, json.as_bytes())?;
    eprintln!("\nReport written to {path}");
    Ok(())
}

pub fn create_printer(ip: &str, serial: &str, access_code: &str) -> Result<Printer, CliError> {
    let tls = build_cli_tls_connector(TlsVersions::Default)?;
    create_printer_with(ip, serial, access_code, tls)
}

fn create_printer_with<Tls>(
    ip: &str,
    serial: &str,
    access_code: &str,
    tls: Tls,
) -> Result<PrinterWith<Tls>, CliError>
where
    Tls: TlsConnector<TokioIo<::tokio::net::TcpStream>>,
{
    validate_params(ip, serial, access_code)?;

    Ok(PrinterClient::new(
        tls,
        TokioRawStreamFactory,
        PrinterIdentity::new(ip, serial, access_code),
    )
    .with_timer(TokioTimer::new())
    .with_connect_timeout(Some(std::time::Duration::from_secs(CONNECT_TIMEOUT_SECS))))
}

pub(crate) fn validate_params(ip: &str, serial: &str, access_code: &str) -> Result<(), CliError> {
    validate_ip_serial(ip, serial)?;
    bambino::identity::validate_access_code(access_code)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))
}

/// Validates just the `ip`/`serial` pair, for subcommands that take no access code at all
/// (e.g. `verify-tls`, `inspect-cert`) — they must still reject malformed IPs/serials with
/// `InvalidArgs` before anything reaches the network/TLS layer.
///
/// The IP-literal requirement is the CLI's own: the library also accepts a hostname.
pub(crate) fn validate_ip_serial(ip: &str, serial: &str) -> Result<(), CliError> {
    if ip.parse::<std::net::IpAddr>().is_err() {
        return Err(CliError::InvalidArgs(format!("Invalid IP address: '{ip}'")));
    }
    bambino::identity::validate_serial(serial).map_err(|e| CliError::InvalidArgs(e.to_string()))
}
