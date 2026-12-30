#![cfg(feature = "cli")]

//! # Remote Drying Test
//!
//! `control ... ams dry-test` starts a short AMS drying cycle and reports whether the unit really
//! dries, including on a printer that bambino refuses (issue #809, approved by the owner). Some
//! firmware answers `ams_filament_drying` with `success` and ignores it, so the reply is printed
//! but proves nothing: only the unit's own drying state or a running countdown counts.
//!
//! `--override-printer-check` skips the printer-model rule and nothing else. A unit's own reasons
//! not to dry are shown in the prompt and don't stop the test. The other checks are
//! the library's in `DryingCycle::send`, plus stricter ones in [`plan`] that a test wants: the
//! unit must have reported its type, its loaded filament must stand the temperature, and the
//! printer must be idle.
//!
//! Once the command may have gone out, every way on leads through [`stop`], except a cycle that
//! started and was asked to be left running.
//!
//! A status report carries nothing that ties it to the `pushall` that asked for it, so a report
//! read after a command may describe the time before it. What does show the order is the
//! command's own reply: [`read_to_reply`] reads messages as they arrived up to that reply, and
//! only what follows it is evidence. `await_ack` can't do that, because it sets the reports it
//! reads aside for later.

use std::future::Future;
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use bambino::Error;
use bambino::ams::evaluate_spool_presence;
use bambino::client::{
    CommandHandle, CommandOutcome, PrintStatus, PrinterClient, Telemetry, TelemetryEvent,
};
use bambino::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use bambino::types::DryingMaterial;
use bambino::types::telemetry::{
    AmsDryStatus, AmsDrySubStatus, AmsUnit, AmsUnitModel, DryBlockReason,
};

use crate::connection::{
    RESPONSE_TIMEOUT_SECS, is_full_report, poll_events_for, warn_if_read_only,
};
use crate::control::wait_for_full_report;
use crate::error::CliError;

/// The cycle's length, the shortest the wire field can hold.
const DURATION_HOURS: u32 = 1;

/// `AmsTray::state` of a spool that is present but not fed, and of a loaded one.
const SPOOL_STATES: [u32; 2] = [10, 11];

/// `control ... ams dry-test` arguments.
#[derive(clap::Args, Debug)]
pub struct DryTestArgs {
    id: u8,
    /// Drying temperature in °C [default: the lowest the unit takes, 45]
    ///
    /// Only the default is allowed if the unit holds filament whose limit isn't known.
    #[arg(long)]
    temp: Option<u32>,
    /// How long to watch the unit before stopping the cycle, in minutes (2-30)
    #[arg(long, value_name = "N", default_value_t = 5, value_parser = clap::value_parser!(u64).range(2..=30))]
    watch_minutes: u64,
    /// Leave a cycle that started running for its full hour
    #[arg(long)]
    leave_running: bool,
    /// Send the command even if bambino knows this printer as one that ignores it
    #[arg(long)]
    override_printer_check: bool,
}

/// How long each phase lasts; the tests shorten it.
struct Timing {
    watch: Duration,
    /// How often a full status report is asked for while watching.
    ///
    /// Not more often: `reference/03_mqtt_telemetry.md` advises against frequent `pushall`s.
    report_every: Duration,
    /// How long the reply to a command may take.
    reply: Duration,
    /// How long the unit has to report that it stopped.
    stop: Duration,
    /// How long after a first report that the heater is off a second one is asked for.
    settle: Duration,
}

impl Timing {
    fn for_minutes(minutes: u64) -> Self {
        let watch = Duration::from_secs(minutes * 60);
        Self {
            watch,
            // At least one report falls inside the shortest watch.
            report_every: Duration::from_secs(120).min(watch / 2),
            // Longer than the library's 10 s command timeout.
            reply: Duration::from_secs(RESPONSE_TIMEOUT_SECS + 5),
            stop: Duration::from_secs(6 * RESPONSE_TIMEOUT_SECS),
            settle: Duration::from_secs(10),
        }
    }
}

/// The cycle to send, checked against one full status report.
#[derive(Debug, PartialEq)]
struct Plan {
    unit: AmsUnitModel,
    temp: u32,
    /// Sent as the filament type: what is loaded, or PLA when no slot names a type.
    filament: String,
    material: Option<DryingMaterial>,
    /// Whether the printer-model rule refuses, so that the override is needed.
    overridden: bool,
    /// Loaded filaments whose temperature limit isn't known: their type, or the slot of one without.
    unknown: Vec<String>,
}

/// Decides what to send, or why not to.
fn plan(telemetry: Telemetry<'_>, args: &DryTestArgs) -> Result<Plan, CliError> {
    let id = args.id;
    let refuse = |why: String| Err(CliError::InvalidArgs(format!("{why}; nothing was sent")));

    match telemetry.print_status() {
        None | Some(PrintStatus::Unknown) => {
            return refuse("the printer reported no recognized state, so it may be busy".into());
        }
        Some(status) if status.is_busy() => {
            return refuse(format!("the printer is busy ({status:?})"));
        }
        Some(_) => {}
    }

    let overridden = !telemetry.supports_ams_remote_drying();
    if overridden && !args.override_printer_check {
        return refuse(
            "bambino knows this printer as one that answers the drying command and ignores it. To \
             test that, pass --override-printer-check"
                .into(),
        );
    }

    let Some(unit) = telemetry.ams().and_then(|ams| ams.unit(id)) else {
        return refuse(format!("the printer reports no AMS unit {id}"));
    };
    let Some(model) = unit.unit_model() else {
        return refuse(format!("AMS {id} reports no type that bambino knows"));
    };
    if matches!(model, AmsUnitModel::Ams3H | AmsUnitModel::Ams3P) {
        return refuse(format!(
            "AMS {id} is an {model:?}, which dries by zone; this test covers the AMS 2 Pro and \
             AMS-HT"
        ));
    }
    let (Some(true), Some((min, max))) = (unit.supports_drying(), unit.dry_temp_range()) else {
        return refuse(format!("AMS {id} is an {model:?}, which has no heater"));
    };
    if !is_off(unit) {
        return refuse(format!("AMS {id} is already drying or cooling down"));
    }

    let temp = args.temp.unwrap_or(min);
    if temp < min || temp > max {
        return refuse(format!("{temp} °C is outside this unit's {min}-{max} °C"));
    }

    // The loaded filament that stands the least heat decides, and is what the command names.
    let mut limit: Option<(u32, DryingMaterial, &str)> = None;
    let mut unknown = Vec::new();
    let mut unknown_type = None;
    let trays = unit.tray.as_deref().unwrap_or_default();
    if trays.is_empty() {
        unknown.push(String::from(
            "whatever is in the unit (it reported no slots)",
        ));
    }
    let exist_bits = telemetry.ams().and_then(|a| a.tray_exist_bits.as_deref());
    for tray in trays {
        let Some(name) = tray.material() else {
            let slot = tray.slot();
            let exists = exist_bits
                .zip(slot)
                .and_then(|(bits, slot)| evaluate_spool_presence(bits, id, slot));
            let has_preset = tray.tray_info_idx.as_ref().is_some_and(|i| !i.is_empty());
            if exists == Some(true) || has_preset || SPOOL_STATES.contains(&tray.state()) {
                // Counted from 1, as in BambuStudio's drying dialog.
                let slot = slot.map_or_else(|| tray.id.clone(), |s| (u32::from(s) + 1).to_string());
                unknown.push(format!("slot {slot} (no type set)"));
            }
            continue;
        };
        let material = DryingMaterial::from_filament_type(name);
        let known = material.and_then(|m| Some((m.heat_distortion_temp(model)?, m, name)));
        match known {
            None => {
                unknown.push(name.to_string());
                unknown_type = unknown_type.or(Some(name));
            }
            Some(found) if limit.is_none_or(|(lowest, ..)| found.0 < lowest) => {
                limit = Some(found);
            }
            Some(_) => {}
        }
    }
    if !unknown.is_empty() && temp > min {
        return refuse(format!(
            "AMS {id} holds filament whose temperature limit isn't known ({}), so only {min} °C is \
             allowed",
            unknown.join(", ")
        ));
    }
    if let Some((most, _, name)) = limit
        && temp > most
    {
        return refuse(format!(
            "AMS {id} holds {name}, which deforms above {most} °C, and the test would heat it to \
             {temp} °C"
        ));
    }
    let (filament, material) = match (limit, unknown_type) {
        (Some((_, material, name)), _) => (name.to_string(), Some(material)),
        (None, Some(name)) => (name.to_string(), None),
        (None, None) => {
            let pla = DryingMaterial::Pla;
            (pla.wire_name().to_string(), Some(pla))
        }
    };

    Ok(Plan {
        unit: model,
        temp,
        filament,
        material,
        overridden,
        unknown,
    })
}

/// Whether the unit reports no cycle: neither heating nor cooling down, and no countdown.
fn is_off(unit: &AmsUnit) -> bool {
    matches!(unit.dry_status(), None | Some(AmsDryStatus::Off)) && unit.dry_time.unwrap_or(0) == 0
}

/// Whether the unit reports that its heater is off again: [`is_off`], or cooling down.
fn heater_is_off(unit: &AmsUnit) -> bool {
    let cooling = unit.dry_status() == Some(AmsDryStatus::Cooling);
    (cooling && unit.dry_time.unwrap_or(0) == 0) || is_off(unit)
}

/// The question the operator has to answer with `yes`.
fn prompt(telemetry: Telemetry<'_>, plan: &Plan, args: &DryTestArgs) -> String {
    let id = args.id;
    let context = telemetry.quirk_context();
    let mut text = format!(
        "\nPrinter firmware: {}, fun2: {}\n",
        context.firmware.unwrap_or("not reported"),
        context.fun2.unwrap_or("not reported"),
    );
    let blocks = telemetry
        .ams()
        .and_then(|ams| ams.unit(id))
        .and_then(AmsUnit::dry_block_reasons)
        .unwrap_or_default();
    if !blocks.is_empty() {
        text += &format!("The unit reports reasons not to dry: {blocks:?}\n");
    }
    if plan.overridden {
        text += "bambino refuses this command on this printer model. That check is skipped.\n";
    }
    if !plan.unknown.is_empty() {
        text += &format!(
            "Check these yourself, their temperature limit isn't known: {} (slots count from 1)\n",
            plan.unknown.join(", ")
        );
    }
    let end = if args.leave_running {
        format!("It is left running for the full {DURATION_HOURS} hour if it starts.")
    } else {
        format!(
            "It is stopped after {} minutes; if that failed, it would run for {DURATION_HOURS} \
             hour.",
            args.watch_minutes
        )
    };
    text + &format!(
        "\nThis HEATS AMS {id} ({:?}), and the filament in it, to {} °C. {end}\nStay with the \
         printer.\nType 'yes' to start: ",
        plan.unit, plan.temp
    )
}

/// What the unit reports about its drying cycle; the temperature is rounded to whole degrees.
#[derive(Debug, Clone, PartialEq)]
struct Sample {
    status: Option<AmsDryStatus>,
    sub_status: Option<AmsDrySubStatus>,
    dry_time: Option<u32>,
    temp: Option<i32>,
    /// Why the unit says it won't dry.
    blocks: Vec<DryBlockReason>,
}

/// What was seen of the cycle after the command went out.
struct Watch {
    started: Instant,
    last: Option<Sample>,
    /// The most recent `dry_time` above 0.
    countdown: Option<u32>,
    /// The unit reported that it was drying, heating or dehumidifying.
    active: bool,
    /// `dry_time` went down while staying above 0.
    counted_down: bool,
    first_temp: Option<f32>,
    highest_temp: Option<f32>,
}

impl Watch {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            last: None,
            countdown: None,
            active: false,
            counted_down: false,
            first_temp: None,
            highest_temp: None,
        }
    }

    /// Records the unit's cached state, and prints it if it changed.
    fn observe(&mut self, unit: &AmsUnit) {
        let temp = unit.temperature_c();
        let sample = Sample {
            status: unit.dry_status(),
            sub_status: unit.dry_sub_status(),
            dry_time: unit.dry_time,
            temp: temp.map(|t| t.round() as i32),
            blocks: unit.dry_block_reasons().unwrap_or_default(),
        };
        self.active |= sample.status == Some(AmsDryStatus::Drying)
            || matches!(
                sample.sub_status,
                Some(AmsDrySubStatus::Heating | AmsDrySubStatus::Dehumidifying)
            );
        // A countdown that is set and then stands still is not a running cycle
        // (`reference/05_materials_ams.md`, "An Accepted Drying Command Is Not Proof").
        if let Some(minutes) = sample.dry_time.filter(|&m| m > 0) {
            self.counted_down |= self.countdown.is_some_and(|before| minutes < before);
            self.countdown = Some(minutes);
        }
        self.first_temp = self.first_temp.or(temp);
        if temp > self.highest_temp {
            self.highest_temp = temp;
        }
        if self.last.as_ref() != Some(&sample) {
            let text = |value: Option<String>| value.unwrap_or_else(|| "-".into());
            println!(
                "{:>5}s  status {}, sub-status {}, dry_time {} min, {} °C, reasons not to dry {:?}",
                self.started.elapsed().as_secs(),
                text(sample.status.map(|s| format!("{s:?}"))),
                text(sample.sub_status.map(|s| format!("{s:?}"))),
                text(sample.dry_time.map(|m| m.to_string())),
                text(sample.temp.map(|t| t.to_string())),
                sample.blocks,
            );
            self.last = Some(sample);
        }
    }

    fn drying(&self) -> bool {
        self.active || self.counted_down
    }

    /// The result in plain words.
    fn verdict(&self) -> String {
        if self.last.is_none() {
            return "RESULT: unknown. No full status report was read after the reply.".into();
        }
        let temps = match (self.first_temp, self.highest_temp) {
            (Some(first), Some(highest)) => {
                format!("The unit read {first:.1} °C at first and {highest:.1} °C at most.")
            }
            _ => String::from("The unit reported no temperature."),
        };
        let what = match (self.active, self.counted_down) {
            (true, true) => "drying STARTED: the unit reported it, and dry_time counted down",
            (true, false) => "drying STARTED: the unit reported it, but dry_time didn't count down",
            (false, true) => {
                "drying STARTED: dry_time counted down, but the unit reported no drying state"
            }
            (false, false) => {
                "drying did NOT start: no drying state, and dry_time didn't count down"
            }
        };
        format!("RESULT: {what}.\n{temps}")
    }
}

/// How the part between the command and the stop ended.
enum Run {
    /// The library refused before publishing.
    NotSent(Error),
    /// The printer refused the command.
    Refused,
    /// The unit was watched for the whole time.
    Watched,
    Interrupted,
}

/// Reads messages in the order they arrived until the reply to `handle`, and returns its outcome.
///
/// Reports read here came before the reply, so they don't show what the command did.
/// No reply within `window` is an [`Error::Timeout`].
async fn read_to_reply<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    handle: &CommandHandle,
    window: Duration,
) -> Result<CommandOutcome, Error>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let mut outcome = None;
    poll_events_for(client, window, |_, event| match event {
        TelemetryEvent::Command(resolution, _) if resolution.handle == *handle => {
            outcome = Some(resolution.outcome);
            ControlFlow::Break(())
        }
        _ => ControlFlow::Continue(()),
    })
    .await?;
    outcome.ok_or(Error::Timeout)
}

/// Whether the printer replied to the command and didn't refuse it.
fn replied(outcome: &CommandOutcome) -> bool {
    matches!(
        outcome,
        CommandOutcome::Accepted | CommandOutcome::NoVerdict
    )
}

/// Sends the cycle and watches the unit.
async fn send_and_watch<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    id: u8,
    plan: &Plan,
    timing: &Timing,
    watch: &mut Watch,
) -> Result<Run, Error>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let mut cycle = client
        .dry(id)
        .temp(plan.temp)
        .duration_hours(DURATION_HOURS)
        .filament(&plan.filament)
        // The prompt named the unit's reasons; whether the firmware obeys them is worth seeing.
        .block_reasons_unchecked();
    if let Some(material) = plan.material {
        cycle = cycle.material(material, plan.unit);
    }
    if plan.overridden {
        cycle = cycle.printer_model_unchecked();
    }
    let handle = match cycle.send().await {
        Ok(handle) => handle,
        // Both come from the checks, which run before anything is published.
        Err(e @ (Error::ModelMismatch(_) | Error::InvalidArgument(_))) => {
            return Ok(Run::NotSent(e));
        }
        Err(e) => return Err(e),
    };
    println!("Drying command sent. Press Ctrl+C to stop early.");
    let outcome = read_to_reply(client, &handle, timing.reply).await?;
    println!("Reply: {outcome:?} (this doesn't show that the unit dries)");
    if matches!(outcome, CommandOutcome::Refused(_)) {
        return Ok(Run::Refused);
    }

    println!("Watching AMS {id} for {} s...", timing.watch.as_secs());
    let deadline = Instant::now() + timing.watch;
    // The cache can still hold what a report before the reply said, until a full one replaces it.
    client.request_pushall().await?;
    let mut current = false;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        poll_events_for(client, left.min(timing.report_every), |client, event| {
            current |= is_full_report(&event);
            if current && let Some(unit) = client.telemetry().ams().and_then(|ams| ams.unit(id)) {
                watch.observe(unit);
            }
            ControlFlow::Continue(())
        })
        .await?;
        if Instant::now() >= deadline {
            return Ok(Run::Watched);
        }
        client.request_pushall().await?;
    }
}

/// Stops the cycle and waits for the unit to report that its heater is off, trying twice.
async fn stop<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    id: u8,
    timing: &Timing,
) -> Result<(), Error>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    println!("Stopping the cycle on AMS {id}; please wait...");
    match stop_once(client, id, timing).await {
        Ok(()) => Ok(()),
        Err(e) => {
            eprintln!("The stop was not confirmed ({e}); trying again...");
            stop_once(client, id, timing).await
        }
    }
}

/// Sends one stop and waits for two full reports in a row in which the unit's heater is off.
///
/// Only reports after the stop's reply count. The first of them may still have been made up
/// before the stop took effect, so a second one is asked for after [`Timing::settle`].
async fn stop_once<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    id: u8,
    timing: &Timing,
) -> Result<(), Error>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let handle = match client.stop_drying(id).await {
        Ok(handle) => handle,
        // On a session that an interrupted write or a lost connection broke. This one redials.
        Err(_) => client.stop_drying(id).await?,
    };
    let outcome = read_to_reply(client, &handle, timing.reply).await?;
    println!("Reply to the stop: {outcome:?}");
    if !replied(&outcome) {
        return Err(Error::InvalidState(
            format!("the printer did not accept the stop ({outcome:?})").into(),
        ));
    }

    let deadline = Instant::now() + timing.stop;
    let mut last = None;
    let mut seen_off = false;
    loop {
        client.request_pushall().await?;
        let mut off = None;
        let left = deadline.saturating_duration_since(Instant::now());
        poll_events_for(client, left, |client, event| {
            let telemetry = client.telemetry();
            match telemetry.ams().and_then(|ams| ams.unit(id)) {
                Some(unit) if is_full_report(&event) => {
                    last = unit.dry_status();
                    off = Some(heater_is_off(unit));
                    ControlFlow::Break(())
                }
                _ => ControlFlow::Continue(()),
            }
        })
        .await?;
        if off == Some(true) && seen_off {
            println!("AMS {id} reports that it isn't heating (status {last:?}).");
            return Ok(());
        }
        seen_off = off == Some(true);
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::InvalidState(
                format!("AMS {id} did not report that it stopped (last status {last:?})").into(),
            ));
        }
        poll_events_for(client, left.min(timing.settle), |_, _| {
            ControlFlow::Continue(())
        })
        .await?;
    }
}

/// Runs the whole test; `interrupt` ends the watching early, and the cycle is still stopped.
async fn run_dry_test<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    args: &DryTestArgs,
    timing: Timing,
    confirm: impl FnOnce(&str) -> Result<bool, CliError>,
    interrupt: impl Future<Output = ()>,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let id = args.id;
    // Not left to the first command: only this also reads the firmware version.
    warn_if_read_only(&client.connect_mqtt().await?);
    wait_for_full_report(client).await?;
    let planned = plan(client.telemetry(), args)?;
    if !confirm(&prompt(client.telemetry(), &planned, args))? {
        return Ok(());
    }

    // The session may have timed out at the prompt, and a print may have started since.
    client.disconnect_mqtt().await;
    client.connect_mqtt().await?;
    wait_for_full_report(client).await?;
    // A second report may still be unread; read up to a fresh reply so that it counts too.
    let version = client.request_version().await?;
    let outcome = read_to_reply(client, &version, timing.reply).await?;
    if !replied(&outcome) {
        return Err(CliError::Other(format!(
            "the printer did not answer a version request ({outcome:?}); nothing was sent"
        )));
    }
    if plan(client.telemetry(), args)? != planned {
        return Err(CliError::Other(String::from(
            "the AMS changed while the question was open; nothing was sent, run the command again",
        )));
    }

    let mut watch = Watch::new();
    // `biased`, so that the Ctrl+C handler is in place before the command goes out.
    let run = ::tokio::select! {
        biased;
        () = interrupt => Ok(Run::Interrupted),
        run = send_and_watch(client, id, &planned, &timing, &mut watch) => run,
    };
    match &run {
        Ok(Run::NotSent(e)) => return Err(e.clone().into()),
        Ok(Run::Watched) if args.leave_running && watch.drying() => {
            println!("\n{}", watch.verdict());
            println!("The cycle is left running. {}", how_to_stop(id));
            return Ok(());
        }
        Ok(Run::Interrupted) => println!("Interrupted."),
        Ok(Run::Refused | Run::Watched) => {}
        Err(e) => eprintln!("The test failed: {e}"),
    }

    let stopped = stop(client, id, &timing).await;
    println!("\n{}", watch.verdict());
    if let Err(e) = stopped {
        return Err(CliError::Other(format!(
            "the stop could not be confirmed: {e}. The unit may still be HEATING, for up to \
             {DURATION_HOURS} hour. {}",
            how_to_stop(id)
        )));
    }
    match run {
        Err(e) => Err(e.into()),
        Ok(Run::Interrupted) => Err(CliError::Other(
            "interrupted before the watching was over; the cycle was stopped".into(),
        )),
        Ok(Run::Refused) => Err(CliError::Other("the printer refused the command".into())),
        Ok(_) if watch.last.is_none() => Err(CliError::Other(
            "no full status report arrived, so whether drying started is unknown; the cycle was \
             stopped"
                .into(),
        )),
        Ok(_) if !watch.drying() => Err(CliError::Other("drying did not start".into())),
        Ok(_) => Ok(()),
    }
}

/// How to stop the cycle without this command.
fn how_to_stop(id: u8) -> String {
    format!(
        "To stop it by hand, run `bambino-cli control <IP> <SERIAL> ams dry-stop {id}`, or stop \
         drying from the AMS page on the printer's screen, or switch the printer (and the AMS's \
         own power supply, if it has one) off."
    )
}

/// `control ... ams dry-test`: asks first, and stops the cycle on Ctrl+C.
pub(crate) async fn run<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    args: &DryTestArgs,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let timing = Timing::for_minutes(args.watch_minutes);
    let interrupt = async {
        if let Err(e) = ::tokio::signal::ctrl_c().await {
            eprintln!(
                "warning: Ctrl+C can't be caught ({e}). {}",
                how_to_stop(args.id)
            );
            std::future::pending::<()>().await;
        }
    };
    run_dry_test(client, args, timing, crate::prompt::confirm, interrupt).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::client::{SERIAL, spawn_broker, test_identity};
    use crate::common::io::{DummyTlsConnector, QueueFactory};
    use crate::common::mock_mqtt::{build_publish, handle_mqtt_handshake, read_packet};
    use bambino::io::tokio::TokioTimer;
    use bambino::models::PrinterModel;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncWriteExt, DuplexStream};

    /// `info` of an AMS 2 Pro that is off, drying and cooling down.
    const OFF: &str = "3";
    const DRYING: &str = "23";
    const COOLING: &str = "33";

    /// When a held-back report goes out, always ahead of the reply to what triggers it.
    #[derive(Clone, Copy, PartialEq)]
    enum Due {
        /// At the connection's second `get_version`, the last request before the start.
        SecondVersion,
        Start,
    }

    /// How the mock printer behaves, and what it was sent.
    #[derive(Clone)]
    struct Mock {
        /// The AMS unit before the command.
        unit: Value,
        gcode_state: &'static str,
        exist_bits: &'static str,
        /// `(info, dry_time)` reports after a start.
        after_start: Vec<(&'static str, u32)>,
        /// `info` after a stop.
        after_stop: &'static str,
        /// Hang up instead of answering the start.
        drop_on_start: bool,
        /// Hold back the reply to a connection's second `pushall`, with this `info`, until it is due.
        late: Option<(Due, &'static str)>,
        /// The first full report after a stop still says that the unit is off, whatever follows.
        off_once_after_stop: bool,
        /// Every drying command.
        commands: Arc<Mutex<Vec<Value>>>,
    }

    fn mock(after_start: &[(&'static str, u32)]) -> Mock {
        Mock {
            unit: unit(OFF, "PLA"),
            gcode_state: "IDLE",
            exist_bits: "1",
            after_start: after_start.to_vec(),
            after_stop: OFF,
            drop_on_start: false,
            late: None,
            off_once_after_stop: false,
            commands: Arc::default(),
        }
    }

    fn unit(info: &str, filament: &str) -> Value {
        json!({
            "id": "0", "info": info, "dry_time": 0, "temp": "25.0",
            "tray": [{"id": "0", "tray_type": filament, "state": 11}],
        })
    }

    impl Mock {
        /// One connection. The state after a command carries over through `commands`.
        async fn serve(self, mut stream: DuplexStream) {
            handle_mqtt_handshake(&mut stream).await;
            let topic = format!("device/{SERIAL}/report");
            let full = |info: Option<&str>, minutes: u32| {
                let mut unit = self.unit.clone();
                if let Some(info) = info {
                    unit["info"] = info.into();
                    unit["dry_time"] = minutes.into();
                }
                let mut print = json!({
                    "command": "push_status",
                    "gcode_state": self.gcode_state,
                    "ams": {"ams": [unit], "tray_exist_bits": self.exist_bits},
                });
                for i in 0..40 {
                    print[format!("filler_{i}")] = 0.into();
                }
                json!({ "print": print })
            };
            let (mut versions, mut pushalls) = (0, 0);
            let mut held = None;
            let mut off_once = self.off_once_after_stop;
            while let Ok((header, packet)) = read_packet(&mut stream).await {
                if header >> 4 != 3 {
                    continue;
                }
                let topic_len = usize::from(u16::from_be_bytes([packet[0], packet[1]]));
                let sent: Value = serde_json::from_slice(&packet[topic_len + 4..]).expect("JSON");
                let mut due = None;
                let mut replies = if sent["info"]["command"] == "get_version" {
                    versions += 1;
                    if versions == 2 {
                        due = Some(Due::SecondVersion);
                    }
                    vec![json!({"info": {
                        "command": "get_version",
                        "sequence_id": sent["info"]["sequence_id"],
                        "module": [{"name": "ota", "sw_ver": "01.12.00.00", "hw_ver": "", "sn": ""}],
                    }})]
                } else if sent["pushing"]["command"] == "pushall" {
                    pushalls += 1;
                    if pushalls == 2
                        && let Some((_, info)) = self.late
                    {
                        held = Some(full(Some(info), 0));
                        continue;
                    }
                    let last = self.commands.lock().unwrap().last().cloned();
                    vec![match last {
                        None => full(None, 0),
                        Some(c) if c["mode"] == 0 && std::mem::take(&mut off_once) => {
                            full(Some(OFF), 0)
                        }
                        Some(c) if c["mode"] == 0 => full(Some(self.after_stop), 0),
                        Some(_) => match self.after_start.last() {
                            Some(&(info, minutes)) => full(Some(info), minutes),
                            None => full(None, 0),
                        },
                    }]
                } else {
                    let command = sent["print"].clone();
                    assert_eq!(command["command"], "ams_filament_drying", "{sent}");
                    let starts = command["mode"] != 0;
                    self.commands.lock().unwrap().push(command.clone());
                    if starts && self.drop_on_start {
                        return;
                    }
                    let mut replies = vec![json!({"print": {
                        "command": "ams_filament_drying",
                        "sequence_id": command["sequence_id"],
                        "result": "success",
                    }})];
                    if starts {
                        due = Some(Due::Start);
                        let reports = self.after_start.iter();
                        replies.extend(reports.map(|&(info, minutes)| full(Some(info), minutes)));
                    }
                    replies
                };
                if due.is_some()
                    && due == self.late.map(|(due, _)| due)
                    && let Some(report) = held.take()
                {
                    replies.insert(0, report);
                }
                for reply in replies {
                    let reply = build_publish(&topic, 1, &serde_json::to_vec(&reply).unwrap());
                    if stream.write_all(&reply).await.is_err() {
                        return;
                    }
                }
            }
        }

        /// Runs the test on `model`; returns the outcome, the prompt if one was shown, and the `mode` of every drying command.
        async fn run(
            &self,
            model: PrinterModel,
            args: &DryTestArgs,
            answer: bool,
            interrupt: impl Future<Output = ()>,
        ) -> (Result<(), CliError>, Option<String>, Vec<Value>) {
            let factory = QueueFactory::default();
            for _ in 0..3 {
                let mock = self.clone();
                factory.push(spawn_broker(|s| mock.serve(s)).0);
            }
            let mut client = PrinterClient::new(DummyTlsConnector, factory, test_identity(model))
                .with_timer(TokioTimer::new())
                .with_command_timeout(Some(Duration::from_millis(500)));
            let timing = Timing {
                watch: Duration::from_millis(150),
                report_every: Duration::from_millis(100),
                reply: Duration::from_secs(1),
                stop: Duration::from_millis(300),
                settle: Duration::from_millis(20),
            };
            let mut shown = None;
            let confirm = |text: &str| {
                shown = Some(text.to_string());
                Ok(answer)
            };
            let result = run_dry_test(&mut client, args, timing, confirm, interrupt).await;
            let sent = self.commands.lock().unwrap();
            let modes = sent.iter().map(|c| c["mode"].clone()).collect();
            (result, shown, modes)
        }
    }

    fn args() -> DryTestArgs {
        DryTestArgs {
            id: 0,
            temp: None,
            watch_minutes: 5,
            leave_running: false,
            override_printer_check: true,
        }
    }

    fn never() -> std::future::Pending<()> {
        std::future::pending()
    }

    #[tokio::test]
    async fn a_running_cycle_passes_and_is_stopped() {
        for after_start in [
            // The state alone, and the countdown alone (firmware that never fills in the state).
            &[(DRYING, 60)][..],
            &[(OFF, 60), (OFF, 59)][..],
        ] {
            let mock = mock(after_start);
            let (result, prompt, modes) = mock.run(PrinterModel::X1C, &args(), true, never()).await;
            assert!(result.is_ok(), "{after_start:?}: {result:?}");
            assert_eq!(modes, [1, 0]);
            let prompt = prompt.expect("asked");
            for part in ["01.12.00.00", "HEATS AMS 0", "45 °C", "1 hour", "5 minutes"] {
                assert!(prompt.contains(part), "{part} not in: {prompt}");
            }
            let start = mock.commands.lock().unwrap()[0].clone();
            assert_eq!(start["temp"], 45);
            assert_eq!(start["duration"], 1);
            assert_eq!(start["filament"], "PLA");
            assert_eq!(start["close_power_conflict"], false);
        }
    }

    /// The case the test exists for: `success`, and nothing happens. A countdown that is set and
    /// stands still is no better.
    #[tokio::test]
    async fn an_accepted_command_that_starts_nothing_fails_and_is_stopped() {
        for after_start in [&[][..], &[(OFF, 0)][..], &[(OFF, 60), (OFF, 60)][..]] {
            let mock = mock(after_start);
            let (result, _, modes) = mock.run(PrinterModel::X1C, &args(), true, never()).await;
            let error = result.expect_err("not a pass").to_string();
            assert!(error.contains("did not start"), "{after_start:?}: {error}");
            assert_eq!(modes, [1, 0]);
        }
    }

    #[tokio::test]
    async fn nothing_is_sent_on_a_refusal() {
        type Change = fn(&mut Mock, &mut DryTestArgs);
        let changes: [(&str, Change); 12] = [
            ("--override-printer-check", |_, a| {
                a.override_printer_check = false;
            }),
            ("busy", |m, _| m.gcode_state = "RUNNING"),
            ("busy", |m, _| m.gcode_state = "PAUSE"),
            ("may be busy", |m, _| m.gcode_state = "NEW_STATE"),
            ("no AMS unit 1", |_, a| a.id = 1),
            ("no heater", |m, _| m.unit["info"] = "1".into()),
            ("no type", |m, _| {
                m.unit.as_object_mut().unwrap().remove("info");
            }),
            ("already drying", |m, _| m.unit["info"] = DRYING.into()),
            ("already drying", |m, _| m.unit["dry_time"] = 30.into()),
            ("45-65", |_, a| a.temp = Some(44)),
            ("45-65", |m, a| {
                m.unit["tray"] = json!([]);
                a.temp = Some(66);
            }),
            ("holds PLA", |_, a| a.temp = Some(46)),
        ];
        for (why, change) in changes {
            let (mut mock, mut args) = (mock(&[]), args());
            change(&mut mock, &mut args);
            let (result, prompt, modes) = mock.run(PrinterModel::X1C, &args, true, never()).await;
            let error = result.expect_err(why).to_string();
            assert!(error.contains(why), "expected '{why}': {error}");
            assert_eq!(prompt, None, "{why}");
            assert!(modes.is_empty(), "{why}: {modes:?}");
        }
    }

    #[tokio::test]
    async fn nothing_is_sent_without_a_yes() {
        let (result, prompt, modes) = mock(&[])
            .run(PrinterModel::X1C, &args(), false, never())
            .await;
        assert!(result.is_ok() && prompt.is_some());
        assert!(modes.is_empty(), "{modes:?}");
    }

    /// Whichever loaded filament stands the least heat decides, and it is the one named.
    #[tokio::test]
    async fn the_least_heat_resistant_filament_decides() {
        let mut mock = mock(&[(DRYING, 60)]);
        mock.unit["tray"] = json!([
            {"id": "0", "tray_type": "ABS", "state": 11},
            {"id": "1", "tray_type": "PETG", "state": 11},
        ]);
        let mut args = args();
        args.temp = Some(65);
        let (result, prompt, _) = mock.run(PrinterModel::X1C, &args, true, never()).await;
        assert!(result.is_ok(), "{result:?}");
        assert!(!prompt.unwrap().contains("isn't known"));
        let start = mock.commands.lock().unwrap()[0].clone();
        assert_eq!(
            (&start["filament"], &start["temp"]),
            (&json!("PETG"), &json!(65))
        );
    }

    /// A spool without a usable type is named, never sent as a type, and allows only 45 °C.
    #[tokio::test]
    async fn filament_without_a_known_limit_is_named_and_capped() {
        let empty = json!({"id": "0", "tray_type": "", "state": 9});
        let untyped = "slot 3 (no type set)";
        // The tray in the third slot, `tray_exist_bits`, what the prompt names, the type sent.
        for (mut tray, bits, named, sent) in [
            (json!({"tray_type": "", "state": 11}), "0", untyped, "PLA"),
            (json!({"tray_type": "", "state": 10}), "0", untyped, "PLA"),
            (json!({}), "4", untyped, "PLA"),
            (
                json!({"tray_type": "Mystery", "state": 11}),
                "4",
                "Mystery",
                "Mystery",
            ),
        ] {
            let mut mock = mock(&[(DRYING, 60)]);
            tray["id"] = "2".into();
            mock.unit["tray"] = json!([empty, tray]);
            mock.exist_bits = bits;
            let mut args = args();
            args.temp = Some(46);
            let (result, prompt, modes) = mock.run(PrinterModel::X1C, &args, true, never()).await;
            let error = result.expect_err("46 °C").to_string();
            assert!(
                error.contains(named) && error.contains("only 45"),
                "{error}"
            );
            assert!(prompt.is_none() && modes.is_empty());

            args.temp = None;
            let (result, prompt, _) = mock.run(PrinterModel::X1C, &args, true, never()).await;
            assert!(result.is_ok(), "{named}: {result:?}");
            let prompt = prompt.unwrap();
            assert!(
                prompt.contains(&format!("isn't known: {named} (slots")),
                "{prompt}"
            );
            assert_eq!(mock.commands.lock().unwrap()[0]["filament"], sent);
        }
    }

    /// The unit's reasons not to dry are shown, and the start is sent all the same.
    #[tokio::test]
    async fn a_unit_with_reasons_not_to_dry_is_still_tested() {
        let mut mock = mock(&[]);
        mock.unit["dry_sf_reason"] = json!([2]);
        let (result, prompt, modes) = mock.run(PrinterModel::X1C, &args(), true, never()).await;
        assert!(prompt.unwrap().contains("AmsBusy"));
        assert!(result.unwrap_err().to_string().contains("did not start"));
        assert_eq!(modes, [1, 0]);
    }

    /// A printer bambino allows needs no override, and the flag is then not used.
    #[tokio::test]
    async fn an_allowed_printer_needs_no_override() {
        let mut args = args();
        args.override_printer_check = false;
        let (result, prompt, modes) = mock(&[(DRYING, 60)])
            .run(PrinterModel::X1E, &args, true, never())
            .await;
        assert!(result.is_ok(), "{result:?}");
        assert!(!prompt.unwrap().contains("skipped"));
        assert_eq!(modes, [1, 0]);
    }

    #[tokio::test]
    async fn leave_running_leaves_only_a_cycle_that_started() {
        let mut args = args();
        args.leave_running = true;
        let started = mock(&[(DRYING, 60)]);
        let (result, _, modes) = started.run(PrinterModel::X1C, &args, true, never()).await;
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(modes, [1]);
        let (result, _, modes) = mock(&[]).run(PrinterModel::X1C, &args, true, never()).await;
        assert!(result.is_err());
        assert_eq!(modes, [1, 0]);
    }

    /// An interrupt and a lost connection both still send the stop, `--leave-running` or not.
    #[tokio::test]
    async fn an_interrupt_or_an_error_still_stops_the_cycle() {
        let mut args = args();
        args.leave_running = true;
        let interrupt = tokio::time::sleep(Duration::from_millis(50));
        let running = mock(&[(DRYING, 60)]);
        let (result, _, modes) = running.run(PrinterModel::X1C, &args, true, interrupt).await;
        assert!(result.unwrap_err().to_string().contains("interrupted"));
        assert_eq!(modes, [1, 0]);

        let mut broken = mock(&[(DRYING, 60)]);
        broken.drop_on_start = true;
        let (result, _, modes) = broken.run(PrinterModel::X1C, &args, true, never()).await;
        assert!(result.is_err());
        assert_eq!(modes, [1, 0]);
    }

    #[tokio::test]
    async fn a_stop_is_confirmed_by_the_unit() {
        for (after_stop, confirmed) in [(COOLING, true), (DRYING, false)] {
            let mut mock = mock(&[(DRYING, 60)]);
            mock.after_stop = after_stop;
            let (result, _, modes) = mock.run(PrinterModel::X1C, &args(), true, never()).await;
            assert_eq!(result.is_ok(), confirmed, "{after_stop}: {result:?}");
            if let Err(e) = result {
                assert_eq!(modes, [1, 0, 0], "an unconfirmed stop is sent again");
                assert!(e.to_string().contains("ams dry-stop 0"), "{e}");
            } else {
                assert_eq!(modes, [1, 0]);
            }
        }
    }

    /// No report from before the stop took effect confirms it, whichever way it arrives.
    #[tokio::test]
    async fn an_old_report_does_not_confirm_the_stop() {
        // Asked for before the start, and still unread when Ctrl+C comes right after it.
        let mut unread = mock(&[(DRYING, 60)]);
        unread.late = Some((Due::Start, OFF));
        // Asked for by the redial inside the stop, ahead of the stop command.
        let mut redialed = mock(&[(OFF, 0)]);
        redialed.drop_on_start = true;
        // Sent after the stop's reply, before the unit's state caught up.
        let mut lagging = mock(&[(DRYING, 60)]);
        lagging.off_once_after_stop = true;

        for (case, mut mock) in [
            ("unread", unread),
            ("redialed", redialed),
            ("lagging", lagging),
        ] {
            mock.after_stop = DRYING;
            let commands = mock.commands.clone();
            let after_the_start = async {
                if case == "redialed" {
                    never().await;
                }
                while commands.lock().unwrap().is_empty() {
                    ::tokio::task::yield_now().await;
                }
            };
            let (result, _, modes) = mock
                .run(PrinterModel::X1C, &args(), true, after_the_start)
                .await;
            let error = result.expect_err(case).to_string();
            assert!(error.contains("could not be confirmed"), "{case}: {error}");
            assert_eq!(modes, [1, 0, 0], "{case}");
        }
    }

    /// The last report before the start decides whether the unit is idle, and one from before the
    /// start's reply doesn't show that the start worked.
    #[tokio::test]
    async fn an_old_report_does_not_count_for_the_start() {
        let mut busy = mock(&[(DRYING, 60)]);
        busy.late = Some((Due::SecondVersion, DRYING));
        let (result, _, modes) = busy.run(PrinterModel::X1C, &args(), true, never()).await;
        let error = result.unwrap_err().to_string();
        assert!(error.contains("already drying"), "{error}");
        assert!(modes.is_empty(), "{modes:?}");

        let mut ignored = mock(&[]);
        ignored.late = Some((Due::Start, DRYING));
        let (result, _, modes) = ignored.run(PrinterModel::X1C, &args(), true, never()).await;
        let error = result.unwrap_err().to_string();
        assert!(error.contains("did not start"), "{error}");
        assert_eq!(modes, [1, 0]);
    }

    #[test]
    fn a_report_is_asked_for_within_every_allowed_watch() {
        for minutes in 2..=30 {
            let timing = Timing::for_minutes(minutes);
            assert!(timing.report_every < timing.watch, "{minutes}");
        }
    }
}
