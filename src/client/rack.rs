//! Hotend rack control (`nozzle_exchange`, `nozzle_holder_ctrl`, `nozzle_info_confirm`,
//! `holder_nozzle_refresh`).
//!
//! Every method here moves the toolhead or the rack, or makes the rack re-read its hotends, and
//! refuses client-side in the states BambuStudio guards against. The commands are single-source
//! (BambuStudio, `DeviceCore/DevNozzleRackCtrl.cpp`), have no capture, and are not ack-correlated:
//! each settles on publish, and the printer's reply is unverified.
//!
//! BambuStudio shows a "the toolhead and hotend rack may move" dialog before every command here
//! except `nozzle_info_confirm`. A caller of these methods owns that warning.
//!
//! The motion guards are **stricter than BambuStudio**, which sends on an unknown rack status and
//! on an unobserved print state: here both must be observed, the print state not busy and the rack
//! status `Idle`. Every motion is also refused while the rack is reading hotends, where BambuStudio
//! checks that only for the rack moves and the read of every hotend. Until `device.holder` has been
//! reported (the H3C, P3C and H2C send it in a `pushall`; ha-bambulab's captures), these methods
//! refuse.
//!
//! **Only what the printer reported on the current connection counts** (#886). The telemetry cache
//! outlives a connection, and the printer may have started a print or moved the rack meanwhile, so
//! the motions refuse until a full status report has arrived on the session they would be sent on.
//! They never redial: with no session, or a broken one, they refuse, and the caller's next poll
//! redials. The way out of that refusal is to poll until
//! [`Telemetry::has_full_report`](crate::client::Telemetry::has_full_report) holds:
//!
//! ```rust,ignore
//! client.poll_telemetry_until(timeout, |t| t.has_full_report()).await?;
//! client.exchange_hotend(RackPosition::Toolhead, RackPosition::Dock(0)).await?;
//! ```

#[cfg(not(feature = "std"))]
use alloc::format;

use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::commands::{
    AbRackPosition, DirectRackPosition, HolderNozzleRefreshRequest, NozzleExchangeRequest,
    NozzleHolderCtrlRequest, NozzleInfoConfirmRequest, RackPosition,
};
use crate::quirks::RACK_NOZZLE_ID_BASE;
use crate::types::control::PrintStatus;
use crate::types::telemetry::{NozzleCollection, NozzleInfo, NozzleTool, RackStatus, WireWord};

use super::hardware::require;
use super::print::AMS_MAIN_STATUS_FILAMENT_CHANGE;
use super::{CommandHandle, PrinterClient};

/// Bit of `device.extruder.state` BambuStudio reads as `IsBusyLoading` (`ExtderSystemParser::ParseV2_0`).
const EXTRUDER_STATE_BUSY_LOADING_BIT: u32 = 19;
/// `nozzle.info` id of the hotend on the main extruder, BambuStudio's `MAIN_EXTRUDER_ID`.
pub(super) const MAIN_EXTRUDER_NOZZLE_ID: u8 = 0;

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
    /// Moves a hotend between the toolhead and a rack dock.
    ///
    /// Leaves the printer's own chamber-temperature check on: when the chamber is too hot to take
    /// a hotend that still has filament at its inlet, the printer can refuse. Use
    /// [`exchange_hotend_skipping_temper_check`](Self::exchange_hotend_skipping_temper_check) to
    /// skip it. BambuStudio's own check before sending (`MachineObject::check_chamber_soft_temp`
    /// compares the chamber with the filament's softening temperature from its slicer presets)
    /// is not reproduced.
    ///
    /// **Unverified on hardware**, and the printer's ack is unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack.
    ///
    /// [`Error::InvalidArgument`] unless exactly one of `from` and `to` is
    /// [`RackPosition::Toolhead`] (BambuStudio sends no other move, and what the firmware does
    /// with one is unknown), or when a [`RackPosition::Dock`] is not a dock of this model's rack.
    ///
    /// [`Error::InvalidState`] until a full status report has arrived on the current connection:
    /// values from an earlier one don't count, and this never redials. Poll until
    /// [`has_full_report()`](crate::client::Telemetry::has_full_report) holds (with
    /// [`poll_telemetry_until()`](Self::poll_telemetry_until), say), then call again. The poll
    /// redials if it has to, and a new connection asks for the report by itself.
    ///
    /// [`Error::InvalidState`] also while the print state this connection reported is busy
    /// (preparing, slicing, running or paused) or missing, unless the rack status it reported is
    /// idle, or while the rack is reading hotends (`device.nozzle.state` reading count above 0; a
    /// missing count passes, an unreadable one doesn't). Only polling updates these. Stricter than BambuStudio, which sends
    /// on an unknown rack status: a rack that never reports `device.holder` can't be moved
    /// here. Whether the printer is upgrading is not modelled, so that guard of BambuStudio's is
    /// not applied.
    pub async fn exchange_hotend(
        &mut self,
        from: RackPosition,
        to: RackPosition,
    ) -> Result<CommandHandle, Error> {
        self.check_hotend_exchange(from, to)?;
        self.dispatch(|seq| NozzleExchangeRequest::new(from, to, seq))
            .await
    }

    /// Moves a hotend like [`exchange_hotend`](Self::exchange_hotend) but sends `temper_check: false`.
    ///
    /// **This skips the printer's chamber-temperature check.** That check keeps the printer from
    /// taking a hotend with filament at its inlet while the chamber is hot enough to soften the
    /// filament. Call this only after the caller has seen the chamber temperature and accepted
    /// the risk; BambuStudio sends it only after the user confirms a warning. Same guards and
    /// errors as `exchange_hotend`.
    pub async fn exchange_hotend_skipping_temper_check(
        &mut self,
        from: RackPosition,
        to: RackPosition,
    ) -> Result<CommandHandle, Error> {
        self.check_hotend_exchange(from, to)?;
        self.dispatch(|seq| NozzleExchangeRequest::new_skipping_temper_check(from, to, seq))
            .await
    }

    /// Moves a directly connected hotend rack (H3C, P3C) up, down or to the centre.
    ///
    /// `Centre` is this rack's home. **Unverified on hardware**, and the printer's ack is
    /// unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack, or the rack's reported type is
    /// not a directly connected one (the H2C's AB rack takes
    /// [`move_ab_rack`](Self::move_ab_rack)).
    ///
    /// [`Error::InvalidState`] until a full status report has arrived on the current connection:
    /// poll until [`has_full_report()`](crate::client::Telemetry::has_full_report) holds, then
    /// call again, as for [`exchange_hotend`](Self::exchange_hotend).
    ///
    /// [`Error::InvalidState`] also while the print state this connection reported is busy or
    /// missing, when the rack type has not been reported (so the meaning of the move is unknown),
    /// unless the rack status this connection reported is idle (stricter than BambuStudio, which
    /// sends on unknown), or while the rack is reading hotends.
    pub async fn move_direct_rack(
        &mut self,
        position: DirectRackPosition,
    ) -> Result<CommandHandle, Error> {
        self.check_rack_holder_move(true)?;
        self.dispatch(|seq| NozzleHolderCtrlRequest::direct(position, seq))
            .await
    }

    /// Moves the H2C's AB hotend rack to row A or row B on top, or home.
    ///
    /// **Unverified on hardware**, and the printer's ack is unverified.
    ///
    /// # Errors
    ///
    /// As [`move_direct_rack`](Self::move_direct_rack), but [`Error::ModelMismatch`] when the
    /// reported rack is directly connected.
    pub async fn move_ab_rack(&mut self, position: AbRackPosition) -> Result<CommandHandle, Error> {
        self.check_rack_holder_move(false)?;
        self.dispatch(|seq| NozzleHolderCtrlRequest::ab(position, seq))
            .await
    }

    /// Confirms the information the printer holds for the hotend in rack dock `dock` (counted from 0).
    ///
    /// Unlike the motion commands this is not gated on print or rack state; BambuStudio does not
    /// gate it. **Unverified on hardware**, and the printer's ack is unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack.
    ///
    /// [`Error::InvalidArgument`] when `dock` is not a dock of this model's rack.
    pub async fn confirm_rack_hotend(&mut self, dock: u8) -> Result<CommandHandle, Error> {
        self.check_rack_present()?;
        self.check_rack_position(RackPosition::Dock(dock))?;
        self.dispatch(|seq| NozzleInfoConfirmRequest::dock(dock, seq))
            .await
    }

    /// Confirms the information the printer holds for every rack hotend.
    ///
    /// Same errors and caveats as [`confirm_rack_hotend`](Self::confirm_rack_hotend).
    pub async fn confirm_all_rack_hotends(&mut self) -> Result<CommandHandle, Error> {
        self.check_rack_present()?;
        self.dispatch(NozzleInfoConfirmRequest::all).await
    }

    /// Makes the rack re-read the hotend in dock `dock` (counted from 0).
    ///
    /// **Unverified on hardware**, and the printer's ack is unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack.
    ///
    /// [`Error::InvalidArgument`] when `dock` is not a dock of this model's rack.
    ///
    /// [`Error::InvalidState`] until a full status report has arrived on the current connection:
    /// poll until [`has_full_report()`](crate::client::Telemetry::has_full_report) holds, then
    /// call again, as for [`exchange_hotend`](Self::exchange_hotend).
    ///
    /// [`Error::InvalidState`] also while the print state this connection reported is busy or
    /// missing, unless the rack status it reported is idle (stricter than BambuStudio, which sends
    /// on unknown), while the rack is already reading hotends (`device.nozzle.state` reading count
    /// above 0; a missing count passes), or when it reported no hotend for that dock, or one that
    /// is absent or not a hotend (BambuStudio's `CrtlRackReadNozzle` check).
    pub async fn refresh_rack_hotend(&mut self, dock: u8) -> Result<CommandHandle, Error> {
        self.check_rack_motion()?;
        self.check_rack_position(RackPosition::Dock(dock))?;
        let is_hotend = self
            .reported_hotends()
            .and_then(|nozzles| {
                let info = nozzles
                    .info
                    .as_deref()?
                    .iter()
                    .find(|info| rack_dock_of(info) == Some(dock))?;
                Some(nozzles.may_be_present(info) && info.tool() == Some(NozzleTool::Hotend))
            })
            .unwrap_or(false);
        if !is_hotend {
            return Err(Error::InvalidState(
                format!("rack dock {dock} has no hotend reported; nothing to refresh").into(),
            ));
        }
        self.dispatch(|seq| HolderNozzleRefreshRequest::dock(dock, seq))
            .await
    }

    /// Makes the rack re-read every hotend.
    ///
    /// Applies BambuStudio's `CtrlCanReadAll`. **Unverified on hardware**, and the printer's ack
    /// is unverified.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] when this model has no hotend rack.
    ///
    /// [`Error::InvalidState`] until a full status report has arrived on the current connection:
    /// poll until [`has_full_report()`](crate::client::Telemetry::has_full_report) holds, then
    /// call again, as for [`exchange_hotend`](Self::exchange_hotend).
    ///
    /// [`Error::InvalidState`] also, going by what this connection reported, while the print state
    /// is busy or missing, unless the rack status is idle (an absent or unknown status is refused
    /// here, as BambuStudio does), unless a hotend is reported on the rack or on the main extruder
    /// (id 0; the H2C's fixed left hotend, id 1, doesn't count), during a filament change
    /// (`ams_status` main status `1`, or `device.extruder.state` bit 19, busy loading), or while
    /// the rack is already reading (`device.nozzle.state` reading count above 0). A missing
    /// `ams_status`, reading count or extruder state passes, as BambuStudio defaults them; a
    /// reading count or extruder state that was sent but can't be read is refused. Not applied:
    /// whether the printer is upgrading, which is not modelled.
    pub async fn refresh_all_rack_hotends(&mut self) -> Result<CommandHandle, Error> {
        self.check_rack_present()?;
        self.check_state_is_current()?;
        self.check_not_printing()?;
        let status = self.rack_status();
        if status != RackStatus::Idle {
            return Err(Error::InvalidState(
                format!("rack status is {status:?}, not Idle; refusing to read every hotend")
                    .into(),
            ));
        }
        let has_hotend = self.reported_hotends().is_some_and(|nozzles| {
            nozzles
                .info
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|info| {
                    (info.is_rack_stored() || info.id == MAIN_EXTRUDER_NOZZLE_ID)
                        && nozzles.may_be_present(info)
                })
        });
        if !has_hotend {
            return Err(Error::InvalidState(
                "no hotend is reported on the rack or the main extruder".into(),
            ));
        }
        if self.ams_main_status() == Some(AMS_MAIN_STATUS_FILAMENT_CHANGE) {
            return Err(filament_change_in_progress());
        }
        let telemetry = self.telemetry();
        let busy_loading = telemetry
            .device()
            .and_then(|device| device.extruder.as_ref())
            .and_then(|extruder| extruder.state)
            // A state left from an earlier connection is a missing one, which passes.
            .filter(|_| {
                telemetry.on_live_session(self.core.mqtt.cache.last_extruder_state_generation)
            });
        match busy_loading {
            Some(WireWord::Unreadable) => {
                return Err(Error::InvalidState(
                    "the extruder state (device.extruder.state) is unreadable, so a filament \
                     change can't be ruled out; refusing to read every hotend"
                        .into(),
                ));
            }
            Some(WireWord::Read(state)) if (state >> EXTRUDER_STATE_BUSY_LOADING_BIT) & 1 != 0 => {
                return Err(filament_change_in_progress());
            }
            _ => {}
        }
        match self.rack_reading() {
            Some(WireWord::Read(0)) | None => {}
            Some(WireWord::Read(_)) => {
                return Err(Error::InvalidState(
                    "the rack is already reading hotends".into(),
                ));
            }
            Some(WireWord::Unreadable) => return Err(unreadable_reading_count()),
        }
        self.dispatch(HolderNozzleRefreshRequest::all).await
    }

    /// Refuses unless this model has a hotend rack.
    fn check_rack_present(&self) -> Result<(), Error> {
        require(self.quirks().has_nozzle_rack(), || {
            "hotend rack control not available on this model".into()
        })
    }

    /// The guards of a `nozzle_exchange`: the motion guards, and one side the toolhead and the other a dock.
    fn check_hotend_exchange(&self, from: RackPosition, to: RackPosition) -> Result<(), Error> {
        self.check_rack_motion()?;
        if (from == RackPosition::Toolhead) == (to == RackPosition::Toolhead) {
            return Err(Error::InvalidArgument(
                format!(
                    "a hotend moves between the toolhead and a rack dock, not from {from:?} to {to:?}"
                )
                .into(),
            ));
        }
        self.check_rack_position(from)?;
        self.check_rack_position(to)
    }

    /// Refuses a [`RackPosition::Dock`] that is not a dock of this model's rack.
    fn check_rack_position(&self, position: RackPosition) -> Result<(), Error> {
        let RackPosition::Dock(dock) = position else {
            return Ok(());
        };
        let in_range = u16::from(RACK_NOZZLE_ID_BASE) + u16::from(dock);
        let valid = self
            .quirks()
            .rack_nozzle_ids()
            .is_some_and(|ids| u8::try_from(in_range).is_ok_and(|id| ids.contains(&id)));
        if valid {
            Ok(())
        } else {
            Err(Error::InvalidArgument(
                format!("rack dock {dock} is not a dock of this model's rack").into(),
            ))
        }
    }

    /// Refuses unless a full status report has arrived on the session the command would be sent on.
    ///
    /// A command that passes is sent on that same session: `dispatch` redials only without one or
    /// on a poisoned one, and both refuse here (#886). Waiting for the full report also makes a
    /// missing reading count or extruder state mean that the printer doesn't send one, not that it
    /// hasn't yet. One that was sent but can't be read is [`WireWord::Unreadable`], which the
    /// guards refuse on.
    fn check_state_is_current(&self) -> Result<(), Error> {
        if self.telemetry().has_full_report() {
            return Ok(());
        }
        Err(Error::InvalidState(
            "no full status report has arrived on the current connection, so an idle printer and \
             rack can't be confirmed; poll telemetry until telemetry().has_full_report() holds, \
             then call again"
                .into(),
        ))
    }

    /// Refuses unless this connection has reported a print state, and it is not busy.
    ///
    /// Stricter than BambuStudio, which treats an unobserved state as not printing.
    fn check_not_printing(&self) -> Result<(), Error> {
        let telemetry = self.telemetry();
        let status = telemetry.print_status().filter(|_| {
            telemetry.on_live_session(self.core.mqtt.cache.last_gcode_state_generation)
        });
        match status {
            Some(PrintStatus::Unknown) | None => Err(Error::InvalidState(
                "no print state has been reported on this connection, so an idle printer can't be \
                 confirmed; call request_pushall and poll telemetry first"
                    .into(),
            )),
            Some(status) if status.is_busy() => Err(Error::InvalidState(
                format!("rack control refused while the printer is busy (print state {status:?})")
                    .into(),
            )),
            Some(_) => Ok(()),
        }
    }

    /// The guards every rack motion command shares: a rack, a full report on this connection, and
    /// in what this connection reported an idle print state, a rack status of `Idle` and no hotend
    /// read in progress.
    ///
    /// Stricter than BambuStudio, which sends on an unknown rack status.
    fn check_rack_motion(&self) -> Result<(), Error> {
        self.check_rack_present()?;
        self.check_state_is_current()?;
        self.check_not_printing()?;
        let status = self.rack_status();
        if status == RackStatus::Unknown {
            return Err(Error::InvalidState(
                "no known rack status has been reported on this connection (device.holder.stat); \
                 call request_pushall and poll telemetry first"
                    .into(),
            ));
        }
        if status != RackStatus::Idle {
            return Err(Error::InvalidState(
                format!("rack status is {status:?}, not Idle; refusing to move it").into(),
            ));
        }
        match self.rack_reading() {
            Some(WireWord::Read(0)) | None => Ok(()),
            Some(WireWord::Read(_)) => Err(Error::InvalidState(
                "the rack is reading hotends; refusing to move it".into(),
            )),
            Some(WireWord::Unreadable) => Err(unreadable_reading_count()),
        }
    }

    /// Refuses a print start while the hotend rack is reading hotends or moving.
    ///
    /// BambuStudio disables Send in both states (`SelectMachineDialog::CheckErrorRackStatus`).
    /// Unlike [`check_rack_motion`](Self::check_rack_motion), and as there, a model without a
    /// rack and a rack that hasn't been reported both pass. So does a value reported on an
    /// earlier connection or on a poisoned session: this runs before the send redials, so
    /// refusing on it would never clear.
    pub(super) fn check_rack_allows_print(&self) -> Result<(), Error> {
        if !self.quirks().has_nozzle_rack() {
            return Ok(());
        }
        match self.rack_reading() {
            Some(WireWord::Read(0)) | None => {}
            Some(WireWord::Read(_)) => {
                return Err(Error::InvalidState(
                    "the rack is reading hotends; refusing to start a print until it has finished"
                        .into(),
                ));
            }
            Some(WireWord::Unreadable) => return Err(unreadable_reading_count()),
        }
        let status = self.rack_status();
        if !matches!(status, RackStatus::Idle | RackStatus::Unknown) {
            return Err(Error::InvalidState(
                format!("rack status is {status:?}; refusing to start a print until it is Idle")
                    .into(),
            ));
        }
        Ok(())
    }

    /// The hotends, `None` unless `device.nozzle.info` was reported on the live session.
    fn reported_hotends(&self) -> Option<&NozzleCollection> {
        let telemetry = self.telemetry();
        if !telemetry.on_live_session(self.core.mqtt.cache.last_nozzle_info_generation) {
            return None;
        }
        telemetry.device().and_then(|device| device.nozzle.as_ref())
    }

    /// The rack's reading count as reported on the live session, `Unreadable` if it can't be read.
    ///
    /// A missing reading count is no read, as BambuStudio defaults it to 0.
    fn rack_reading(&self) -> Option<WireWord> {
        let telemetry = self.telemetry();
        if !telemetry.on_live_session(self.core.mqtt.cache.last_rack_reading_generation) {
            return None;
        }
        let nozzles = telemetry.device()?.nozzle.as_ref()?;
        match nozzles.state? {
            WireWord::Read(_) => nozzles
                .rack_reading_count()
                .map(|count| WireWord::Read(count.into())),
            WireWord::Unreadable => Some(WireWord::Unreadable),
        }
    }

    /// The rack status; [`RackStatus::Unknown`] when none was reported on the live session.
    fn rack_status(&self) -> RackStatus {
        let telemetry = self.telemetry();
        if !telemetry.on_live_session(self.core.mqtt.cache.last_rack_stat_generation) {
            return RackStatus::Unknown;
        }
        telemetry
            .device()
            .and_then(|device| device.holder.as_deref())
            .map_or(RackStatus::Unknown, |holder| holder.status())
    }

    /// The guards of a `nozzle_holder_ctrl` move, and that the rack kind matches `direct`.
    fn check_rack_holder_move(&self, direct: bool) -> Result<(), Error> {
        self.check_rack_motion()?;
        let holder = self
            .telemetry()
            .device()
            .and_then(|device| device.holder.as_deref());
        let Some(holder) = holder.filter(|holder| holder.rack_type().is_some()) else {
            return Err(Error::InvalidState(
                "the rack type has not been reported, so the meaning of a holder move is unknown"
                    .into(),
            ));
        };
        if holder.is_direct_connected() != direct {
            return Err(Error::ModelMismatch(
                if direct {
                    "this rack is not directly connected; use move_ab_rack"
                } else {
                    "this rack is directly connected; use move_direct_rack"
                }
                .into(),
            ));
        }
        Ok(())
    }
}

/// The refusal of a read of every hotend during a filament change.
fn filament_change_in_progress() -> Error {
    Error::InvalidState("a filament change is in progress; refusing to read every hotend".into())
}

/// The refusal for a reading count that was sent but can't be read.
fn unreadable_reading_count() -> Error {
    Error::InvalidState(
        "the rack's reading count (device.nozzle.state) is unreadable, so a hotend read can't be \
         ruled out"
            .into(),
    )
}

/// The rack dock a nozzle entry belongs to: its `addr_id`, else the low nibble of a rack-stored `id`.
fn rack_dock_of(info: &NozzleInfo) -> Option<u8> {
    match info.addr_id {
        Some(addr) => u8::try_from(addr).ok(),
        None => info.is_rack_stored().then_some(info.id & 0xF),
    }
}
