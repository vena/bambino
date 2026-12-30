#![cfg(feature = "cli")]

//! # Motion, Thermal, and Peripheral Control Subcommand
//!
//! Handles dispatching manual commands to the printer motion controller
//! and querying hardware modules from the expansion bus [REF-MOTO-GCODE].
//!
//! Incorporates detailed diagnostic telemetry printing if `--verbose` is enabled
//! to isolate connection, handshake, and packet serialization issues.

use std::time::Duration;

use bambino::Error;
use bambino::ams::is_ams_ht_id;
use bambino::client::{
    AirductMode, Axis, CalibrationOption, FanTarget, LedNode, PrintSpeed, PrinterClient, Telemetry,
};
use bambino::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use bambino::types::DryingMaterial;
use bambino::types::telemetry::AmsUnitModel;
use clap::{Subcommand, ValueEnum};

use crate::error::CliError;

use crate::connection::{RESPONSE_TIMEOUT_SECS, Target, warn_if_read_only, warn_of_held_access};

#[derive(Clone, ValueEnum, Debug)]
pub enum TempTargetArg {
    Nozzle,
    Bed,
    Chamber,
}

#[derive(Clone, ValueEnum, Debug)]
pub enum LedStateArg {
    On,
    Off,
}

#[derive(Clone, ValueEnum, Debug)]
pub enum CalibrationArg {
    BedLeveling,
    Vibration,
    MotorNoise,
    NozzleHeight,
    HeatbedThermal,
}

#[derive(Subcommand, Debug)]
pub enum AmsAction {
    /// Start AMS drying cycle (duration is in hours, not minutes)
    ///
    /// Give `--material` to use Bambu's own published parameters for that filament, or set
    /// `--temp` and `--duration-hours` yourself. Explicit flags override the material.
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] ams dry <ID> --material <NAME> | --temp <C> --duration-hours <H>"
    )]
    Dry(DryArgs),
    /// Stop AMS drying cycle
    DryStop { id: u8 },
    // The test run for issue #809.
    /// Start a short drying cycle, report whether the unit really dries, then stop it
    ///
    /// HEATS the AMS unit and the filament in it. It asks first, and stops the cycle when the
    /// watching is over, on an error and on Ctrl+C. The printer must be idle. It refuses a
    /// temperature above what the loaded filament stands. A printer that bambino refuses drying
    /// on (X1C, P1, A1) also needs --override-printer-check; every other check stays. It fails
    /// if drying doesn't start, whatever the printer replied.
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] ams dry-test <ID> [--temp <C>] [--watch-minutes <N>] [--leave-running] [--override-printer-check]"
    )]
    DryTest(crate::dry_test::DryTestArgs),
}

#[derive(Subcommand, Debug)]
pub enum ControlAction {
    /// Home all structural motion axes safely
    #[command(override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] home")]
    Home,
    /// Execute relative motion (e.g., move z -10 900); FEEDRATE in mm/min, omitted = the model's jog speed
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] move <AXIS> <DISTANCE> [FEEDRATE]"
    )]
    Move {
        axis: Axis,
        #[arg(allow_negative_numbers = true)]
        distance: f32,
        feedrate: Option<u32>,
    },
    /// Extrude relative filament length (e.g., extrude 10 900)
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] extrude <LENGTH> [FEEDRATE]"
    )]
    Extrude {
        #[arg(allow_negative_numbers = true)]
        length: f32,
        feedrate: Option<u32>,
    },
    /// Configure PWM fan speed
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] fan <TARGET> <SPEED_PERCENT>"
    )]
    Fan {
        target: FanTarget,
        speed_percent: u8,
    },
    /// Set hotend or build-plate temperatures
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] temp <TARGET> <VALUE>"
    )]
    Temp { target: TempTargetArg, value: u16 },
    /// Toggle chamber or auxiliary LEDs
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] led <NODE> <STATE>"
    )]
    Led { node: LedNode, state: LedStateArg },
    /// Suspend print queue execution
    #[command(override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] pause")]
    Pause,
    /// Resume print queue execution
    #[command(override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] resume")]
    Resume,
    /// Abort active print job
    #[command(override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] stop")]
    Stop,
    /// Abort a calibration run, refusing if the printer reports a print running instead
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] cancel-calibration"
    )]
    CancelCalibration,
    /// Send G-code with model safety checks
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] gcode <GCODE_LINE>"
    )]
    Gcode { gcode_line: String },
    /// Send raw G-code bypassing safety checks
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] gcode-raw [OPTIONS] <GCODE_LINE>"
    )]
    GcodeRaw {
        /// Skip interactive confirmation prompt
        #[arg(long = "unsafe")]
        bypass_safety: bool,
        gcode_line: String,
    },
    /// Set print speed profile
    #[command(override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] speed <LEVEL>")]
    Speed { level: PrintSpeed },
    /// Clear active print error codes
    #[command(override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] clear-error")]
    ClearError,
    /// Switch airduct damper mode
    #[command(override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] airduct <MODE>")]
    Airduct { mode: AirductMode },
    /// Trigger one or more calibration routines
    #[command(
        override_usage = "bambino-cli control <IP> <SERIAL> [ACCESS_CODE] calibrate <ROUTINES>... [--watch [--show-serials]]"
    )]
    Calibrate {
        #[arg(required = true)]
        routines: Vec<CalibrationArg>,
        /// Stay connected after publishing and stream every subsequent push, unfiltered, as one
        /// compact NDJSON line until interrupted (Ctrl+C), instead of exiting immediately.
        ///
        /// Unlike `dump --follow`, which streams only `print`-bearing pushes, this keeps every
        /// root (`info`, `system`, ...). It also subscribes before the command is published —
        /// running `dump --follow` in a second terminal races the trigger and can miss the first
        /// pushes of the run.
        // Exists to capture evidence for issue #227: whether a standalone calibration reports
        // any progress at all is unverified.
        #[arg(short = 'w', long)]
        watch: bool,
        /// Under --watch, print serials and access codes as the printer sent them instead of
        /// `<redacted>` (a stdout redirect captures whatever this prints)
        #[arg(long, requires = "watch")]
        show_serials: bool,
    },
    /// AMS filament management
    #[command(flatten_help = true)]
    Ams {
        #[command(subcommand)]
        action: AmsAction,
    },
}

/// Connects to the printer, sends a `get_version` command, and displays expansion bus modules.
///
/// Module serials identify physical hardware, so they're omitted by default (the `Serial`
/// column doesn't appear at all — a placeholder would just be a column of noise). Pass
/// `show_serials` to print the real values, on stdout, as an explicit opt-in: that's what
/// makes a subsequent redirect the operator's own decision rather than a surprise.
pub async fn run_info(target: &Target, show_serials: bool) -> Result<(), CliError> {
    let is_verbose = crate::is_verbose();
    let mut printer = target.printer()?;

    println!("Querying expansion bus version database...");

    match tokio::time::timeout(
        Duration::from_secs(RESPONSE_TIMEOUT_SECS),
        printer.get_version(),
    )
    .await
    {
        Ok(Ok(info)) => {
            let mut headers = vec!["Product", "Module", "Hardware", "Firmware"];
            if show_serials {
                headers.push("Serial");
            }
            let mut table = crate::table::Table::new(headers);

            for m in &info.module {
                if !m.visible && !is_verbose {
                    continue;
                }
                let mut row = vec![
                    m.product_name.as_str(),
                    m.name.as_str(),
                    m.hw_ver.as_str(),
                    m.sw_ver.as_str(),
                ];
                if show_serials {
                    row.push(m.sn.as_str());
                }
                table.add_row(row);
            }

            println!();
            table.print();
            if !is_verbose {
                println!("\n  Use -v to show all internal modules.");
            }
            if !show_serials {
                println!("  Use --show-serials to include module serial numbers.");
            }
            println!();
        }
        Ok(Err(e)) => {
            log::debug!("Version query generated an error: {:?}", e);
            return Err(e.into());
        }
        Err(_) => {
            eprintln!(
                "Note: a printer that never replies is likely running firmware that ignores \
                 'get_version' over MQTTS."
            );
            return Err(CliError::Network(format!(
                "timed out after {RESPONSE_TIMEOUT_SECS}s waiting for a get_version response"
            )));
        }
    }

    Ok(())
}

/// Prints `before_msg`, awaits `fut`, then prints `after_msg` on success — collapses the repeated "Dispatching.../call/...published successfully" triplet shared by most `ControlAction` match arms below.
async fn dispatch<T>(
    before_msg: &str,
    after_msg: &str,
    fut: impl std::future::Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    println!("{before_msg}");
    let result = fut.await?;
    println!("{after_msg}");
    Ok(result)
}

/// `ams dry` flags, parsed by clap and passed straight to [`run_dry`].
#[derive(clap::Args, Debug)]
pub struct DryArgs {
    id: u8,
    /// Filament material (PLA, PETG, ABS, PA-CF, ...). Fills temperature, duration and
    /// cooling temperature from Bambu's published drying parameters for the attached unit.
    #[arg(long)]
    material: Option<String>,
    /// Drying temperature in °C. Overrides --material.
    #[arg(long)]
    temp: Option<u32>,
    /// Cycle duration in whole hours, 1 to 72. Overrides --material.
    #[arg(long)]
    duration_hours: Option<u32>,
    /// Filament type string sent on the wire. Defaults to --material's name; set this for a
    /// material the table does not name.
    #[arg(long)]
    filament: Option<String>,
    /// Rotate trays during the cycle
    #[arg(long, default_value_t = false)]
    rotate: bool,
    /// Target humidity (0 = firmware default)
    #[arg(long)]
    humidity: Option<u32>,
    /// Cooling temperature. Defaults to the material's softening temperature, else 50 —
    /// BambuStudio's own fallback. Pass explicitly to override.
    #[arg(long)]
    cooling_temp: Option<u32>,
}

/// Requests a full status report and waits for it, so the library's cache-backed safety checks have something to read.
///
/// A control subcommand starts from an empty telemetry cache, and those checks let a command
/// through when the cache says nothing. Any command that relies on one calls this first.
/// Waits for the full report, not for the first field of interest: an incremental report can
/// carry `gcode_state` and a nozzle temperature without the rest. A printer that sends none is
/// an error, so nothing is published unchecked.
///
/// Generic over the MQTT side, like the functions below that take a client, so the tests can
/// run them against a mock broker.
pub(crate) async fn wait_for_full_report<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    if poll_full_report(client).await? {
        return Ok(());
    }
    Err(CliError::Other(format!(
        "no full status report within {RESPONSE_TIMEOUT_SECS}s of requesting one; the safety \
         checks for this command can't run, so it was not sent"
    )))
}

/// Requests a full status report and waits for it; returns whether it arrived.
async fn poll_full_report<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
) -> Result<bool, CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    client.request_pushall().await?;
    let arrived = client
        .poll_telemetry_until(Duration::from_secs(RESPONSE_TIMEOUT_SECS), |t| {
            t.has_full_report()
        })
        .await?;
    warn_of_held_access(client).await;
    Ok(arrived)
}

/// [`poll_full_report`] for a check that only warns or has a safe answer without a report: says `without` and lets the command go on.
async fn read_report_or_warn<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    without: &str,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    if !poll_full_report(client).await? {
        eprintln!(
            "warning: no full status report within {RESPONSE_TIMEOUT_SECS}s of requesting one; \
             {without}."
        );
    }
    Ok(())
}

/// Reads the printer's mains region first on a model whose bed limit depends on it.
///
/// Without a report the library takes the lower limit, so the command still goes out.
async fn read_mains_region<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let quirks = client.quirks();
    if quirks.bed_temp_max(Some(true)) == quirks.bed_temp_max(Some(false)) {
        return Ok(());
    }
    read_report_or_warn(client, "assuming the lower bed temperature limit").await
}

/// Jogs one axis, once the printer's report lets the library warn that the axis isn't homed.
async fn run_move<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    axis: Axis,
    distance: f32,
    feedrate: Option<u32>,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    read_report_or_warn(client, "can't tell whether the axis is homed").await?;
    println!("Dispatching motion G-code G0 relative move...");
    // `None` means the library dropped a zero-distance move without publishing.
    match client.move_relative(axis, distance, feedrate).await? {
        Some(_) => println!("Motion command published successfully."),
        None => println!("Zero-distance move: nothing was sent."),
    }
    Ok(())
}

/// Switches a light, once the printer's report lets the library refuse one the printer lacks.
async fn run_led<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    node: LedNode,
    turn_on: bool,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    read_report_or_warn(client, "can't check that the printer has this light").await?;
    dispatch(
        "Dispatching ledctrl command register block...",
        "LED command published successfully.",
        client.set_led(node, turn_on),
    )
    .await?;
    Ok(())
}

/// Sets the bed temperature, clamped to the limit for the printer's mains region.
async fn run_bed_temperature<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    value: u16,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    read_mains_region(client).await?;
    dispatch(
        "Dispatching build-plate heater target...",
        "Thermal command published successfully.",
        client.set_bed_temperature(value),
    )
    .await?;
    Ok(())
}

/// Sends G-code with the safety checks, including the bed limit for the printer's mains region.
async fn run_gcode<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    gcode_line: &str,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    read_mains_region(client).await?;
    dispatch(
        "Dispatching G-code (with safety checks)...",
        "G-code command published successfully.",
        client.send_gcode(gcode_line),
    )
    .await?;
    Ok(())
}

/// Extrudes or retracts, once the printer's report lets the library check for a cold nozzle or an extruder switch.
///
/// Refuses when the report has no usable temperature for the active extruder; `extrude` itself
/// refuses on a cold one, and on a P3C's or H3C's cold mounted hotend. BambuStudio does the same: its
/// temperature starts at 0 (`DevExtder::m_cur_temp`), below the 170 °C its buttons need.
async fn run_extrude<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    length: f32,
    feedrate: Option<u32>,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    wait_for_full_report(client).await?;
    let telemetry = client.telemetry();
    // While extruders switch no temperature is expected, and `extrude` names that cause itself.
    let switching = telemetry
        .device()
        .and_then(|d| d.extruder.as_ref())
        .is_some_and(|e| e.is_switching_extruders());
    if !switching && telemetry.extruding_nozzle_temperature().is_none() {
        return Err(CliError::Other(
            "the printer reported no temperature for the active extruder, so a cold nozzle can't \
             be ruled out; the extrusion was not sent"
                .into(),
        ));
    }
    dispatch(
        "Dispatching relative extrusion manual feed sequence...",
        "Extrusion command published successfully.",
        client.extrude(Some(length), feedrate),
    )
    .await?;
    Ok(())
}

/// Resumes the print, once the printer's report lets the library refuse a job that may only be resumed at the printer.
///
/// A full report without `job_attr` only warns: captured P1 and A1 reports don't carry it, and
/// BambuStudio allows the resume then (`MachineObject::check_resume_condition`).
async fn run_resume<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    wait_for_full_report(client).await?;
    if client.telemetry().job_attr().is_none() {
        eprintln!(
            "warning: this printer doesn't report whether the job may be resumed remotely \
             (job_attr); resuming anyway."
        );
    }
    dispatch(
        "Resuming print queue execution...",
        "Resume command published successfully.",
        client.resume_print(),
    )
    .await?;
    Ok(())
}

/// Starts a calibration, once the printer's report lets the library refuse one during another job.
async fn run_calibration<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    options: CalibrationOption,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    wait_for_full_report(client).await?;
    client.start_calibration(options).await?;
    Ok(())
}

/// Cancels a calibration, once the printer's report lets the library tell it from a print.
///
/// Without a full report it warns and lets the library decide, rather than leave a calibration running.
async fn run_cancel_calibration<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    if !poll_full_report(client).await? {
        eprintln!(
            "warning: the printer sent no full status report, so a running print may not be \
             recognized; cancelling anyway."
        );
    }
    dispatch(
        "Aborting calibration...",
        "Stop command published successfully.",
        client.cancel_calibration(),
    )
    .await?;
    Ok(())
}

/// Resolves the attached AMS unit so a material's parameters can be read from the right column.
///
/// Bambu publishes different values per unit type — PA is 65 °C on an AMS 2 Pro and 85 °C on an
/// AMS-HT — so the material cannot be applied without knowing which is plugged in.
///
/// Reads the cache, so call it after [`wait_for_full_report`]: incremental reports carry only
/// fields that changed [REF-MQTT-TELEMETRY], and often no `ams.ams` array at all.
///
/// An unreported unit at an AMS-HT's id is an AMS-HT, since no other unit takes those ids and
/// `DryingCycle::send` refuses any other column there.
///
/// Otherwise falls back to the AMS 2 Pro column when the unit cannot be identified, matching bambuddy
/// (`print_scheduler.py`, `temp_key = module_type if module_type in ("n3f","n3s") else
/// "n3f"`). That is also the lower of the two columns on every material where they differ, so an
/// unidentified unit errs cool rather than hot — and the real ceiling is enforced by the drying
/// gate regardless. The fallback warns on stderr: erring cool still means the filament
/// under-dries, and without a material it means the unit's heater went unchecked.
fn resolve_dry_unit(telemetry: Telemetry<'_>, ams_id: u8, has_material: bool) -> AmsUnitModel {
    if let Some(model) = telemetry.ams_unit_model(ams_id) {
        return model;
    }
    if is_ams_ht_id(ams_id) {
        return AmsUnitModel::AmsHt;
    }
    if has_material {
        eprintln!(
            "warning: the printer reported no unit type for AMS {ams_id} — using the AMS 2 Pro \
             material column. An AMS-HT dries this material hotter, so the filament may be \
             under-dried; pass --temp explicitly to override."
        );
    } else {
        eprintln!(
            "warning: the printer reported no unit type for AMS {ams_id} — can't check that it \
             has a drying chamber, and its temperature limit is assumed from the id."
        );
    }
    AmsUnitModel::Ams2Pro
}

/// Builds and sends an `ams dry` cycle.
///
/// Connects first rather than leaving it to the first command: `connect_mqtt` also reads the
/// firmware version, which decides remote-drying support on several models.
async fn run_dry<Raw, Tls, Factory, Timer>(
    client: &mut PrinterClient<Raw, Tls, Factory, Timer>,
    args: DryArgs,
) -> Result<(), CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
{
    let DryArgs {
        id,
        material,
        temp,
        duration_hours,
        rotate,
        filament,
        humidity,
        cooling_temp,
    } = args;

    let resolved = match material.as_deref() {
        None => None,
        Some(name) => match DryingMaterial::from_filament_type(name) {
            Some(m) => Some(m),
            None => {
                let known: Vec<&str> = DryingMaterial::all()
                    .iter()
                    .map(|m| m.wire_name())
                    .collect();
                return Err(CliError::from(Error::InvalidArgument(
                    format!(
                        "unknown material '{name}'. Known: {}. For anything else, pass --temp and --duration-hours with --filament '{name}'.",
                        known.join(", ")
                    )
                    .into(),
                )));
            }
        },
    };

    if resolved.is_none() && (temp.is_none() || duration_hours.is_none()) {
        return Err(CliError::InvalidArgs(
            "pass --material, or both --temp and --duration-hours".into(),
        ));
    }

    warn_if_read_only(&client.connect_mqtt().await?);
    wait_for_full_report(client).await?;
    let unit = resolve_dry_unit(client.telemetry(), id, resolved.is_some());

    let mut cycle = client.dry(id).rotate_tray(rotate);
    if let Some(m) = resolved {
        cycle = cycle.material(m, unit);
    }
    // Explicit flags override the material; an unset flag keeps the material's value, or the
    // builder's default when no material was given.
    if let Some(t) = temp {
        cycle = cycle.temp(t);
    }
    if let Some(h) = duration_hours {
        cycle = cycle.duration_hours(h);
    }
    if let Some(f) = filament.as_deref() {
        cycle = cycle.filament(f);
    }
    if let Some(h) = humidity {
        cycle = cycle.humidity(h);
    }
    if let Some(c) = cooling_temp {
        cycle = cycle.cooling_temp(c);
    }

    let summary = match (resolved, temp, duration_hours) {
        (Some(m), _, _) => format!(
            "Starting AMS {id} drying cycle for {} ({unit:?} parameters)...",
            m.wire_name()
        ),
        (None, Some(t), Some(h)) => {
            format!("Starting AMS {id} drying cycle at {t}°C for {h} hours...")
        }
        _ => format!("Starting AMS {id} drying cycle..."),
    };

    dispatch(
        &summary,
        "AMS drying command published successfully.",
        cycle.send(),
    )
    .await?;
    Ok(())
}

/// Dispatches a typed control action to the printer.
pub async fn run(target: &Target, action: ControlAction) -> Result<(), CliError> {
    log::debug!("Running control subcommand action: '{:?}'", action);

    let mut client = target.printer()?;

    match action {
        ControlAction::Home => {
            dispatch(
                "Dispatching safe homing command macro...",
                "Homing command published successfully.",
                client.home_all(),
            )
            .await?;
        }
        ControlAction::Move {
            axis,
            distance,
            feedrate,
        } => run_move(&mut client, axis, distance, feedrate).await?,
        ControlAction::Extrude { length, feedrate } => {
            run_extrude(&mut client, length, feedrate).await?;
        }
        ControlAction::Fan {
            target,
            speed_percent,
        } => {
            dispatch(
                "Configuring cooling fan PWM scale...",
                "Fan control command published successfully.",
                client.set_fan_speed(target, speed_percent),
            )
            .await?;
        }
        ControlAction::Temp { target, value } => match target {
            TempTargetArg::Nozzle => {
                dispatch(
                    "Dispatching T0 hotend heater target...",
                    "Thermal command published successfully.",
                    client.set_nozzle_temperature(0, value),
                )
                .await?;
            }
            TempTargetArg::Bed => run_bed_temperature(&mut client, value).await?,
            TempTargetArg::Chamber => {
                dispatch(
                    "Dispatching chamber heating target...",
                    "Thermal command published successfully.",
                    client.set_chamber_temperature(value),
                )
                .await?;
            }
        },
        ControlAction::Led { node, state } => {
            let turn_on = match state {
                LedStateArg::On => true,
                LedStateArg::Off => false,
            };
            run_led(&mut client, node, turn_on).await?;
        }
        ControlAction::Pause => {
            dispatch(
                "Suspending print queue execution...",
                "Pause command published successfully.",
                client.pause_print(),
            )
            .await?;
        }
        ControlAction::Resume => run_resume(&mut client).await?,
        // Deliberately not behind `wait_for_full_report`: a stop must never wait on telemetry.
        ControlAction::Stop => {
            dispatch(
                "Aborting active print job pipeline...",
                "Stop command published successfully.",
                client.stop_print(),
            )
            .await?;
        }
        ControlAction::CancelCalibration => run_cancel_calibration(&mut client).await?,
        ControlAction::Gcode { gcode_line } => run_gcode(&mut client, &gcode_line).await?,
        ControlAction::GcodeRaw {
            bypass_safety,
            gcode_line,
        } => {
            if !bypass_safety
                && !crate::prompt::confirm(
                    "WARNING: gcode-raw bypasses all safety checks. \
                     Sending unsafe commands can damage your printer.\n\
                     Type 'yes' to confirm: ",
                )?
            {
                return Ok(());
            }
            println!("Dispatching raw G-code (no safety checks)...");
            client.send_gcode_raw(&gcode_line).await?;
            println!("Raw G-code command published successfully.");
        }
        ControlAction::Speed { level } => {
            dispatch(
                &format!("Setting print speed to {:?}...", level),
                "Print speed command published successfully.",
                client.set_print_speed(level),
            )
            .await?;
        }
        ControlAction::ClearError => {
            dispatch(
                "Clearing active print error codes...",
                "Clear error command published successfully.",
                client.clear_print_error(),
            )
            .await?;
        }
        ControlAction::Airduct { mode } => {
            dispatch(
                &format!("Switching airduct damper to {:?} mode...", mode),
                "Airduct command published successfully.",
                client.set_airduct_mode(mode),
            )
            .await?;
        }
        ControlAction::Calibrate {
            routines,
            watch,
            show_serials,
        } => {
            let options: CalibrationOption = routines
                .into_iter()
                .map(|routine| match routine {
                    CalibrationArg::BedLeveling => CalibrationOption::BED_LEVELING,
                    CalibrationArg::Vibration => CalibrationOption::VIBRATION_COMPENSATION,
                    CalibrationArg::MotorNoise => CalibrationOption::MOTOR_NOISE_CANCELLATION,
                    CalibrationArg::NozzleHeight => CalibrationOption::NOZZLE_HEIGHT,
                    CalibrationArg::HeatbedThermal => CalibrationOption::HEATBED_THERMAL,
                })
                .collect();
            // Under --watch stdout is the NDJSON capture stream, so status chatter goes to
            // stderr — a stray human-readable line would make the captured file invalid NDJSON.
            if watch {
                eprintln!("Triggering calibration routines...");
            } else {
                println!("Triggering calibration routines...");
            }
            // The client subscribes to the report topic during connect, before it publishes
            // anything (mqtt/client/mod.rs), so the subscription is already live by the time
            // this command lands — no push can be missed between trigger and follow loop.
            run_calibration(&mut client, options).await?;
            if watch {
                eprintln!(
                    "Calibration command published. Following telemetry pushes as NDJSON — Ctrl+C to stop."
                );
                // `false` — capture every root, not just `print`. See issue #227: the
                // indicator being hunted may live under a root bambino does not model.
                return crate::monitor::follow_pushes(&mut client, false, show_serials).await;
            }
            println!("Calibration command published successfully.");
        }
        ControlAction::Ams { action } => match action {
            AmsAction::Dry(args) => run_dry(&mut client, args).await?,
            AmsAction::DryTest(args) => crate::dry_test::run(&mut client, &args).await?,
            AmsAction::DryStop { id } => {
                dispatch(
                    &format!("Stopping AMS {} drying cycle...", id),
                    "AMS drying stop command published successfully.",
                    client.stop_drying(id),
                )
                .await?;
            }
        },
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::client::{SERIAL, with_broker};
    use crate::common::mock_mqtt::{
        ReportPublisher, build_publish, handle_mqtt_handshake, read_packet, read_publish_payload,
    };
    use bambino::models::PrinterModel;
    use serde_json::{Value, json};
    use tokio::io::{AsyncWriteExt, DuplexStream};

    /// A report holding `fields`, idle unless they say otherwise, padded past the size that marks a full status report.
    fn full_report(mut fields: Value) -> Vec<u8> {
        let print = fields.as_object_mut().expect("an object of print fields");
        print.insert("command".into(), json!("push_status"));
        print.entry("gcode_state").or_insert(json!("IDLE"));
        for i in 0..40 {
            print.insert(format!("filler_{i}"), json!(0));
        }
        serde_json::to_vec(&json!({ "print": fields })).expect("serializable")
    }

    /// Answers the client's status requests: first a small incremental report, which must not
    /// satisfy the wait, then `full`. Returns the first other command, or `None` once the
    /// client hangs up without sending one.
    async fn serve(mut stream: DuplexStream, full: Vec<u8>) -> Option<Value> {
        let mut reports = ReportPublisher::new(SERIAL);
        handle_mqtt_handshake(&mut stream).await;
        loop {
            let (_, packet) = read_packet(&mut stream).await.ok()?;
            // Topic length (2), topic, packet id (2), then the JSON payload.
            let topic_len = usize::from(u16::from_be_bytes([packet[0], packet[1]]));
            let sent: Value = serde_json::from_slice(&packet[topic_len + 4..]).expect("JSON");
            if sent["info"]["command"] == "get_version" {
                let reply = json!({"info": {
                    "command": "get_version",
                    "sequence_id": sent["info"]["sequence_id"],
                    "module": [{"name": "ota", "sw_ver": "01.03.00.00", "hw_ver": "", "sn": ""}],
                }});
                let reply = serde_json::to_vec(&reply).expect("serializable");
                reports.publish(&mut stream, &reply).await;
            } else if sent["pushing"]["command"] == "pushall" {
                let partial = br#"{"print":{"command":"push_status","gcode_state":"IDLE"}}"#;
                reports.publish(&mut stream, partial).await;
                reports.publish(&mut stream, &full).await;
            } else {
                return Some(sent);
            }
        }
    }

    #[tokio::test]
    async fn extrude_reads_the_nozzle_temperature_before_sending() {
        for (fields, sent) in [
            (json!({"nozzle_temper": 25.0}), false),
            (json!({"nozzle_temper": 220.0}), true),
            // Reported, but without a temperature: a cold nozzle can't be ruled out.
            (json!({}), false),
        ] {
            let full = full_report(fields.clone());
            let (mut client, broker) =
                with_broker(SERIAL, PrinterModel::P1S, move |s| serve(s, full)).await;
            let result = run_extrude(&mut client, 10.0, None).await;
            assert_eq!(result.is_ok(), sent, "{fields}: {result:?}");
            drop(client);
            let command = broker.await.expect("broker");
            assert_eq!(command.is_some(), sent, "{fields}: {command:?}");
        }
    }

    #[tokio::test]
    async fn extrude_uses_the_np_command_when_the_full_report_shows_np_firmware() {
        let full = full_report(json!({
            "nozzle_temper": 220.0, "cfg": "0", "fun": "0", "aux": "0", "stat": "0"
        }));
        let (mut client, broker) =
            with_broker(SERIAL, PrinterModel::P1S, move |s| serve(s, full)).await;
        run_extrude(&mut client, 10.0, None).await.expect("extrude");
        let command = broker.await.expect("broker").expect("a command");
        assert_eq!(command["print"]["command"], "set_extrusion_length");
    }

    #[tokio::test]
    async fn resume_reads_job_attr_before_sending() {
        for (fields, sent) in [
            // Job state 2: resumable only at the printer.
            (json!({"job_attr": 0x20}), false),
            (json!({"job_attr": 0x11}), true),
            // As on a P1 or A1.
            (json!({}), true),
        ] {
            let full = full_report(fields.clone());
            let (mut client, broker) =
                with_broker(SERIAL, PrinterModel::P1S, move |s| serve(s, full)).await;
            let result = run_resume(&mut client).await;
            assert_eq!(result.is_ok(), sent, "{fields}: {result:?}");
            drop(client);
            let command = broker.await.expect("broker");
            assert_eq!(command.is_some(), sent, "{fields}: {command:?}");
        }
    }

    #[tokio::test]
    async fn calibration_commands_read_the_running_job_before_sending() {
        for (state, print_type, starts, cancels) in [
            ("IDLE", "idle", true, true),
            ("RUNNING", "local", false, false),
            ("RUNNING", "system", false, true),
        ] {
            for (cancel, sent) in [(false, starts), (true, cancels)] {
                let full = full_report(json!({"gcode_state": state, "print_type": print_type}));
                let (mut client, broker) =
                    with_broker(SERIAL, PrinterModel::P1S, move |s| serve(s, full)).await;
                let result = if cancel {
                    run_cancel_calibration(&mut client).await
                } else {
                    run_calibration(&mut client, CalibrationOption::BED_LEVELING).await
                };
                assert_eq!(result.is_ok(), sent, "{state} {print_type}: {result:?}");
                drop(client);
                let command = broker.await.expect("broker");
                assert_eq!(command.is_some(), sent, "{state} {print_type}: {command:?}");
            }
        }
    }

    /// `info` is the unit type: `1` an original AMS (no heater), `3` an AMS 2 Pro.
    #[tokio::test]
    async fn dry_without_a_material_reads_the_unit_before_sending() {
        for (info, fun2, sent) in [("1", "20", false), ("3", "20", true), ("3", "0", false)] {
            let full = full_report(json!({
                "fun2": fun2,
                "ams": {"ams": [{"id": "0", "info": info, "tray": []}]},
            }));
            let (mut client, broker) =
                with_broker(SERIAL, PrinterModel::H2D, move |s| serve(s, full)).await;
            let args = DryArgs {
                id: 0,
                material: None,
                temp: Some(55),
                duration_hours: Some(8),
                filament: None,
                rotate: false,
                humidity: None,
                cooling_temp: None,
            };
            let result = run_dry(&mut client, args).await;
            assert_eq!(result.is_ok(), sent, "info {info} fun2 {fun2}: {result:?}");
            drop(client);
            let command = broker.await.expect("broker");
            assert_eq!(
                command.is_some(),
                sent,
                "info {info} fun2 {fun2}: {command:?}"
            );
        }
    }

    /// A light the report doesn't list is refused; a report with no list leaves it allowed.
    #[tokio::test]
    async fn led_reads_the_lights_before_sending() {
        for (fields, sent) in [
            (
                json!({"lights_report": [{"node": "chamber_light", "mode": "on"}]}),
                false,
            ),
            (
                json!({"lights_report": [{"node": "work_light", "mode": "on"}]}),
                true,
            ),
            (json!({}), true),
        ] {
            let full = full_report(fields.clone());
            let (mut client, broker) =
                with_broker(SERIAL, PrinterModel::P1S, move |s| serve(s, full)).await;
            let result = run_led(&mut client, LedNode::Work, true).await;
            assert_eq!(result.is_ok(), sent, "{fields}: {result:?}");
            drop(client);
            let command = broker.await.expect("broker");
            assert_eq!(command.is_some(), sent, "{fields}: {command:?}");
        }
    }

    /// `home_flag` without bit 3 is a 110 V X1C, whose bed limit is 120 °C rather than 110 °C.
    #[tokio::test]
    async fn bed_commands_read_the_mains_region_before_sending() {
        for gcode in [false, true] {
            let full = full_report(json!({"home_flag": 0}));
            let (mut client, broker) =
                with_broker(SERIAL, PrinterModel::X1C, move |s| serve(s, full)).await;
            if gcode {
                run_gcode(&mut client, "M140 S115").await.expect("gcode");
            } else {
                run_bed_temperature(&mut client, 115).await.expect("bed");
            }
            let command = broker.await.expect("broker").expect("a command");
            let line = command["print"]["param"].as_str().expect("gcode");
            assert_eq!(line.trim(), "M140 S115");
        }
    }

    #[tokio::test]
    async fn move_reads_the_homed_axes_before_sending() {
        let full = full_report(json!({"home_flag": 0}));
        let (mut client, broker) =
            with_broker(SERIAL, PrinterModel::P1S, move |s| serve(s, full)).await;
        run_move(&mut client, Axis::Z, -1.0, None)
            .await
            .expect("move");
        assert_eq!(client.telemetry().is_axis_homed(Axis::Z), Some(false));
        broker.await.expect("broker").expect("a command");
    }

    #[test]
    fn move_and_extrude_accept_negative_numbers() {
        #[derive(clap::Parser)]
        struct Cli {
            #[command(subcommand)]
            action: ControlAction,
        }
        let parse = |args: &[&str]| <Cli as clap::Parser>::try_parse_from(args).map(|c| c.action);
        let moved = parse(&["control", "move", "z", "-10", "900"]);
        assert!(
            matches!(
                moved,
                Ok(ControlAction::Move { distance, feedrate: Some(900), .. }) if distance == -10.0
            ),
            "{moved:?}"
        );
        let extruded = parse(&["control", "extrude", "-2.5"]);
        assert!(
            matches!(
                extruded,
                Ok(ControlAction::Extrude { length, feedrate: None }) if length == -2.5
            ),
            "{extruded:?}"
        );
    }

    /// Only incremental reports ever arrive, so neither command may go out.
    #[tokio::test]
    async fn nothing_is_sent_without_a_full_report() {
        for resume in [false, true] {
            let (mut client, broker) =
                with_broker(SERIAL, PrinterModel::P1S, |mut stream| async move {
                    handle_mqtt_handshake(&mut stream).await;
                    let pushall = read_publish_payload(&mut stream).await;
                    assert_eq!(pushall["pushing"]["command"], "pushall");
                    let partial = build_publish(
                        &format!("device/{SERIAL}/report"),
                        1,
                        br#"{"print":{"gcode_state":"PAUSE","nozzle_temper":220.0}}"#,
                    );
                    // Until the client gives up and hangs up; every packet back is a PUBACK.
                    while stream.write_all(&partial).await.is_ok() {
                        match read_packet(&mut stream).await {
                            Ok((header, _)) => assert_eq!(header >> 4, 4, "expected a PUBACK"),
                            Err(_) => break,
                        }
                    }
                })
                .await;
            let result = if resume {
                run_resume(&mut client).await
            } else {
                run_extrude(&mut client, 10.0, None).await
            };
            assert!(matches!(result, Err(CliError::Other(_))), "{result:?}");
            drop(client);
            broker.await.expect("broker");
        }
    }
}
