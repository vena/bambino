//! # Drying Cycle Builder
//!
//! [`DryingCycle`] starts an AMS drying cycle without a nine-argument positional call.
//!
//! Most callers want several of the wire command's parameters defaulted (`humidity`,
//! `rotate_tray`, `cooling_temp`, the zone). The builder names each one at the call site and
//! defaults the rest to what BambuStudio itself sends.
//!
//! It also gives [`DryingMaterial`] a seam. The vendor publishes a temperature, a duration and a
//! cooling temperature per material, and on a positional call a caller has to thread those into
//! three of nine slots by hand; [`material`](DryingCycle::material) sets all three from one
//! choice.

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};

use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::{AmsFilamentDryingRequest, DryingParams};
use crate::types::DryingMaterial;
use crate::types::drying::DEFAULT_COMMAND_COOLING_TEMP;
use crate::types::telemetry::{AmsUnit, AmsUnitModel, AmsZone, DryBlockReason};

use super::MqttView;
use super::{CommandHandle, PrinterClient};
use crate::ams::ids::{
    VALID_AMS_IDS_TEXT, is_ams_3h_id, is_ams_3p_id, is_ams_ht_id, is_valid_ams_id,
    normalize_ams_unit_id, wire_ams_id,
};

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
    /// Configures a drying cycle for the unit at `ams_id`, to be sent with
    /// [`send()`](crate::client::DryingCycle::send).
    ///
    /// The way to start drying. Names each parameter at the call site instead of ordering nine
    /// of them, defaults the four most callers don't set, and lets
    /// [`material()`](crate::client::DryingCycle::material) fill temperature, duration and
    /// cooling temperature from one choice:
    ///
    /// ```rust,ignore
    /// client
    ///     .dry(0)
    ///     .material(DryingMaterial::Petg, AmsUnitModel::Ams2Pro)
    ///     .rotate_tray(true)
    ///     .send()
    ///     .await?;
    /// ```
    ///
    /// Nothing is published until [`send()`](crate::client::DryingCycle::send), which is where
    /// every gate runs — host capability, AMS addressing, the external-spool sentinels, the
    /// attached unit's model, and the temperature and duration ranges [REF-AMS-DRYER].
    pub fn dry(
        &mut self,
        ams_id: u8,
    ) -> crate::client::DryingCycle<
        '_,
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
    > {
        crate::client::DryingCycle::new(self, ams_id)
    }

    /// Terminates an active dry-chamber heating cycle on an AMS unit [REF-AMS-DRYER].
    ///
    /// Mirrors BambuStudio's `DevDryer::CtrlStopDrying` (`DevDryer.cpp`) exactly —
    /// every field zeroed/defaulted, only `mode: 0` (`Off`) is meaningful.
    pub async fn stop_drying(&mut self, ams_id: u8) -> Result<CommandHandle, Error> {
        self.mqtt_view().stop_drying(ams_id).await
    }
}

/// A drying cycle being configured, returned by [`PrinterClient::dry`].
///
/// Nothing is sent until [`send()`](Self::send), which runs the same validation the command
/// always did — host capability, unit model, temperature and duration ranges — and publishes.
///
/// ```rust,ignore
/// client
///     .dry(0)
///     .material(DryingMaterial::Petg, AmsUnitModel::Ams2Pro)
///     .rotate_tray(true)
///     .send()
///     .await?;
/// ```
#[must_use = "a drying cycle does nothing until .send() is awaited"]
pub struct DryingCycle<
    'a,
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
> where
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
    client: &'a mut PrinterClient<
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
    >,
    ams_id: u8,
    /// Vendor parameters to fill whatever wasn't set explicitly, with the while-printing flag.
    material: Option<(DryingMaterial, AmsUnitModel)>,
    printing: bool,
    temp: Option<u32>,
    duration_hours: Option<u32>,
    cooling_temp: Option<u32>,
    filament: Option<String>,
    humidity: u32,
    rotate_tray: bool,
    zone_id: u8,
    printer_model_unchecked: bool,
    block_reasons_unchecked: bool,
}

impl<
    'a,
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
    DryingCycle<
        'a,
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
    /// Starts a cycle for the unit at `ams_id`, with vendor defaults for everything optional.
    ///
    /// `temp` and `duration_hours` have no default, and [`send()`](Self::send) rejects a cycle
    /// without them — silently picking one would start a heating cycle nobody asked for. Set
    /// them with [`material()`](Self::material) or explicitly.
    pub(crate) fn new(
        client: &'a mut PrinterClient<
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
        >,
        ams_id: u8,
    ) -> Self {
        Self {
            client,
            ams_id,
            material: None,
            printing: false,
            temp: None,
            duration_hours: None,
            cooling_temp: None,
            filament: None,
            humidity: 0,
            rotate_tray: false,
            zone_id: 0,
            printer_model_unchecked: false,
            block_reasons_unchecked: false,
        }
    }

    /// Uses the vendor's published parameters for `material` on `unit` for temperature,
    /// duration, cooling temperature and the filament name.
    ///
    /// These are defaults, resolved in [`send()`](Self::send): an explicit
    /// [`temp()`](Self::temp), [`duration_hours()`](Self::duration_hours),
    /// [`cooling_temp()`](Self::cooling_temp) or [`filament()`](Self::filament) wins regardless
    /// of call order. Calling this again replaces the material.
    ///
    /// The cooling temperature sent is the material's
    /// [`softening_temp`](DryingMaterial::softening_temp) on `unit`, which is what the wire field
    /// carries (see its doc). The original AMS, the AMS Lite and the external spool have no
    /// published parameters, so temperature and duration stay unset and [`send()`](Self::send)
    /// rejects rather than publishing a guess. The AMS 3P has published values, for the optional
    /// `ht` module that dries its spools, but `send()` refuses the unit.
    ///
    /// `unit` must be the addressed unit's type: `send()` refuses a cycle where it isn't (see
    /// its errors).
    pub fn material(mut self, material: DryingMaterial, unit: AmsUnitModel) -> Self {
        self.material = Some((material, unit));
        self
    }

    /// Reads the material's defaults from the lower while-printing column, which exists because
    /// the AMS sits in the print's thermal envelope.
    ///
    /// Affects only defaults from [`material()`](Self::material), in either call order; explicit
    /// values are sent as set.
    pub fn printing(mut self) -> Self {
        self.printing = true;
        self
    }

    /// Sets the drying temperature in °C, overriding any material default.
    pub fn temp(mut self, temp: u32) -> Self {
        self.temp = Some(temp);
        self
    }

    /// Sets the cycle duration in whole hours, overriding any material default.
    ///
    /// [`send()`](Self::send) refuses one outside [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`].
    pub fn duration_hours(mut self, hours: u32) -> Self {
        self.duration_hours = Some(hours);
        self
    }

    /// Sets the filament type string sent as the wire `dry_filament` field.
    ///
    /// Free-form by design — the wire field is arbitrary text and BambuStudio sends the tray's
    /// own `filament_type`. Use this for a material [`DryingMaterial`] does not name.
    pub fn filament(mut self, filament: &str) -> Self {
        self.filament = Some(filament.to_string());
        self
    }

    /// Sets the target humidity. `0`, the default, means "firmware default / no target".
    pub fn humidity(mut self, humidity: u32) -> Self {
        self.humidity = humidity;
        self
    }

    /// Whether to rotate trays during the cycle. Defaults to `false`.
    pub fn rotate_tray(mut self, rotate: bool) -> Self {
        self.rotate_tray = rotate;
        self
    }

    /// Sets the cooling temperature sent with the command.
    ///
    /// Defaults to the [`material()`](Self::material)'s softening temperature on its unit, else
    /// [`DEFAULT_COMMAND_COOLING_TEMP`], BambuStudio's own fallback.
    pub fn cooling_temp(mut self, cooling_temp: u32) -> Self {
        self.cooling_temp = Some(cooling_temp);
        self
    }

    /// Names the drying zone to start, for a unit that has several (the AMS 3H). Defaults to `0`.
    ///
    /// `0` is what BambuStudio sends for a unit without zones (`m_dry_zone_id.value_or(0)` in
    /// `AMSDryControl.cpp`). On an AMS 3H, [`send()`](Self::send) checks the zone against
    /// the unit's reported `zone_info` and refuses one that does not exist or cannot dry (a zone
    /// dries only with exactly two slots). An AMS 3P runs the same zone check but is then refused
    /// with [`Error::ModelMismatch`], because no temperature range is recorded for it. On any
    /// other unit the value is sent as set.
    pub fn with_zone(mut self, zone_id: u8) -> Self {
        self.zone_id = zone_id;
        self
    }

    /// Sends the cycle even when [`supports_ams_remote_drying()`](crate::client::Telemetry::supports_ams_remote_drying) says that this printer ignores the command.
    ///
    /// Skips that check and no other: the AMS unit's own heater, its temperature range, its zones
    /// and [`material()`](Self::material)'s unit are checked as usual.
    ///
    /// **Don't add this casually.** It is for finding out whether a refused printer dries after
    /// all (the X1C, #809). Such a printer answers `success` whether it dries or not, so watch the
    /// unit's [`dry_status`](AmsUnit::dry_status) and whether `dry_time` counts down, and be ready
    /// to call [`stop_drying`](PrinterClient::stop_drying). `bambino-cli control <IP> <SERIAL> ams
    /// dry-test` does all of that.
    pub fn printer_model_unchecked(mut self) -> Self {
        self.printer_model_unchecked = true;
        self
    }

    /// Sends the cycle even when the unit reports a reason it won't dry.
    ///
    /// Skips that check and no other. The firmware is expected to ignore such a start, so this is
    /// for testing that (`bambino-cli control <IP> <SERIAL> ams dry-test`), or for a cached reason
    /// known to be out of date. Check
    /// [`drying_start_result`](AmsUnit::drying_start_result) afterwards.
    pub fn block_reasons_unchecked(mut self) -> Self {
        self.block_reasons_unchecked = true;
        self
    }

    /// The reason not to send a start for `zone_id`: the unit's own, or for a zoned unit the zone's.
    fn block_reason(unit: &AmsUnit, zoned: bool, zone_id: u8) -> Option<DryBlockReason> {
        let mut reasons = unit.dry_block_reasons().unwrap_or_default();
        if zoned {
            let zones = unit.zone_info.as_deref().unwrap_or_default();
            let zone = zones.iter().find(|zone| zone.zone_id == Some(zone_id));
            reasons.extend(
                zone.and_then(AmsZone::dry_block_reasons)
                    .unwrap_or_default(),
            );
        }
        DryBlockReason::primary(&reasons)
    }

    /// Refuses a cycle on a zoned unit (AMS 3H, AMS 3P) whose zone cannot be shown to dry.
    ///
    /// Fails safe when the unit's `zone_info` has not been reported: a zone id cannot be checked
    /// against zones nobody has seen.
    fn check_zone(zone_id: u8, unit: Option<&AmsUnit>) -> Result<(), Error> {
        let Some(zones) = unit
            .and_then(|unit| unit.zone_info.as_deref())
            .filter(|zones| !zones.is_empty())
        else {
            return Err(Error::ModelMismatch(
                "AMS drying zones have not been reported yet — poll telemetry before drying on an AMS 3H or AMS 3P"
                    .into(),
            ));
        };
        let zone = zones
            .iter()
            .find(|zone| zone.zone_id == Some(zone_id))
            .ok_or_else(|| {
                Error::InvalidArgument(
                    format!("drying cycle: the unit has no drying zone {zone_id}").into(),
                )
            })?;
        if !zone.supports_drying() {
            return Err(Error::ModelMismatch(
                format!(
                    "drying zone {zone_id} cannot dry — a zone needs exactly two slots, this one has {}",
                    zone.zone_slots.len()
                )
                .into(),
            ));
        }
        Ok(())
    }

    /// Whether a unit of type `model` can sit at `ams_id`, going by the id blocks alone.
    fn address_allows(ams_id: u8, model: AmsUnitModel) -> bool {
        if is_ams_ht_id(ams_id) {
            model == AmsUnitModel::AmsHt
        } else if is_ams_3h_id(ams_id) {
            model == AmsUnitModel::Ams3H
        } else if is_ams_3p_id(ams_id) {
            model == AmsUnitModel::Ams3P
        } else {
            matches!(
                model,
                AmsUnitModel::Ams | AmsUnitModel::AmsLite | AmsUnitModel::Ams2Pro
            )
        }
    }

    /// Validates and publishes the cycle, returning the published command's [`CommandHandle`] [REF-AMS-DRYER].
    ///
    /// Every gate lives here — this is the only path that publishes `ams_filament_drying`, so it
    /// is the only place a future check has to be added.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when no temperature or duration was set. These deliberately
    /// have no default: silently picking one would start a real heating cycle the caller never
    /// asked for. Set them with [`material()`](Self::material) or explicitly.
    ///
    /// [`Error::ModelMismatch`] on a host where
    /// [`supports_ams_remote_drying()`](crate::client::Telemetry::supports_ams_remote_drying) is `false` —
    /// the printer's own `fun2` bit 5 where it reported one, else the model's rule: never on
    /// A1/A1 Mini, P1P/P1S or X1/X1C, and below the minimum firmware on
    /// H2D/H2D Pro/H2S/H2C/H3C/P2S/P3C/X2D. Such
    /// firmware acks this command `result: success` and silently discards it rather than driving
    /// the AMS heater. [`printer_model_unchecked()`](Self::printer_model_unchecked) skips this
    /// check only.
    ///
    /// [`Error::ModelMismatch`] also when the addressed unit has no drying chamber — an
    /// external-spool sentinel (`254`/`255`), an AMS Lite on an A2L (`6`/`16`, an id only that
    /// heaterless unit takes), or a cached [`AmsUnitModel`] whose
    /// [`supports_drying`](AmsUnitModel::supports_drying) is `false`.
    /// These are two independent gates on purpose, matching the pair BambuStudio writes out
    /// longhand at `Widgets/AMSControl.cpp`: the printer must act on the command *and* the
    /// attached box must have a heater.
    ///
    /// [`Error::InvalidArgument`] for an `ams_id` outside the documented address space.
    ///
    /// [`Error::InvalidArgument`] when [`material()`](Self::material) named a unit other than the
    /// one addressed, even if every value was also set explicitly: the published parameters
    /// differ per unit, and one unit's can exceed another's heat-distortion temperature. The
    /// cached unit's type decides; where none is reported, only what `ams_id` rules out is
    /// refused (`0..=3` can't be an AMS-HT or a rack unit, `128..=135` is only an AMS-HT).
    ///
    /// On an AMS 3H or AMS 3P, whose type alone does not settle drying, the cached unit decides:
    /// [`Error::ModelMismatch`] when its `zone_info` has not been reported yet (this includes an
    /// unobserved unit `32` or `33`), or when the [`with_zone()`](Self::with_zone) zone cannot dry;
    /// [`Error::InvalidArgument`] when no reported zone has that id. An AMS 3H then has its
    /// temperature checked against `45..=85` (`AMS_DRY_TEMP_MIN..=AMS_3H_DRY_TEMP_MAX`). An AMS 3P
    /// has no recorded range, so once the zone check passes it is refused with
    /// [`Error::ModelMismatch`] rather than sent an unbounded heater target.
    ///
    /// [`Error::InvalidArgument`] when the temperature falls outside the unit's
    /// [`dry_temp_range`](AmsUnitModel::dry_temp_range). **Both bounds are rejected, not
    /// clamped**: BambuStudio refuses a temperature below the floor exactly as it refuses one
    /// above the ceiling (`AMSDryControl.cpp`), and silently rewriting a caller's value
    /// would start a heating cycle they did not ask for.
    ///
    /// [`Error::InvalidArgument`] when the duration falls outside
    /// [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`], rejected rather than clamped for the same
    /// reason.
    ///
    /// [`Error::DryingBlocked`] when the cached unit, or on an AMS 3H the zone being started,
    /// reports a reason it won't dry ([`dry_block_reasons`](AmsUnit::dry_block_reasons)): the
    /// firmware ignores such a start without saying so. It is checked last, so a permanent refusal
    /// is reported before one that may clear. An empty list, or none (P1 firmware sends none), lets
    /// the start through. **A cached reason stays until the printer sends a new list**, so one that
    /// has cleared keeps refusing until then; ask for a full report with
    /// [`request_pushall()`](PrinterClient::request_pushall) if that seems to be the case.
    /// [`block_reasons_unchecked()`](Self::block_reasons_unchecked) skips this check only.
    ///
    /// A returned handle, and the printer's `success`, still don't show that the unit dries. Check
    /// [`AmsUnit::drying_start_result`] on the reports that follow.
    ///
    /// The unit-model gate reads the **cached** AMS snapshot, so a unit this client has never
    /// observed passes through — the rule [`skip_objects`](PrinterClient::skip_objects)
    /// established, and for the same reason: an idle printer's incremental pushes frequently
    /// carry no `ams` block at all, and refusing there would break a caller that connects and
    /// commands without polling. Call [`poll_telemetry()`](PrinterClient::poll_telemetry) first
    /// to arm it. When the unit is unobserved the temperature range falls back to the
    /// `ams_id`-derived ceiling, the best guess the address alone supports.
    ///
    /// A temperature above the filament's heat-distortion temperature on the addressed unit
    /// ([`DryingMaterial::heat_distortion_temp`], for a filament string
    /// [`DryingMaterial::from_filament_type`] recognizes) is sent as asked but logged with
    /// `log::warn!`. BambuStudio refuses such a cycle on a loaded tray; here an explicit
    /// [`temp()`](Self::temp) is the caller's call. [`material()`](Self::material) never picks
    /// one for the unit it names, and a unit other than the addressed one is refused as above.
    pub async fn send(self) -> Result<CommandHandle, Error> {
        let material = self.material;
        let default = |pick: fn(DryingMaterial, AmsUnitModel, bool) -> Option<u32>| {
            self.material
                .and_then(|(material, unit)| pick(material, unit, self.printing))
        };
        let temp = self
            .temp
            .or_else(|| default(DryingMaterial::default_temp))
            .filter(|&t| t != 0)
            .ok_or_else(|| {
                Error::InvalidArgument(
                    "drying temperature not set — call .material(..) or .temp(..)".into(),
                )
            })?;
        let duration_hours = self
            .duration_hours
            .or_else(|| default(DryingMaterial::default_duration_hours))
            .ok_or_else(|| {
                Error::InvalidArgument(
                    "drying duration not set — call .material(..) or .duration_hours(..)".into(),
                )
            })?;
        let cooling_temp = self
            .cooling_temp
            .or_else(|| material.and_then(|(material, unit)| material.softening_temp(unit)))
            // BambuStudio's own fallback when a tray's filament resolves to no preset
            // (`AMSDryControl.cpp`), not a zero.
            .unwrap_or(DEFAULT_COMMAND_COOLING_TEMP);
        let filament = self
            .filament
            .or_else(|| material.map(|(m, _)| m.wire_name().to_string()))
            .unwrap_or_default();

        if !self.client.telemetry().supports_ams_remote_drying() {
            if !self.printer_model_unchecked {
                return Err(Error::ModelMismatch(
                "AMS drying is screen-only on this host printer — firmware acks this command but does not act on it".into(),
                ));
            }
            log::warn!(
                "sending AMS drying to a printer known to ignore it (printer_model_unchecked)"
            );
        }
        if !is_valid_ams_id(self.ams_id) {
            return Err(Error::InvalidArgument(
                format!(
                    "drying cycle: ams_id {} is not an AMS unit ({VALID_AMS_IDS_TEXT})",
                    self.ams_id
                )
                .into(),
            ));
        }
        // An external spool is a holder on a bracket, not a box with a heater — the one place
        // the address *does* settle the capability, since 254/255 never appear in the `ams`
        // array for the cached lookup below to find.
        if crate::ams::ids::is_external_spool_id(self.ams_id) {
            return Err(Error::ModelMismatch(
                "external spool has no drying chamber — drying needs an AMS 2 Pro or AMS-HT".into(),
            ));
        }
        // Same for an AMS Lite on an A2L: `6`/`16` is never any other unit, so the address alone
        // settles it before telemetry has named the unit.
        if crate::ams::ids::is_ams_lite_on_a2l_id(self.ams_id) {
            return Err(Error::ModelMismatch(
                "AMS Lite has no drying chamber — drying needs an AMS 2 Pro or AMS-HT".into(),
            ));
        }

        let unit = self
            .client
            .telemetry()
            .ams()
            .and_then(|ams| ams.unit(normalize_ams_unit_id(self.ams_id)));
        let unit_model = unit.and_then(AmsUnit::unit_model);
        let named = self.material.map(|(_, named)| named);
        if let (Some(named), Some(reported)) = (named, unit_model)
            && named != reported
        {
            return Err(Error::InvalidArgument(
                format!(
                    "drying cycle: material() names {named:?}, but unit {} is {reported:?}",
                    self.ams_id
                )
                .into(),
            ));
        }
        // A zoned unit (AMS 3H, AMS 3P) dries per zone, so the type alone does not settle it:
        // the cached unit's own `supports_drying()` and its zones do. Their ids are as
        // unambiguous as the AMS Lite's, so an unobserved unit 32 or 33 is gated here too rather
        // than passed through — a zone cannot be checked without its zones.
        let zoned = matches!(unit_model, Some(AmsUnitModel::Ams3H | AmsUnitModel::Ams3P))
            || is_ams_3h_id(self.ams_id)
            || is_ams_3p_id(self.ams_id);
        if zoned {
            Self::check_zone(self.zone_id, unit)?;
        } else if let Some(model) = unit_model
            && !model.supports_drying()
        {
            return Err(Error::ModelMismatch(
                "attached AMS unit has no drying chamber — only the AMS 2 Pro and AMS-HT can dry"
                    .into(),
            ));
        }

        // With no reported type, the address is all there is to hold `material()`'s unit against.
        // After the zone gate, so an unobserved unit 32 or 33 is still told its zones are missing.
        if let (Some(named), None) = (named, unit_model)
            && !Self::address_allows(self.ams_id, named)
        {
            return Err(Error::InvalidArgument(
                format!(
                    "drying cycle: material() names {named:?}, which ams_id {} can't be",
                    self.ams_id
                )
                .into(),
            ));
        }

        // `dry_temp_range()` is the authority when the unit is known. Unobserved, assume the
        // dryer the address implies — wrong for an original AMS or an AMS Lite at `0..=3`, but
        // that is exactly the case the gate above cannot rule on either. A zoned unit has passed
        // `check_zone`, so it is cached and its type is known (unit 32 is the AMS 3H, 33 the AMS 3P).
        // A unit with no recorded range (AMS 3P) is refused rather than sent an unbounded heater
        // target.
        let assumed_model = unit_model.unwrap_or(if is_ams_3h_id(self.ams_id) {
            AmsUnitModel::Ams3H
        } else if is_ams_3p_id(self.ams_id) {
            AmsUnitModel::Ams3P
        } else if is_ams_ht_id(self.ams_id) {
            AmsUnitModel::AmsHt
        } else {
            AmsUnitModel::Ams2Pro
        });
        let (min_temp, max_temp) = assumed_model.dry_temp_range().ok_or_else(|| {
            Error::ModelMismatch(
                "attached AMS unit has no drying chamber, or no recorded drying temperature range"
                    .into(),
            )
        })?;
        if temp < min_temp || temp > max_temp {
            return Err(Error::InvalidArgument(
                format!(
                    "AMS dry temperature {temp}°C outside this unit's {min_temp}-{max_temp}°C range"
                )
                .into(),
            ));
        }
        let (min_hours, max_hours) = AmsUnitModel::DRY_DURATION_HOURS_RANGE;
        if duration_hours < min_hours || duration_hours > max_hours {
            return Err(Error::InvalidArgument(
                format!(
                    "AMS dry duration {duration_hours} h outside the {min_hours}-{max_hours} h range"
                )
                .into(),
            ));
        }
        if let Some(reason) = unit.and_then(|u| Self::block_reason(u, zoned, self.zone_id)) {
            if !self.block_reasons_unchecked {
                return Err(Error::DryingBlocked(reason));
            }
            log::warn!(
                "sending AMS drying to a unit that says it won't dry: {reason} (block_reasons_unchecked)"
            );
        }
        if let Some(hdt) = DryingMaterial::from_filament_type(&filament)
            .and_then(|m| m.heat_distortion_temp(assumed_model))
            && temp > hdt
        {
            log::warn!(
                "AMS dry temperature {temp}°C exceeds {}'s heat-distortion temperature {hdt}°C — \
                 BambuStudio refuses this on a loaded tray; sending as requested",
                filament
            );
        }

        let params = DryingParams {
            filament,
            temp,
            duration_hours,
            humidity: self.humidity,
            rotate_tray: self.rotate_tray,
            cooling_temp,
            zone_id: self.zone_id,
        };
        let ams_id = i32::from(wire_ams_id(self.ams_id));
        self.client
            .dispatch(|seq| AmsFilamentDryingRequest::start(ams_id, params.clone(), seq))
            .await
    }
}

impl<MqttRawIO, MqttTls, MqttFactory, Timer> MqttView<'_, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
{
    /// Same as [`PrinterClient::stop_drying`](super::PrinterClient::stop_drying).
    pub async fn stop_drying(&mut self, ams_id: u8) -> Result<CommandHandle, Error> {
        if !is_valid_ams_id(ams_id) {
            return Err(Error::InvalidArgument(
                format!("stop_drying: ams_id {ams_id} is not an AMS unit ({VALID_AMS_IDS_TEXT})")
                    .into(),
            ));
        }
        let ams_id = i32::from(wire_ams_id(ams_id));
        self.dispatch(|seq| AmsFilamentDryingRequest::stop(ams_id, seq))
            .await
    }
}
