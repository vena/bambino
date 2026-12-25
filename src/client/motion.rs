#[cfg(not(feature = "std"))]
use alloc::format;

use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::GCodeRequest;

use crate::quirks::{
    Axis, DEFAULT_EXTRUDE_FEEDRATE, DEFAULT_EXTRUDE_LENGTH_MM, MIN_EXTRUDE_NOZZLE_TEMP,
};
use crate::types::telemetry::{WireWord, bits, round_temp};

use super::rack::MAIN_EXTRUDER_NOZZLE_ID;
use super::{CommandHandle, PrinterClient, Telemetry};

/// How long [`PrinterClient::wait_for_homing`] waits for a homing cycle to complete.
///
/// Homing took up to ~46s across wire-confirmed P1S runs [REF-HOMEFLAG]; 90s leaves margin.
pub const HOMING_WAIT_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(90);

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
    /// Sends a G-code command with model-aware safety validation.
    ///
    /// Rejects, without sending anything, G-code that is unsafe on the active model: partial-axis
    /// homing on bed-on-Z platforms, heater targets above the model's nozzle/bed/chamber ceilings,
    /// and any chamber-heater command on a model without one — see
    /// [`ModelQuirks::validate_gcode`](crate::quirks::ModelQuirks::validate_gcode) for the exact
    /// rules. Nothing is clamped, and relative moves are not bounded. The bed ceiling uses the
    /// same mains region as [`set_bed_temperature()`](Self::set_bed_temperature). Use
    /// [`send_gcode_raw()`](Self::send_gcode_raw) to bypass validation when you need unchecked
    /// access.
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// // Turn on the part cooling fan at 100%
    /// printer.send_gcode("M106 P1 S255").await?;
    ///
    /// // This will be rejected on CoreXY printers (unsafe partial homing):
    /// // printer.send_gcode("G28 Z").await?;  // -> Err(ModelMismatch)
    /// // And on an A1 Mini (80°C bed ceiling):
    /// // printer.send_gcode("M140 S100").await?;  // -> Err(ModelMismatch)
    /// ```
    pub async fn send_gcode(&mut self, gcode_line: &str) -> Result<CommandHandle, Error> {
        let mains_220v = self.telemetry().is_220v_power();
        self.quirks().validate_gcode(gcode_line, mains_220v)?;
        self.send_gcode_raw(gcode_line).await
    }

    /// Dispatches a raw G-code string without model safety checks [REF-MOTO-GCODE].
    ///
    /// Returns the [`CommandHandle`] of the published `gcode_line` command.
    pub async fn send_gcode_raw(&mut self, gcode_line: &str) -> Result<CommandHandle, Error> {
        self.dispatch(|seq| GCodeRequest::new(gcode_line, seq))
            .await
    }

    /// Homes every axis with a bare `G28`, the firmware's own safe parking sequence [REF-MOTO-GCODE].
    ///
    /// The right call on every model. On bed-slingers (A1, A1 Mini, A2L) a targeted
    /// [`home_z_only()`](Self::home_z_only) is also available.
    pub async fn home_all(&mut self) -> Result<CommandHandle, Error> {
        self.send_gcode_raw("G28").await
    }

    /// Homes only Z (`G28 Z`) — refused on bed-on-Z models [REF-MOTO-GCODE].
    ///
    /// **Bed-on-Z models** (X1, X2D, P1, H2, P2S series) must be homed with a bare `G28`
    /// ([`home_all()`](Self::home_all)), which runs the firmware's toolhead parking sequence.
    /// `G28 Z` skips it and risks driving the bed into a misplaced toolhead, so those models get
    /// [`Error::ModelMismatch`] and nothing is sent. Bed-slingers (A1, A1 Mini, A2L) accept it.
    pub async fn home_z_only(&mut self) -> Result<CommandHandle, Error> {
        if self.quirks().is_bed_on_z() {
            return Err(Error::ModelMismatch(
                "Z-only homing unsafe on bed-on-Z model".into(),
            ));
        }
        self.send_gcode_raw("G28 Z").await
    }

    /// Dispatches a manual relative axis movement block.
    ///
    /// **Relative Axis Movement Safety [REF-MOTO-GCODE]:**
    /// Each move is capped client-side at the axis's travel in the model's
    /// [`build_volume()`](crate::quirks::ModelQuirks::build_volume) — a bound on one command's
    /// distance, not position-aware crash prevention, since the printer reports no absolute axis
    /// position over MQTT. A Z move is additionally wrapped in reference-mode push/pop
    /// (`M1002 push_ref_mode` / `M1002 pop_ref_mode`) to prevent frame shifting, inside
    /// BambuStudio's `M211 S` / `M211 X1 Y1 Z1` … `M211 R` save-enable-restore of the
    /// soft-endstop state. Per real H2D hardware testing (bambuddy #2579, confirmed 2026-07-16)
    /// firmware does not enforce software travel limits on G-code received over MQTT regardless
    /// of `M211` state — it is not a source of crash protection here.
    ///
    /// A `distance` of exactly `0.0` is a no-op: no G-code is sent to the printer, and this
    /// returns `Ok(None)`.
    ///
    /// `feedrate` is in mm/min. `None` sends the model's
    /// [`jog_feedrate(axis)`](crate::quirks::ModelQuirks::jog_feedrate): BambuStudio's
    /// device-panel jog speed, 3000 for X and Y and 900 for Z. `Some(f)` is sent as given, bounded
    /// by [`max_feedrate(axis)`](crate::quirks::ModelQuirks::max_feedrate), the first (normal-mode)
    /// `machine_max_speed_x`/`_y`/`_z` of the model's BambuStudio machine profile times 60,
    /// except that the H3C and P3C are capped below their profiles.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when `distance` is non-finite or exceeds the axis's travel, or
    /// when an explicit `feedrate` exceeds
    /// [`max_feedrate(axis)`](crate::quirks::ModelQuirks::max_feedrate). Nothing is sent.
    ///
    /// [`Error::InvalidArgument`] when `feedrate` is `Some(0)`.
    pub async fn move_relative(
        &mut self,
        axis: Axis,
        distance: f32,
        feedrate: Option<u32>,
    ) -> Result<Option<CommandHandle>, Error> {
        if self.telemetry().is_axis_homed(axis) == Some(false) {
            log::warn!(
                "{} axis is not homed (last-known state) — move_relative proceeding anyway",
                axis
            );
        }
        if distance == 0.0 {
            // A zero-distance move is a legitimate no-op (e.g. a UI slider at rest), not a
            // travel-limit violation. Nothing is published, so there is no command to hand back.
            return Ok(None);
        }
        let feedrate = match feedrate {
            None => self.quirks().jog_feedrate(axis),
            Some(0) => {
                return Err(Error::InvalidArgument(
                    "move_relative feedrate must be nonzero".into(),
                ));
            }
            Some(f) => {
                let max = self.quirks().max_feedrate(axis);
                if f > max {
                    return Err(Error::ModelMismatch(
                        format!("{axis}-axis feedrate {f} exceeds model maximum {max} mm/min")
                            .into(),
                    ));
                }
                f
            }
        };
        let gcode = self
            .quirks()
            .relative_move_gcode(axis, distance, feedrate)
            .ok_or_else(|| {
                Error::ModelMismatch(
                    format!("{axis}-axis move of {distance} exceeds model travel limits").into(),
                )
            })?;
        self.send_gcode_raw(&gcode).await.map(Some)
    }

    /// Dispatches a manual relative extrusion command sequence [REF-GCODE-EXTRUDE].
    ///
    /// Configures the active extruder drive gear to relative mode (`M83`) and feeds `length` mm
    /// of filament at `feedrate` mm/min (`M83\nG0 E<length> F<feedrate>`). A negative `length`
    /// retracts.
    ///
    /// **Two commands, chosen by firmware payload format**, as BambuStudio does
    /// (`StatusPanel::on_axis_ctrl_e_down_10`, `run_extrude`): a printer whose telemetry shows
    /// `is_enable_np` ([`PrinterTelemetry::reports_np_payload`](crate::types::PrinterTelemetry::reports_np_payload):
    /// `cfg`, `fun`, `aux` and `stat` all present) gets the MQTT `set_extrusion_length`
    /// (`MachineObject::command_extruder_control`, `DeviceManager.cpp`), anything else the
    /// G-code above. bambuddy sends the G-code to every model; where the two disagree
    /// BambuStudio is the authority. The np path is unverified on hardware.
    ///
    /// The selector is `is_enable_np` alone, not
    /// [`reports_np_format`](crate::types::PrinterTelemetry::reports_np_format) as for
    /// [`scan_rfid`](Self::scan_rfid), because Studio's extrude branch does not read
    /// `is_enable_ams_np`. It also defaults the other way while unknown: Studio's `is_enable_np`
    /// is false until a report sets it, so before any `push_status` has been seen (or when one
    /// lacked the probe) this sends G-code, where `scan_rfid` sends `ams_get_rfid`. Call
    /// [`poll_telemetry()`](Self::poll_telemetry) first on np firmware.
    ///
    /// On the np path `set_extrusion_length` carries whole millimetres (`(int)val` in Studio),
    /// so a fractional `length` is truncated toward zero, and a `length` under 1 mm in magnitude
    /// is refused. It carries no feedrate: an explicit `feedrate` is still validated but not
    /// sent, and the firmware picks the speed. `extruder_index` is the active extruder, or 0
    /// when no extruder state is cached.
    ///
    /// `None` takes BambuStudio's extrude button values: 10 mm at 900 mm/min. Studio's "down"
    /// button sends `Ctrl_Axis("E", 1.0, 10.0, 900)` and its "up" button -10
    /// (`StatusPanel::on_axis_ctrl_e_down_10` / `on_axis_ctrl_e_up_10`, and `run_extrude` in
    /// `DeviceWeb/ViewModels/DevicePage/ControlPanel/ViewModelActions.cpp`), which
    /// `DevAxis::Ctrl_Axis` (`DeviceCore/DevAxisCtrl.cpp`) formats as `M83 \nG0 E%0.1f F%d\n`.
    /// There is no cap on the length's magnitude, as upstream has none. An explicit `feedrate` is
    /// bounded by
    /// [`max_extrude_feedrate()`](crate::quirks::ModelQuirks::max_extrude_feedrate), the model's
    /// `machine_max_speed_e` times 60.
    ///
    /// Like BambuStudio, this refuses a nozzle below 170 °C (`TEMP_THRESHOLD_ALLOW_E_CTRL` in
    /// `StatusPanel.cpp`), judged on the last-known temperature of the active extruder. With no
    /// temperature seen yet it logs a warning and proceeds, as it does for unhomed axes; once
    /// extruder entries are reported, an active extruder with no readable temperature is refused
    /// instead. Wait for
    /// [`has_full_report()`](crate::client::Telemetry::has_full_report) first so that every check
    /// here has something to read.
    ///
    /// On a P3C or H3C a hotend swap can leave that temperature at the parked hotend's for a
    /// while, so there this also refuses while the mounted hotend's own `device.nozzle.info`
    /// entry (`id` 0) reports less than 170 °C, whatever the extruder's says. An entry that is
    /// missing or has no temperature changes nothing. Poll after a swap: until a report describes
    /// the new hotend, both readings can be the old one's.
    ///
    /// `run_extrude` additionally lets a Bowden extruder with no filament loaded through; this
    /// does not.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when `length` is non-finite or exactly `0.0`, or when
    /// `feedrate` is `Some(0)`, or, on the np path, when `length` truncates to 0 mm.
    ///
    /// [`Error::ModelMismatch`] when an explicit `feedrate` exceeds the model's maximum, or when
    /// the nozzle is below 170 °C. The message says which reading was too low. Both are the last
    /// reported, so once the nozzle is hot, poll until a newer report has arrived, with
    /// [`request_pushall()`](Self::request_pushall) if none comes by itself.
    ///
    /// [`Error::InvalidState`] while the last-known telemetry shows the printer switching
    /// extruders, on either path: no extruder is active then, and BambuStudio's buttons refuse
    /// too. Also while `device.extruder.state` is unreadable, the reported extruder entries give
    /// no temperature for the active one, or the flat `nozzle_temper` that would be judged was
    /// sent unreadable. On a rack printer, also while the flat `nozzle_temper` is all that was
    /// reported: it can be a parked hotend's. Poll and retry.
    ///
    /// Nothing is published on any error.
    pub async fn extrude(
        &mut self,
        length: Option<f32>,
        feedrate: Option<u32>,
    ) -> Result<CommandHandle, Error> {
        let length = length.unwrap_or(DEFAULT_EXTRUDE_LENGTH_MM);
        if !length.is_finite() || length == 0.0 {
            return Err(Error::InvalidArgument(
                "extrude length must be finite and nonzero".into(),
            ));
        }
        let explicit_feedrate = feedrate.is_some();
        let feedrate = match feedrate {
            None => DEFAULT_EXTRUDE_FEEDRATE,
            Some(0) => {
                return Err(Error::InvalidArgument(
                    "extrude feedrate must be nonzero".into(),
                ));
            }
            Some(f) => {
                let max = self.quirks().max_extrude_feedrate();
                if f > max {
                    return Err(Error::ModelMismatch(
                        format!("extrude feedrate {f} exceeds model maximum {max} mm/min").into(),
                    ));
                }
                f
            }
        };
        let extruder = self
            .core
            .mqtt
            .cache
            .last_device
            .as_ref()
            .and_then(|d| d.extruder.as_ref());
        if extruder.is_some_and(|e| e.state == Some(WireWord::Unreadable)) {
            return Err(Error::InvalidState(
                "the extruder state (device.extruder.state) is unreadable, so the active extruder \
                 is unknown; poll telemetry and retry"
                    .into(),
            ));
        }
        if extruder.is_some_and(|e| e.is_switching_extruders()) {
            return Err(Error::InvalidState(
                "the printer is switching extruders; extrude or retract once it has finished"
                    .into(),
            ));
        }
        let extruder_index = extruder
            .and_then(|e| e.active_extruder_index())
            .map_or(0, i32::from);
        if let Some(actual) = self
            .telemetry()
            .mounted_hotend_temperature()
            .filter(|actual| *actual < MIN_EXTRUDE_NOZZLE_TEMP)
        {
            return Err(Error::ModelMismatch(
                format!(
                    "the mounted hotend's own reading (device.nozzle.info id {MAIN_EXTRUDER_NOZZLE_ID}) is {actual} °C; \
                     heat it to at least {MIN_EXTRUDE_NOZZLE_TEMP} °C and poll telemetry for a newer report before \
                     extruding or retracting"
                )
                .into(),
            ));
        }
        match self.telemetry().extruding_nozzle() {
            ExtrudingNozzle::Unknown => {
                return Err(Error::InvalidState(
                    "the active extruder's temperature is unknown; poll telemetry and retry".into(),
                ));
            }
            ExtrudingNozzle::At(actual) if actual < MIN_EXTRUDE_NOZZLE_TEMP => {
                return Err(Error::ModelMismatch(
                    format!(
                        "the active extruder's nozzle reading is {actual} °C; heat it to at least \
                         {MIN_EXTRUDE_NOZZLE_TEMP} °C and poll telemetry for a newer report before \
                         extruding or retracting"
                    )
                    .into(),
                ));
            }
            ExtrudingNozzle::At(_) => {}
            ExtrudingNozzle::Unreported => log::warn!(
                "no nozzle temperature seen yet — extrude proceeding without the {MIN_EXTRUDE_NOZZLE_TEMP} °C check"
            ),
        }
        if self.telemetry().is_all_axes_homed() == Some(false) {
            log::warn!("not all axes are homed (last-known state) — extrude proceeding anyway");
        }
        if self.core.mqtt.cache.last_np_payload == Some(true) {
            // Studio's `(int)val`: truncation toward zero (saturating for out-of-range values).
            let whole_mm = length as i32;
            if whole_mm == 0 {
                return Err(Error::InvalidArgument(
                    format!(
                        "extrude length {length} mm truncates to 0 on np firmware, which takes whole millimetres"
                    )
                    .into(),
                ));
            }
            if explicit_feedrate {
                log::debug!(
                    "extrude: np firmware takes no feedrate, so the explicit {feedrate} mm/min is not sent"
                );
            }
            return self
                .dispatch(|seq| {
                    crate::mqtt::SetExtrusionLengthRequest::new(extruder_index, whole_mm, seq)
                })
                .await;
        }
        let gcode = format!("M83\nG0 E{:.2} F{}", length, feedrate);
        self.send_gcode_raw(&gcode).await
    }

    /// Retracts `length` mm of filament: [`extrude()`](Self::extrude) with a negative length.
    ///
    /// The sign of `length` is ignored: `Some(10.0)` and `Some(-10.0)` both send -10, so this
    /// never extrudes. `None` takes BambuStudio's retract button values: 10 mm at 900 mm/min,
    /// the "up" button's `Ctrl_Axis("E", 1.0, -10.0, 900)` (`StatusPanel::on_axis_ctrl_e_up_10`).
    /// Everything else is `extrude`'s: the length and feedrate checks, the feedrate default and
    /// bound, the cold-nozzle refusal, and `set_extrusion_length` on np firmware.
    ///
    /// # Errors
    ///
    /// Every error [`extrude()`](Self::extrude) returns. Nothing is published on any error.
    pub async fn retract(
        &mut self,
        length: Option<f32>,
        feedrate: Option<u32>,
    ) -> Result<CommandHandle, Error> {
        let length = length.unwrap_or(DEFAULT_EXTRUDE_LENGTH_MM);
        // Zero and non-finite values stay zero and non-finite, so `extrude` refuses them.
        self.extrude(Some(-length.abs()), feedrate).await
    }

    /// Blocks until a `G28` homing cycle observed via telemetry has completed.
    ///
    /// Standalone — does not require this client to have issued [`home_all()`](Self::home_all).
    /// Resolves correctly whether homing was triggered by this client, the touchscreen, slicer
    /// software, or another `PrinterClient` instance, since it only relies on `home_flag`
    /// telemetry observed via [`poll_telemetry()`](Self::poll_telemetry).
    ///
    /// Only resolves successfully after observing a not-all-homed `home_flag` reading
    /// followed by an all-homed reading: an already-homed printer at call time does not
    /// resolve instantly, and a call where nothing ever homes times out rather than
    /// returning early. A not-all-homed reading already cached from this connection counts.
    ///
    /// Returns [`Error::Timeout`] after [`HOMING_WAIT_TIMEOUT`], independent of the command
    /// timeout. It waits through [`poll_telemetry_until()`](Self::poll_telemetry_until), so that
    /// holds on a link that answers pings and publishes nothing. A link that delivers nothing at
    /// all fails earlier, with [`Error::Network`] (`TimedOut`) after about 30 s. Without a real
    /// clock the wait ends after 200 messages instead of after a time.
    pub async fn wait_for_homing(&mut self) -> Result<(), Error> {
        let mut saw_not_all_homed = false;
        let homed = self
            .poll_telemetry_until(HOMING_WAIT_TIMEOUT, |telemetry| {
                match telemetry.is_all_axes_homed() {
                    Some(true) => saw_not_all_homed,
                    Some(false) => {
                        saw_not_all_homed = true;
                        false
                    }
                    None => false,
                }
            })
            .await?;
        if homed { Ok(()) } else { Err(Error::Timeout) }
    }
}

impl<'a> Telemetry<'a> {
    /// Returns the cached `home_flag` only if it was observed on the current MQTT connection.
    ///
    /// A disconnect may itself be caused by the same event that lost homing — a power cut, a
    /// physical intervention — so a flag observed before the boundary says nothing about the
    /// machine on the other side of it. Firmware broadcasts carry only *changed* fields
    /// [REF-MQTT-TELEMETRY], so an unchanged `home_flag` may never be re-sent after a
    /// reconnect and the stale value would otherwise persist indefinitely rather than
    /// self-correcting on the next report.
    pub(super) fn home_flag_this_connection(&self) -> Option<u32> {
        if self.state.cache.last_home_flag_generation? != self.state.connection_generation {
            return None;
        }
        self.state.cache.last_home_flag
    }

    /// Returns whether `axis` was homed as of the last-observed `home_flag` telemetry.
    ///
    /// `None` means no telemetry carrying `home_flag` has been observed **on the current MQTT
    /// connection** (via [`poll_telemetry()`](PrinterClient::poll_telemetry)) — not "unhomed". A
    /// disconnect/reconnect resets this to `None` until the printer reports again; the two
    /// cases are deliberately not distinguished, since a caller must handle `None` either way.
    /// Advisory only: the firmware does not reject motion on unhomed axes [REF-MOTO-HOME].
    pub fn is_axis_homed(&self, axis: Axis) -> Option<bool> {
        self.home_flag_this_connection()
            .map(|flag| bits::is_axis_homed(flag, axis))
    }

    /// Returns whether X, Y, and Z were all homed as of the last-observed `home_flag` telemetry.
    ///
    /// `None` means no telemetry carrying `home_flag` has been observed on the current MQTT
    /// connection — see [`is_axis_homed()`](Self::is_axis_homed).
    pub fn is_all_axes_homed(&self) -> Option<bool> {
        self.home_flag_this_connection()
            .map(bits::is_all_axes_homed)
    }

    /// Returns the last-known actual temperature of the nozzle a manual extrusion would feed.
    ///
    /// That is the active extruder's (`device.extruder.state`, as BambuStudio's
    /// `GetCurrentExtder()`), or nozzle 0 when the printer reports no extruder state. `None`
    /// when no temperature has been seen, when a dual-nozzle model has reported only the flat
    /// fields, whose per-nozzle routing is not reliable enough to gate on, when the reported
    /// extruder entries give none for the active one, or when the flat `nozzle_temper` it would
    /// use was sent unreadable. Another extruder's temperature never stands in. With one
    /// extruder and no hotend rack, a `nozzle_temper` newer than the entry's `temp` is used
    /// instead of it. A rack printer's flat `nozzle_temper` is never used: it can be a parked
    /// hotend's. No extruder is active while they switch;
    /// [`extrude()`](PrinterClient::extrude) refuses that before asking.
    ///
    /// `extrude()` refuses when this is below 170 °C. `None` here doesn't always make it refuse:
    /// in some cases, such as before any temperature has been reported, it sends with a warning.
    /// Check for `None` first if a cold extrusion must not go out.
    ///
    /// On a P3C or H3C this can be the parked hotend's temperature for a while after a swap.
    /// `extrude()` therefore also judges the mounted hotend's own entry in `device.nozzle.info`
    /// there, which this doesn't return: it can refuse although this is 170 °C or more.
    pub fn extruding_nozzle_temperature(&self) -> Option<u16> {
        match self.extruding_nozzle() {
            ExtrudingNozzle::At(actual) => Some(actual),
            ExtrudingNozzle::Unreported | ExtrudingNozzle::Unknown => None,
        }
    }

    /// The mounted hotend's own temperature on a rack printer with one extruder (P3C, H3C), if reported.
    ///
    /// `device.extruder.info` can hold the parked hotend's temperature after a swap (#889), so
    /// `extrude` refuses on this too. It only ever refuses on it: `None` leaves the decision to
    /// [`extruding_nozzle`](Self::extruding_nozzle).
    ///
    /// The H2C is excluded outright. It mounts two hotends, and its one capture has no `temp` on
    /// these entries, so nothing shows how they'd relate to the active extruder.
    ///
    /// `nozzle.exist` isn't consulted: ignoring a cold entry because its bit is clear would let
    /// more through.
    ///
    /// A reading from an earlier connection counts until this one has sent a full report. If that
    /// report has no hotend list, the old one would otherwise be judged forever.
    fn mounted_hotend_temperature(&self) -> Option<u16> {
        let quirks = self.quirks();
        if !quirks.has_nozzle_rack() || quirks.extruder_count() != 1 {
            return None;
        }
        let from_this_connection =
            self.state.cache.last_nozzle_info_generation == Some(self.state.connection_generation);
        if !from_this_connection && self.has_full_report() {
            return None;
        }
        self.device()?
            .nozzle
            .as_ref()?
            .info
            .as_deref()?
            .iter()
            .find(|hotend| hotend.id == MAIN_EXTRUDER_NOZZLE_ID)?
            .temperatures()
            .map(|temps| temps.actual)
    }

    /// What the cache knows of the nozzle a manual extrusion would feed.
    fn extruding_nozzle(&self) -> ExtrudingNozzle {
        let extruder = self.device().and_then(|d| d.extruder.as_ref());
        let info = extruder.and_then(|e| e.info.as_deref()).unwrap_or_default();
        if info.is_empty() {
            let rack = self.quirks().rack_nozzle_ids().is_some();
            return match *self.nozzle_temperatures() {
                // Sent but unreadable is not "not seen yet", which alone is allowed to send.
                [] | [_] if self.state.cache.last_nozzle_temper_unreadable => {
                    ExtrudingNozzle::Unknown
                }
                // A rack printer's flat field can be a parked hotend's: it can't pass the check.
                [_] if rack => ExtrudingNozzle::Unknown,
                [only] => ExtrudingNozzle::At(only.actual),
                _ => ExtrudingNozzle::Unreported,
            };
        }
        let active = extruder
            .and_then(|e| e.active_extruder_index())
            .unwrap_or(0);
        let reported = info
            .iter()
            .find(|e| e.id == active)
            .and_then(|e| e.temperatures());
        // Where the flat field is this nozzle's own reading, it stands in for a missing `temp`,
        // and replaces one it is newer than.
        let own_flat = info.len() == 1 && self.flat_nozzle_temper_is_own_reading();
        match reported {
            Some(temps) if !(own_flat && self.flat_nozzle_temper_supersedes_entry()) => {
                ExtrudingNozzle::At(temps.actual)
            }
            None if !own_flat => ExtrudingNozzle::Unknown,
            _ => match self.current_flat_nozzle_temper() {
                Some(flat) => ExtrudingNozzle::At(round_temp(flat)),
                None => ExtrudingNozzle::Unknown,
            },
        }
    }
}

/// The active extruder's temperature as `extrude` judges it, or why there is none.
enum ExtrudingNozzle {
    /// The nozzle's actual temperature, in °C.
    At(u16),
    /// No temperature has been reported that can be tied to a nozzle; `extrude` sends.
    Unreported,
    /// A temperature was reported that can't be read, or extruder entries without one for the
    /// active extruder; `extrude` refuses.
    Unknown,
}
