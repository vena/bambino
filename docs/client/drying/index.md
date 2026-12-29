*[bambino](../../index.md) / [client](../index.md) / [drying](index.md)*

---

# Module `drying`

# Drying Cycle Builder

[`DryingCycle`](#dryingcycle) starts an AMS drying cycle without a nine-argument positional call.

Most callers want several of the wire command's parameters defaulted (`humidity`,
`rotate_tray`, `cooling_temp`, the zone). The builder names each one at the call site and
defaults the rest to what BambuStudio itself sends.

It also gives [`DryingMaterial`](../../types/drying/index.md#dryingmaterial) a seam. The vendor publishes a temperature, a duration and a
cooling temperature per material, and on a positional call a caller has to thread those into
three of nine slots by hand; [`material`](#dryingcycle) sets all three from one
choice.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`DryingCycle`](#dryingcycle) | struct | A drying cycle being configured, returned by [`PrinterClient::dry`](../index.md#printerclient). |

## Types

### `DryingCycle<'a, MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>`

```rust
struct DryingCycle<'a, MqttRawIO, MqttTls, MqttFactory, Timer, FtpsRawIO, FtpsTls, FtpsFactory, CameraRawIO, CameraTls, CameraFactory>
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
    CameraFactory: RawStreamFactory<CameraRawIO> {
    // [REDACTED: Private Fields]
}
```

A drying cycle being configured, returned by [`PrinterClient::dry`](../index.md#printerclient).

Nothing is sent until [`send()`](#dryingcycle), which runs the same validation the command
always did — host capability, unit model, temperature and duration ranges — and publishes.

```rust,ignore
client
    .dry(0)
    .material(DryingMaterial::Petg, AmsUnitModel::Ams2Pro)
    .rotate_tray(true)
    .send()
    .await?;
```

#### Implementations

- <span id="dryingcycle-material"></span>`fn material(self, material: DryingMaterial, unit: AmsUnitModel) -> Self` — [`DryingMaterial`](../../types/drying/index.md#dryingmaterial), [`AmsUnitModel`](../../types/telemetry/ams/index.md#amsunitmodel)

  Uses the vendor's published parameters for `material` on `unit` for temperature,
  duration, cooling temperature and the filament name.

  These are defaults, resolved in [`send()`](#dryingcycle): an explicit
  [`temp()`](#dryingcycle), [`duration_hours()`](#dryingcycle),
  [`cooling_temp()`](#dryingcycle) or [`filament()`](#dryingcycle) wins regardless
  of call order. Calling this again replaces the material.

  The cooling temperature sent is the material's
  [`softening_temp`](../../types/drying/index.md#dryingmaterial) on `unit`, which is what the wire field
  carries (see its doc). The original AMS, the AMS Lite and the external spool have no
  published parameters, so temperature and duration stay unset and [`send()`](#dryingcycle)
  rejects rather than publishing a guess. The AMS 3P has published values, for the optional
  `ht` module that dries its spools, but `send()` refuses the unit.

  `unit` must be the addressed unit's type: `send()` refuses a cycle where it isn't (see
  its errors).

- <span id="dryingcycle-printing"></span>`fn printing(self) -> Self`

  Reads the material's defaults from the lower while-printing column, which exists because
  the AMS sits in the print's thermal envelope.

  Affects only defaults from [`material()`](#dryingcycle), in either call order; explicit
  values are sent as set.

- <span id="dryingcycle-temp"></span>`fn temp(self, temp: u32) -> Self`

  Sets the drying temperature in °C, overriding any material default.

- <span id="dryingcycle-duration-hours"></span>`fn duration_hours(self, hours: u32) -> Self`

  Sets the cycle duration in whole hours, overriding any material default.

  [`send()`](#dryingcycle) refuses one outside [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`](../../types/telemetry/ams/index.md#amsunitmodel).

- <span id="dryingcycle-filament"></span>`fn filament(self, filament: &str) -> Self`

  Sets the filament type string sent as the wire `dry_filament` field.

  Free-form by design — the wire field is arbitrary text and BambuStudio sends the tray's
  own `filament_type`. Use this for a material [`DryingMaterial`](../../types/drying/index.md#dryingmaterial) does not name.

- <span id="dryingcycle-humidity"></span>`fn humidity(self, humidity: u32) -> Self`

  Sets the target humidity. `0`, the default, means "firmware default / no target".

- <span id="dryingcycle-rotate-tray"></span>`fn rotate_tray(self, rotate: bool) -> Self`

  Whether to rotate trays during the cycle. Defaults to `false`.

- <span id="dryingcycle-cooling-temp"></span>`fn cooling_temp(self, cooling_temp: u32) -> Self`

  Sets the cooling temperature sent with the command.

  Defaults to the [`material()`](#dryingcycle)'s softening temperature on its unit, else
  [`DEFAULT_COMMAND_COOLING_TEMP`](../../types/drying/index.md#default-command-cooling-temp), BambuStudio's own fallback.

- <span id="dryingcycle-with-zone"></span>`fn with_zone(self, zone_id: u8) -> Self`

  Names the drying zone to start, for a unit that has several (the AMS 3H). Defaults to `0`.

  `0` is what BambuStudio sends for a unit without zones (`m_dry_zone_id.value_or(0)` in
  `AMSDryControl.cpp`). On an AMS 3H, [`send()`](#dryingcycle) checks the zone against
  the unit's reported `zone_info` and refuses one that does not exist or cannot dry (a zone
  dries only with exactly two slots). An AMS 3P runs the same zone check but is then refused
  with [`Error::ModelMismatch`](../../error/index.md#error), because no temperature range is recorded for it. On any
  other unit the value is sent as set.

- <span id="dryingcycle-printer-model-unchecked"></span>`fn printer_model_unchecked(self) -> Self`

  Sends the cycle even when `supports_ams_remote_drying()` says that this printer ignores the command.

  Skips that check and no other: the AMS unit's own heater, its temperature range, its zones
  and [`material()`](#dryingcycle)'s unit are checked as usual.

  **Don't add this casually.** It is for finding out whether a refused printer dries after
  all (the X1C, #809). Such a printer answers `success` whether it dries or not, so watch the
  unit's [`dry_status`](../../types/telemetry/ams/index.md#amsunit) and whether `dry_time` counts down, and be ready
  to call [`stop_drying`](../index.md#printerclient). `bambino-cli control <IP> <SERIAL> ams
  dry-test` does all of that.

- <span id="dryingcycle-block-reasons-unchecked"></span>`fn block_reasons_unchecked(self) -> Self`

  Sends the cycle even when the unit reports a reason it won't dry.

  Skips that check and no other. The firmware is expected to ignore such a start, so this is
  for testing that (`bambino-cli control <IP> <SERIAL> ams dry-test`), or for a cached reason
  known to be out of date. Check
  [`drying_start_result`](../../types/telemetry/ams/index.md#amsunit) afterwards.

- <span id="dryingcycle-send"></span>`async fn send(self) -> Result<CommandHandle, Error>` — [`CommandHandle`](../command/index.md#commandhandle), [`Error`](../../error/index.md#error)

  Validates and publishes the cycle, returning the published command's [`CommandHandle`](../command/index.md#commandhandle) [REF-AMS-DRYER].

  Every gate lives here — this is the only path that publishes `ams_filament_drying`, so it
  is the only place a future check has to be added.

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) when no temperature or duration was set. These deliberately
  have no default: silently picking one would start a real heating cycle the caller never
  asked for. Set them with [`material()`](#dryingcycle) or explicitly.

  [`Error::ModelMismatch`](../../error/index.md#error) on a host where
  `supports_ams_remote_drying()` is `false` —
  the printer's own `fun2` bit 5 where it reported one, else the model's rule: never on
  A1/A1 Mini, P1P/P1S or X1/X1C, and below the minimum firmware on
  H2D/H2D Pro/H2S/H2C/H3C/P2S/P3C/X2D. Such
  firmware acks this command `result: success` and silently discards it rather than driving
  the AMS heater. [`printer_model_unchecked()`](#dryingcycle) skips this
  check only.

  [`Error::ModelMismatch`](../../error/index.md#error) also when the addressed unit has no drying chamber — an
  external-spool sentinel (`254`/`255`), an AMS Lite on an A2L (`6`/`16`, an id only that
  heaterless unit takes), or a cached [`AmsUnitModel`](../../types/telemetry/ams/index.md#amsunitmodel) whose
  [`supports_drying`](../../types/telemetry/ams/index.md#amsunitmodel) is `false`.
  These are two independent gates on purpose, matching the pair BambuStudio writes out
  longhand at `Widgets/AMSControl.cpp`: the printer must act on the command *and* the
  attached box must have a heater.

  [`Error::InvalidArgument`](../../error/index.md#error) for an `ams_id` outside the documented address space.

  [`Error::InvalidArgument`](../../error/index.md#error) when [`material()`](#dryingcycle) named a unit other than the
  one addressed, even if every value was also set explicitly: the published parameters
  differ per unit, and one unit's can exceed another's heat-distortion temperature. The
  cached unit's type decides; where none is reported, only what `ams_id` rules out is
  refused (`0..=3` can't be an AMS-HT or a rack unit, `128..=135` is only an AMS-HT).

  On an AMS 3H or AMS 3P, whose type alone does not settle drying, the cached unit decides:
  [`Error::ModelMismatch`](../../error/index.md#error) when its `zone_info` has not been reported yet (this includes an
  unobserved unit `32` or `33`), or when the [`with_zone()`](#dryingcycle) zone cannot dry;
  [`Error::InvalidArgument`](../../error/index.md#error) when no reported zone has that id. An AMS 3H then has its
  temperature checked against `45..=85` (`AMS_DRY_TEMP_MIN..=AMS_3H_DRY_TEMP_MAX`). An AMS 3P
  has no recorded range, so once the zone check passes it is refused with
  [`Error::ModelMismatch`](../../error/index.md#error) rather than sent an unbounded heater target.

  [`Error::InvalidArgument`](../../error/index.md#error) when the temperature falls outside the unit's
  [`dry_temp_range`](../../types/telemetry/ams/index.md#amsunitmodel). **Both bounds are rejected, not
  clamped**: BambuStudio refuses a temperature below the floor exactly as it refuses one
  above the ceiling (`AMSDryControl.cpp`), and silently rewriting a caller's value
  would start a heating cycle they did not ask for.

  [`Error::InvalidArgument`](../../error/index.md#error) when the duration falls outside
  [`AmsUnitModel::DRY_DURATION_HOURS_RANGE`](../../types/telemetry/ams/index.md#amsunitmodel), rejected rather than clamped for the same
  reason.

  [`Error::DryingBlocked`](../../error/index.md#error) when the cached unit, or on an AMS 3H the zone being started,
  reports a reason it won't dry ([`dry_block_reasons`](../../types/telemetry/ams/index.md#amsunit)): the
  firmware ignores such a start without saying so. It is checked last, so a permanent refusal
  is reported before one that may clear. An empty list, or none (P1 firmware sends none), lets
  the start through. **A cached reason stays until the printer sends a new list**, so one that
  has cleared keeps refusing until then; ask for a full report with
  [`request_pushall()`](../index.md#printerclient) if that seems to be the case.
  [`block_reasons_unchecked()`](#dryingcycle) skips this check only.

  A returned handle, and the printer's `success`, still don't show that the unit dries. Check
  [`AmsUnit::drying_start_result`](../../types/telemetry/ams/index.md#amsunit) on the reports that follow.

  The unit-model gate reads the **cached** AMS snapshot, so a unit this client has never
  observed passes through — the rule [`skip_objects`](../index.md#printerclient)
  established, and for the same reason: an idle printer's incremental pushes frequently
  carry no `ams` block at all, and refusing there would break a caller that connects and
  commands without polling. Call [`poll_telemetry()`](../index.md#printerclient) first
  to arm it. When the unit is unobserved the temperature range falls back to the
  `ams_id`-derived ceiling, the best guess the address alone supports.

  A temperature above the filament's heat-distortion temperature on the addressed unit
  ([`DryingMaterial::heat_distortion_temp`](../../types/drying/index.md#dryingmaterial), for a filament string
  [`DryingMaterial::from_filament_type`](../../types/drying/index.md#dryingmaterial) recognizes) is sent as asked but logged with
  `log::warn!`. BambuStudio refuses such a cycle on a loaded tray; here an explicit
  [`temp()`](#dryingcycle) is the caller's call. [`material()`](#dryingcycle) never picks
  one for the unit it names, and a unit other than the addressed one is refused as above.

#### Trait Implementations

