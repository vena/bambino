#![cfg(feature = "cli")]

mod dashboard;

use std::io::{self, Write};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bambino::Error;
use bambino::client::{ControlAccess, KEEPALIVE_TICK_SECS, TelemetryEvent};
use bambino::io::SocketError;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::terminal;
use tokio::sync::mpsc;
use tokio::time::interval;

use crate::connection::{Printer, RESPONSE_TIMEOUT_SECS, Target, poll_raw_for};
use crate::error::CliError;
use crate::redact::redact_secrets;

/// Prints incoming pushes as compact NDJSON, one line each, until interrupted or the
/// connection fails.
///
/// `print_only` gates *which messages* are emitted, never which keys survive: every emitted
/// line is the complete payload, re-serialized from a generic `Value` rather than from a typed
/// struct, so fields bambino does not model at all still reach the capture.
///
/// - `true` — only `print`-bearing pushes. `dump --follow`'s long-standing contract.
/// - `false` — every message on the report topic. The topic also carries `info` (get_version
///   responses), `system`, and `mc_print` roots, which `TelemetryReport` does not model at all
///   (`types/telemetry/mod.rs` declares `print` only). A diagnostic capture chasing an unknown
///   progress indicator must not pre-filter those away — the field being looked for may well be
///   under a root nobody has declared yet (see issue #227).
///
/// Each line goes through [`redact_secrets`] unless `show_serials` is set: `info` replies carry
/// module serials, and this output is meant to be attached to bug reports.
///
/// Never returns `Ok` — the caller ends the capture with Ctrl+C, so the only exit is the `?`
/// on a poll/ping error.
pub(crate) async fn follow_pushes(
    printer: &mut Printer,
    print_only: bool,
    show_serials: bool,
) -> Result<(), CliError> {
    let mut keepalive = keepalive_interval().await;

    loop {
        tokio::select! {
            res = printer.poll_raw() => {
                let msg = res?;
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&msg.payload)
                    && (!print_only || v.get("print").is_some())
                {
                    let v = if show_serials { v } else { redact_secrets(v) };
                    println!("{}", serde_json::to_string(&v).unwrap_or_default());
                }
            }
            _ = keepalive.tick() => printer.keepalive_tick().await?,
        }
    }
}

/// Connects, sends `pushall`, and either dumps the first response carrying `print.gcode_state`
/// as pretty JSON (default) or, with `follow`, keeps printing every subsequent `print`-bearing
/// push as one compact NDJSON line until interrupted (Ctrl+C) — for capturing a sequence of
/// incremental pushes (e.g. across a tray-load event) rather than a single snapshot.
///
/// Output is redacted with [`redact_secrets`] unless `show_serials` is set. A one-shot dump that
/// sees no pushall response within `RESPONSE_TIMEOUT_SECS` returns an error, so the process exits
/// non-zero rather than handing a script empty output as success.
pub async fn dump(target: &Target, follow: bool, show_serials: bool) -> Result<(), CliError> {
    eprintln!(
        "Connecting to {} port {} for raw telemetry dump...",
        target.ip,
        bambino::mqtt::MQTTS_PORT
    );

    let mut printer = target.printer()?;
    printer.request_pushall().await?;

    if follow {
        eprintln!("Following telemetry pushes as NDJSON — Ctrl+C to stop.");
        return follow_pushes(&mut printer, true, show_serials).await;
    }

    let found = poll_raw_for(
        &mut printer,
        Duration::from_secs(RESPONSE_TIMEOUT_SECS),
        |msg| match serde_json::from_slice::<serde_json::Value>(&msg.payload) {
            Ok(v) if v.get("print").and_then(|p| p.get("gcode_state")).is_some() => {
                let v = if show_serials { v } else { redact_secrets(v) };
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
                ControlFlow::Break(())
            }
            _ => ControlFlow::Continue(()),
        },
    )
    .await?;
    if found {
        Ok(())
    } else {
        Err(CliError::Network(format!(
            "timed out after {RESPONSE_TIMEOUT_SECS}s waiting for a pushall response"
        )))
    }
}

/// RAII guard that restores terminal state on drop.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        // Construct the guard immediately after raw mode is enabled, before the
        // fallible alt-screen/cursor-hide write below — if that write or flush fails and `?`
        // returns early, `guard` (already bound) still gets dropped as this function returns,
        // so `Drop` still restores the terminal. Returning `Ok(Self)` only at the end (the
        // previous shape) meant a write failure left raw mode enabled with no guard ever
        // constructed to undo it.
        let guard = Self;
        let mut stdout = io::stdout();
        write!(stdout, "\x1B[?1049h\x1B[?25l")?;
        stdout.flush()?;
        Ok(guard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = write!(stdout, "\x1B[?25h\x1B[?1049l");
        let _ = stdout.flush();
        let _ = terminal::disable_raw_mode();
    }
}

/// Sets the key-reader thread's shutdown flag on drop.
///
/// A drop guard rather than a store after the loop, so a panic or early return in the dashboard
/// loop still stops the thread: a tokio runtime waits for running blocking tasks on shutdown,
/// so a thread left polling would keep the process alive after the terminal was restored.
struct ShutdownOnDrop(Arc<AtomicBool>);

impl Drop for ShutdownOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Interval driving [`Printer::keepalive_tick`], with its immediate first tick consumed.
///
/// Both MQTT loops race telemetry against this in `select!`, which cancels the poll each tick,
/// so the zombie check here is what catches a silently dropped link
/// (`.claude/rules/wire-read-deadline.md`) and must stay in the loop.
pub(crate) async fn keepalive_interval() -> tokio::time::Interval {
    let mut keepalive = interval(Duration::from_secs(u64::from(KEEPALIVE_TICK_SECS)));
    keepalive.tick().await;
    keepalive
}

/// Establishes the secure MQTTS session, sends `pushall`, and runs the dashboard loop.
pub async fn run(target: &Target) -> Result<(), CliError> {
    eprintln!(
        "Connecting to secure MQTT broker at {} port {}...",
        target.ip,
        bambino::mqtt::MQTTS_PORT
    );

    let mut printer = target.printer()?;
    printer.request_pushall().await?;

    let mut keepalive = keepalive_interval().await;

    let _guard = TerminalGuard::enter()?;

    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_flag = shutdown.clone();
    let _shutdown = ShutdownOnDrop(shutdown);
    let (key_tx, mut key_rx) = mpsc::channel::<KeyEvent>(4);
    tokio::task::spawn_blocking(move || {
        while !shutdown_flag.load(Ordering::Relaxed) {
            if event::poll(Duration::from_millis(50)).unwrap_or(false)
                && let Ok(Event::Key(key)) = event::read()
                && key_tx.blocking_send(key).is_err()
            {
                break;
            }
        }
    });

    // Most recent non-fatal diagnostic, shown in the dashboard footer. These used to be
    // `log::warn!` calls, which reach stderr on the same raw-mode tty the dashboard is
    // drawing to and corrupt it; the CLI's logger is silenced for this subcommand
    // (see main.rs), so the footer is now the only place they surface.
    // Cleared only once a frame has drawn it, and drawn immediately when set (see `redraw`):
    // the dashboard otherwise redraws only on telemetry, so a stall warning would surface only
    // after the stall ended, and a push that draws nothing would clear it unseen.
    let mut warning: Option<String> = None;
    // Stays in the footer while it holds, unlike `warning`.
    let mut read_only: Option<String> = None;
    let redraw = |printer: &Printer, read_only: Option<&str>, warning: Option<&str>| {
        dashboard::draw_dashboard(printer, read_only, warning);
    };

    // On a silently dropped connection, `poll_telemetry()` first fails with `TimedOut` after 30 s
    // of waiting, polls this select cancelled included, which only warns; `tick_zombie_check`'s
    // 60s `secs_since_last_message` counter then ends the loop
    // (`.claude/rules/wire-read-deadline.md`).
    let result = loop {
        tokio::select! {
            telemetry_res = printer.poll_telemetry() => {
                match telemetry_res {
                    Ok(TelemetryEvent::ControlAccess(access)) => {
                        read_only = matches!(access, ControlAccess::ReadOnly(_))
                            .then(|| format!("The printer is {access}."));
                        redraw(&printer, read_only.as_deref(), warning.as_deref());
                        warning = None;
                    }
                    Ok(event) => {
                        // Only a telemetry report changes what is drawn; the dashboard reads the
                        // client cache, which `poll_telemetry()` has already updated.
                        if event.report().is_some() {
                            redraw(&printer, read_only.as_deref(), warning.as_deref());
                            warning = None;
                        }
                    }
                    // A `TimedOut` from `poll_wire`'s silence limit means the wire went
                    // quiet, not that the session is gone — that limit exists precisely so
                    // a caller can retry, and `FrameReadState` resumes a partial frame rather
                    // than discarding it. Tearing the monitor down here throws away a
                    // recoverable connection. A genuinely dead one is still caught, by
                    // `tick_zombie_check`'s 60s `secs_since_last_message` counter below, so
                    // retrying does not loop forever against a corpse.
                    Err(Error::Network(SocketError::TimedOut)) => {
                        warning = Some(
                            "Connection stalled (no telemetry within the read deadline) — retrying"
                                .to_string(),
                        );
                        redraw(&printer, read_only.as_deref(), warning.as_deref());
                    }
                    Err(e) => break Err(e),
                }
            }

            // Fatal either way: a failed ping write poisons the client, and a zombie is dead.
            // The error surfaces as a `CliError` once the terminal guard restores the screen.
            _ = keepalive.tick() => {
                if let Err(e) = printer.keepalive_tick().await {
                    break Err(e);
                }
            }

            Some(key) = key_rx.recv() => {
                if should_quit(&key) {
                    break Ok(());
                }
            }
        }
    };

    result.map_err(CliError::from)
}

fn should_quit(key: &KeyEvent) -> bool {
    match key.code {
        // crossterm reports an uppercase letter with `SHIFT` set.
        KeyCode::Char('q' | 'Q' | 'x' | 'X') => !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT),
        KeyCode::Char('c') if key.modifiers == KeyModifiers::CONTROL => true,
        KeyCode::Esc => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q_and_x_quit_in_either_case() {
        for (code, modifiers, quits) in [
            ('q', KeyModifiers::NONE, true),
            ('x', KeyModifiers::NONE, true),
            ('Q', KeyModifiers::SHIFT, true),
            ('X', KeyModifiers::SHIFT, true),
            ('q', KeyModifiers::CONTROL, false),
            ('x', KeyModifiers::ALT, false),
            ('c', KeyModifiers::CONTROL, true),
            ('c', KeyModifiers::NONE, false),
        ] {
            let key = KeyEvent::new(KeyCode::Char(code), modifiers);
            assert_eq!(should_quit(&key), quits, "{key:?}");
        }
    }
}
