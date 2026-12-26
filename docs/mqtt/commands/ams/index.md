*[bambino](../../../index.md) / [mqtt](../../index.md) / [commands](../index.md) / [ams](index.md)*

---

# Module `ams`

AMS-related MQTT command payloads (filament change, drying, RFID scan, settings).

## Contents

- [Types](#types)
  - [`AmsChangeFilamentPayload`](#amschangefilamentpayload)
  - [`AmsControlPayload`](#amscontrolpayload)
  - [`AmsFilamentDryingPayload`](#amsfilamentdryingpayload)
  - [`AmsFilamentSettingPayload`](#amsfilamentsettingpayload)
  - [`AmsGetRfidPayload`](#amsgetrfidpayload)
  - [`AmsGetSlotsRfidPayload`](#amsgetslotsrfidpayload)
  - [`AmsUserSettingPayload`](#amsusersettingpayload)
  - [`ChangeTemps`](#changetemps)
  - [`DryingParams`](#dryingparams)
  - [`FilamentSpec`](#filamentspec)
  - [`MultiSlotAmsChangeFilamentPayload`](#multislotamschangefilamentpayload)
  - [`MultiSlotChangeEntry`](#multislotchangeentry)
  - [`RefillBlocked`](#refillblocked)
  - [`RefillPayload`](#refillpayload)
  - [`RefillQueryResult`](#refillqueryresult)
  - [`RefillQuerySlot`](#refillqueryslot)
  - [`RefillReply`](#refillreply)
  - [`RefillResponse`](#refillresponse)
  - [`SetFilamentWeightPayload`](#setfilamentweightpayload)
  - [`TrayFilamentDetails`](#trayfilamentdetails)
  - [`AmsControlOp`](#amscontrolop)
  - [`AmsUserOption`](#amsuseroption)
  - [`RefillBlockCode`](#refillblockcode)
  - [`RefillBlockLevel`](#refillblocklevel)
  - [`RefillPos`](#refillpos)
  - [`RefillResult`](#refillresult)
  - [`AmsChangeFilamentRequest`](#amschangefilamentrequest)
  - [`AmsControlRequest`](#amscontrolrequest)
  - [`AmsFilamentDryingRequest`](#amsfilamentdryingrequest)
  - [`AmsFilamentSettingRequest`](#amsfilamentsettingrequest)
  - [`AmsGetRfidRequest`](#amsgetrfidrequest)
  - [`AmsGetSlotsRfidRequest`](#amsgetslotsrfidrequest)
  - [`AmsUserSettingRequest`](#amsusersettingrequest)
  - [`MultiSlotAmsChangeFilamentRequest`](#multislotamschangefilamentrequest)
  - [`RefillRequest`](#refillrequest)
  - [`SetFilamentWeightRequest`](#setfilamentweightrequest)
- [Constants](#constants)
  - [`FILAMENT_WEIGHT_MAX_GRAMS`](#filament-weight-max-grams)
  - [`FILAMENT_WEIGHT_MIN_GRAMS`](#filament-weight-min-grams)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`AmsChangeFilamentPayload`](#amschangefilamentpayload) | struct | Triggers filament load or unload sequences on physical AMS units or virtual external spools [REF-AMS-MAP]. |
| [`AmsControlPayload`](#amscontrolpayload) | struct | Payload of `ams_control`: one operation on a filament load or change. |
| [`AmsFilamentDryingPayload`](#amsfilamentdryingpayload) | struct | Initiates or terminates dry-chamber heating cycles on AMS 2 Pro and AMS-HT units [REF-AMS-DRYER]. |
| [`AmsFilamentSettingPayload`](#amsfilamentsettingpayload) | struct | Overwrites physical attributes or custom slicer presets assigned to a specific tray. |
| [`AmsGetRfidPayload`](#amsgetrfidpayload) | struct | Triggers physical filament feeder movement to scan proprietary RFID tag properties. |
| [`AmsGetSlotsRfidPayload`](#amsgetslotsrfidpayload) | struct | Asks an AMS unit to read the RFID tags of all its slots, or to say whether a read is needed. |
| [`AmsUserSettingPayload`](#amsusersettingpayload) | struct | Sets the AMS-wide RFID-read and remaining-capacity options. |
| [`ChangeTemps`](#changetemps) | struct | The nozzle temperatures an `ams_change_filament` carries, °C; `-1` lets the firmware decide. |
| [`DryingParams`](#dryingparams) | struct | Everything a drying-cycle start carries besides the unit and the mode. |
| [`FilamentSpec`](#filamentspec) | struct | The description an `ams_filament_setting` can't do without. |
| [`MultiSlotAmsChangeFilamentPayload`](#multislotamschangefilamentpayload) | struct | Loads or unloads several AMS slots in one `multi_slot_ams_change_filament` command. |
| [`MultiSlotChangeEntry`](#multislotchangeentry) | struct | One slot of a [`MultiSlotAmsChangeFilamentRequest`](#multislotamschangefilamentrequest)'s `request_array`. |
| [`RefillBlocked`](#refillblocked) | struct | One entry of a query reply's `blocked` array. |
| [`RefillPayload`](#refillpayload) | struct | Reads or edits the AMS refill groups, whichever the `refill_command` selects. |
| [`RefillQueryResult`](#refillqueryresult) | struct | What a query or query-next reply says, decoded. |
| [`RefillQuerySlot`](#refillqueryslot) | struct | A slot a query reported as blocked, with every distinct reason the printer gave. |
| [`RefillReply`](#refillreply) | struct | The `print` object of a `refill` reply. |
| [`RefillResponse`](#refillresponse) | struct | A `refill` reply, the whole `print` message. |
| [`SetFilamentWeightPayload`](#setfilamentweightpayload) | struct | Payload of `set_filament_weight`: a tray's spool weight and the weight left on it. |
| [`TrayFilamentDetails`](#trayfilamentdetails) | struct | The optional parts of an `ams_filament_setting`, each applied only when `Some`. |
| [`AmsControlOp`](#amscontrolop) | enum | An `ams_control` operation on the AMS feed mechanism. |
| [`AmsUserOption`](#amsuseroption) | enum | One of the AMS options `ams_user_setting` carries. |
| [`RefillBlockCode`](#refillblockcode) | enum | Why a query reported a slot as blocked (BambuStudio `DevFilaRefillBlockCode`). |
| [`RefillBlockLevel`](#refillblocklevel) | enum | How a blocked slot may still be used when building a group (BambuStudio `DevFilaRefillBlockLevel`). |
| [`RefillPos`](#refillpos) | enum | A `refill` command's `pos`: one packed slot, or the members of a group created in one shot. |
| [`RefillResult`](#refillresult) | enum | The integer `result` a `refill` reply carries (BambuStudio `DevFilaRefillAckResult`). |
| [`FILAMENT_WEIGHT_MAX_GRAMS`](#filament-weight-max-grams) | const | Largest weight in grams `set_filament_weight` accepts, for `total` and for `remain`. |
| [`FILAMENT_WEIGHT_MIN_GRAMS`](#filament-weight-min-grams) | const | Smallest weight in grams `set_filament_weight` accepts, for `total` and for `remain`. |
| [`AmsChangeFilamentRequest`](#amschangefilamentrequest) | type | Loads or unloads filament from an AMS slot or external spool to the toolhead. |
| [`AmsControlRequest`](#amscontrolrequest) | type | Sends an [`AmsControlOp`](#amscontrolop) to the AMS feed mechanism. |
| [`AmsFilamentDryingRequest`](#amsfilamentdryingrequest) | type | Starts or stops a filament drying cycle on an AMS unit with a built-in heater. |
| [`AmsFilamentSettingRequest`](#amsfilamentsettingrequest) | type | Sets filament properties (type, color, temperature range) on an AMS tray or external spool. |
| [`AmsGetRfidRequest`](#amsgetrfidrequest) | type | Requests an RFID tag scan on a specific AMS slot. |
| [`AmsGetSlotsRfidRequest`](#amsgetslotsrfidrequest) | type | Requests an RFID read of every slot of one AMS unit, as BambuStudio does for an AMS 3P. |
| [`AmsUserSettingRequest`](#amsusersettingrequest) | type | Sets all of the AMS's user options in one command. |
| [`MultiSlotAmsChangeFilamentRequest`](#multislotamschangefilamentrequest) | type | Loads or unloads several AMS slots at once, as BambuStudio's rack "Unload All" does. |
| [`RefillRequest`](#refillrequest) | type | Requests a read or an edit of the AMS refill groups, as BambuStudio's refill manager sends. |
| [`SetFilamentWeightRequest`](#setfilamentweightrequest) | type | Sets a tray's spool weight and remaining weight, as BambuStudio's AMS material dialog does. |

## Types

### `AmsChangeFilamentPayload`

```rust
struct AmsChangeFilamentPayload {
    pub command: &'static str,
    pub ams_id: i32,
    pub slot_id: i32,
    pub target: i32,
    pub curr_temp: i32,
    pub tar_temp: i32,
    pub sequence_id: super::ClampedTaskId,
    pub extruder_id: Option<u8>,
    pub temper_check: Option<bool>,
}
```

Triggers filament load or unload sequences on physical AMS units or virtual external spools [REF-AMS-MAP].

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"ams_change_filament"`.

- **`ams_id`**: `i32`

  Target AMS unit index (or external-spool address per the caller's convention).

- **`slot_id`**: `i32`

  Target slot index within the AMS unit.

- **`target`**: `i32`

  Load/unload destination slot, derived by [`AmsChangeFilamentRequest::load`](#amschangefilamentrequest)/`unload` —
  see there.

- **`curr_temp`**: `i32`

  Current nozzle temperature (-1 = let firmware decide).

- **`tar_temp`**: `i32`

  Target nozzle temperature (-1 = let firmware decide).

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`extruder_id`**: `Option<u8>`

  Which hotend to feed — `0` = right/main, `1` = left/deputy. Omitted from the wire when
  `None`, matching BambuStudio, whose `MachineObject::command_ams_change_filament` takes
  it as an optional field and leaves it out unless a Filament Track Switch is fitted.
  
  **Required on a Filament Track Switch machine.** Without a switch each AMS is wired to
  exactly one hotend and the firmware derives the target from that binding, so naming it
  is redundant. With one fitted the situation inverts: every AMS reports its extruder as
  "not fixed" (`0xE`, see [`ExtruderInfo`](../../../types/telemetry/device/index.md#extruderinfo)) and is plumbed into
  one of the switch's two inlets, from which it can reach either hotend — so a command
  naming neither extruder is **discarded in silence**. On an H2C that presents as load
  and unload simply doing nothing.

- **`temper_check`**: `Option<bool>`

  `Some(false)` to skip the printer's chamber-temperature check on a load; `None` (omitted
  from the wire) otherwise. Set by [`AmsChangeFilamentRequest::without_temper_check`](#amschangefilamentrequest).
  
  BambuStudio runs `check_chamber_soft_temp` before a load, comparing the chamber
  temperature with the filament's softening temperature minus 5 °C (43 °C for an unknown
  filament). After the user confirms the warning it re-sends with `temper_check: false`.
  Studio only ever writes `false`, never `true`. What the firmware does with the field is
  described only by Studio's own comments.

#### Trait Implementations

##### `impl Clone for AmsChangeFilamentPayload`

- <span id="amschangefilamentpayload-clone"></span>`fn clone(&self) -> AmsChangeFilamentPayload` — [`AmsChangeFilamentPayload`](#amschangefilamentpayload)

##### `impl Debug for AmsChangeFilamentPayload`

- <span id="amschangefilamentpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for AmsChangeFilamentPayload`

- <span id="amschangefilamentpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsControlPayload`

```rust
struct AmsControlPayload {
    pub command: &'static str,
    pub param: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub mc_remind_disable: Option<bool>,
}
```

Payload of `ams_control`: one operation on a filament load or change.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"ams_control"`.

- **`param`**: `&'static str`

  Target operation — see [`AmsControlOp`](#amscontrolop).

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`mc_remind_disable`**: `Option<bool>`

  Whether the printer should stop reminding about the fault this resume answers; `None`
  (omitted from the wire) except on [`AmsControlRequest::resume_dont_remind`](#amscontrolrequest).
  
  BambuStudio's `MachineObject::command_ams_control` (`DeviceManager.cpp`) writes
  `mc_remind_disable` only when `AmsControlOptions` (`DeviceManager.hpp`) sets it.

#### Trait Implementations

##### `impl Clone for AmsControlPayload`

- <span id="amscontrolpayload-clone"></span>`fn clone(&self) -> AmsControlPayload` — [`AmsControlPayload`](#amscontrolpayload)

##### `impl Debug for AmsControlPayload`

- <span id="amscontrolpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for AmsControlPayload`

- <span id="amscontrolpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsFilamentDryingPayload`

```rust
struct AmsFilamentDryingPayload {
    pub command: &'static str,
    pub ams_id: i32,
    pub mode: i32,
    pub filament: String,
    pub temp: u32,
    pub duration: u32,
    pub humidity: u32,
    pub rotate_tray: bool,
    pub cooling_temp: u32,
    pub close_power_conflict: bool,
    pub zone_id: Option<u8>,
    pub is_ht: Option<u8>,
    pub sequence_id: super::ClampedTaskId,
}
```

Initiates or terminates dry-chamber heating cycles on AMS 2 Pro and AMS-HT units [REF-AMS-DRYER].

Field set and shapes rewritten to match the real wire protocol — confirmed
against BambuStudio's `DevDryer::CtrlStartDrying`/`CtrlStopDrying` (`DevDryer.cpp`, the
sole outbound `ams_filament_drying` constructor in the tree, with the unit and zone
filled by `DevDryer::FillCommandTarget`) and independently corroborated by bambuddy's `send_drying_command`
(`bambu_mqtt.py`, whose own comment cites real-hardware silent-rejection
incident #1447).

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"ams_filament_drying"`.

- **`ams_id`**: `i32`

  Target AMS unit index.

- **`mode`**: `i32`

  1 = start drying (`OnTime`), 0 = stop drying (`Off`) — `DevAms::DryCtrlMode`.

- **`filament`**: `String`

  Filament material type being dried (e.g. "PA-CF").

- **`temp`**: `u32`

  Drying temperature (°C).

- **`duration`**: `u32`

  Drying duration in **hours** (e.g., an 8-hour cycle = 8) — the wire field, unlike the
  old `dry_time`, is not in minutes.

- **`humidity`**: `u32`

  Target humidity (0 = firmware default / no target).

- **`rotate_tray`**: `bool`

  Whether to periodically rotate the tray during drying.

- **`cooling_temp`**: `u32`

  Cooling temperature applied after the drying cycle completes.

- **`close_power_conflict`**: `bool`

  Always `false`: what `true` does is unknown, so nothing in this crate can set it.
  
  BambuStudio, bambuddy, ha-bambulab and bambu-printer-manager all send a constant `false`,
  and only the name suggests that `true` skips the insufficient-power check
  ([`DryBlockReason::InsufficientPower`](../../../types/telemetry/index.md)),
  which could overload the supply. Don't expose it without evidence of what the firmware does
  with it (`reference/05_materials_ams.md`, [REF-AMS-DRYER]).

- **`zone_id`**: `Option<u8>`

  The drying zone a start names; `None` (omitted from the wire) on a stop.
  
  BambuStudio writes `zone_id` on every start: `DevDryer::CtrlStartDrying` passes
  `zone_id.value_or(0)` to `DevDryer::FillCommandTarget`, so a unit without zones gets `0`;
  `DevDryer::CtrlStopDrying` passes none (`DevDryer.cpp`).

- **`is_ht`**: `Option<u8>`

  `1` when the target is the optional `ht` drying module rather than the AMS itself; `None`
  (omitted from the wire) otherwise.
  
  BambuStudio's `DevDryer::FillCommandTarget` adds `"is_ht": 1` when the dryer is the
  `DevHtDryerModule` (`DevDryer.cpp`), for the start and the stop alike, with `ams_id` the
  module's host AMS. **Not verified on hardware:** this changes wire framing, and no capture
  of an `ht`-targeted command exists.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

#### Trait Implementations

##### `impl Clone for AmsFilamentDryingPayload`

- <span id="amsfilamentdryingpayload-clone"></span>`fn clone(&self) -> AmsFilamentDryingPayload` — [`AmsFilamentDryingPayload`](#amsfilamentdryingpayload)

##### `impl Debug for AmsFilamentDryingPayload`

- <span id="amsfilamentdryingpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for AmsFilamentDryingPayload`

- <span id="amsfilamentdryingpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsFilamentSettingPayload`

```rust
struct AmsFilamentSettingPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub ams_id: i32,
    pub slot_id: i32,
    pub tray_id: i32,
    pub tray_info_idx: String,
    pub tray_type: String,
    pub tray_sub_brands: String,
    pub tray_color: String,
    pub nozzle_temp_min: u32,
    pub nozzle_temp_max: u32,
    pub setting_id: Option<String>,
    pub cols: Option<Vec<String>>,
    pub ctype: Option<i32>,
}
```

Overwrites physical attributes or custom slicer presets assigned to a specific tray.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"ams_filament_setting"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`ams_id`**: `i32`

  Target AMS unit or external-spool address — see the addressing cheat-sheet on [`AmsFilamentSettingRequest::new`](#amsfilamentsettingrequest).

- **`slot_id`**: `i32`

  Slot position within the unit, as supplied by the caller.
  
  Distinct from [`tray_id`](#amsfilamentsettingpayload), and both are sent: they coincide on a standard
  AMS but not on an external spool, where this stays `0` while `tray_id` is `254`.

- **`tray_id`**: `i32`

  Derived addressing field — `254` for either external-spool `ams_id` (254/255), otherwise
  the slot index.
  
  Computed by [`AmsFilamentSettingRequest::new`](#amsfilamentsettingrequest) rather than caller-supplied, matching
  BambuStudio's `command_ams_filament_settings` (`DeviceManager.cpp`), so a
  caller cannot pair a `slot_id` with a `tray_id` that contradicts it.

- **`tray_info_idx`**: `String`

  **Short-format** filament preset code, e.g. `"GFA01"` or `"GFL05"` [REF-AMS-SP_CFG].
  
  Set from [`FilamentSpec::preset`](#filamentspec).
  
  This is *not* where a long `"PF"`-prefixed preset id belongs — that goes in
  [`setting_id`](#amsfilamentsettingpayload), which is a separate wire field. Putting a 19-character
  cloud id here is what produced the "truncation" an A1 was measured doing: it stored only
  the first 8 characters, uppercased, while acking the command as `"success"`, after which
  the slot resolves to Generic and drops out of the calibration table (which is keyed on
  this field).
  
  Both upstreams agree on the split: BambuStudio's `command_ams_filament_settings`
  (`DeviceManager.cpp`) assigns `tray_info_idx = filament_id` and
  `setting_id = setting_id` as two separate keys, and bambuddy's `ams_set_filament_setting`
  documents this parameter as "Filament ID short format (e.g. `GFL05`)" against its own
  distinct `setting_id`.

- **`tray_type`**: `String`

  Material type string (e.g. "PLA", "PETG").

- **`tray_sub_brands`**: `String`

  Sub-brand label (e.g. "Generic Basic"); defaults to `"{material_type} Basic"` when not given.

- **`tray_color`**: `String`

  Structural hexadecimal color in RRGGBBAA format (e.g., "FFFF00FF").
  
  **Must be uppercase.** The firmware parses lowercase hex digits as `0` and stores the
  corrupted value silently — [`AmsFilamentSettingRequest::with_color`](#amsfilamentsettingrequest) normalizes for you.

- **`nozzle_temp_min`**: `u32`

  Minimum safe nozzle temperature (°C) for this filament.

- **`nozzle_temp_max`**: `u32`

  Maximum safe nozzle temperature (°C) for this filament.

- **`setting_id`**: `Option<String>`

  Full preset identifier — the long form, e.g. `"GFSL05_07"` or a `"PF"`-prefixed id.
  
  Omitted from the wire when `None`, matching both upstreams: BambuStudio always sends the
  key, bambuddy includes it only when non-empty, and the firmware accepts its absence.
  Supplying it helps the slicer resolve the correct profile for the slot.
  
  Distinct from [`tray_info_idx`](#amsfilamentsettingpayload), which takes the *short* code — see
  that field for what goes wrong when the two are conflated.

- **`cols`**: `Option<Vec<String>>`

  The slot's colours, each in the form of [`tray_color`](#amsfilamentsettingpayload); omitted when `None`.
  
  A printer that sets `fun2` bit 23 takes the slot's colour from here and keeps the old one
  without it; both upstreams send it to those printers only. Set with
  [`ctype`](#amsfilamentsettingpayload) by [`AmsFilamentSettingRequest::with_color_list`](#amsfilamentsettingrequest).

- **`ctype`**: `Option<i32>`

  How [`cols`](#amsfilamentsettingpayload) combine: `0` gradient, `1` multi-colour, `2` single (BambuStudio `DevFilaColorType`).

#### Trait Implementations

##### `impl Clone for AmsFilamentSettingPayload`

- <span id="amsfilamentsettingpayload-clone"></span>`fn clone(&self) -> AmsFilamentSettingPayload` — [`AmsFilamentSettingPayload`](#amsfilamentsettingpayload)

##### `impl Debug for AmsFilamentSettingPayload`

- <span id="amsfilamentsettingpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for AmsFilamentSettingPayload`

- <span id="amsfilamentsettingpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsGetRfidPayload`

```rust
struct AmsGetRfidPayload {
    pub command: &'static str,
    pub ams_id: i32,
    pub slot_id: i32,
    pub sequence_id: super::ClampedTaskId,
}
```

Triggers physical filament feeder movement to scan proprietary RFID tag properties.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"ams_get_rfid"`.

- **`ams_id`**: `i32`

  Target AMS unit index.

- **`slot_id`**: `i32`

  Target slot index within the AMS unit.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

#### Trait Implementations

##### `impl Clone for AmsGetRfidPayload`

- <span id="amsgetrfidpayload-clone"></span>`fn clone(&self) -> AmsGetRfidPayload` — [`AmsGetRfidPayload`](#amsgetrfidpayload)

##### `impl Debug for AmsGetRfidPayload`

- <span id="amsgetrfidpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for AmsGetRfidPayload`

- <span id="amsgetrfidpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsGetSlotsRfidPayload`

```rust
struct AmsGetSlotsRfidPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub ams_id: i32,
    pub mode: i32,
    pub probe: Option<bool>,
}
```

Asks an AMS unit to read the RFID tags of all its slots, or to say whether a read is needed.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"ams_get_slots_rfid"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`ams_id`**: `i32`

  Target AMS unit.

- **`mode`**: `i32`

  `1` reads every slot now; `0` is BambuStudio's automatic-refresh and probe mode.

- **`probe`**: `Option<bool>`

  `true` on a probe, whose reply says whether a refresh is needed instead of reading; `None`
  (omitted from the wire) otherwise.

#### Trait Implementations

##### `impl Clone for AmsGetSlotsRfidPayload`

- <span id="amsgetslotsrfidpayload-clone"></span>`fn clone(&self) -> AmsGetSlotsRfidPayload` — [`AmsGetSlotsRfidPayload`](#amsgetslotsrfidpayload)

##### `impl Debug for AmsGetSlotsRfidPayload`

- <span id="amsgetslotsrfidpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for AmsGetSlotsRfidPayload`

- <span id="amsgetslotsrfidpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AmsUserSettingPayload`

```rust
struct AmsUserSettingPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub ams_id: i32,
    pub startup_read_option: bool,
    pub tray_read_option: bool,
    pub calibrate_remain_flag: bool,
    pub filament_tab_auto_read_rfid: Option<bool>,
}
```

Sets the AMS-wide RFID-read and remaining-capacity options.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"ams_user_setting"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`ams_id`**: `i32`

  Always `-1`, meaning every AMS, as BambuStudio sends.

- **`startup_read_option`**: `bool`

  Read RFID tags on startup.

- **`tray_read_option`**: `bool`

  Read the RFID tag when a spool is inserted.

- **`calibrate_remain_flag`**: `bool`

  Update the remaining filament capacity.

- **`filament_tab_auto_read_rfid`**: `Option<bool>`

  Read RFID when the filament tab is opened; `None` (omitted from the wire) unless
  [`AmsUserSettingRequest::with_filament_tab_auto_read_rfid`](#amsusersettingrequest) is called.

#### Trait Implementations

##### `impl Clone for AmsUserSettingPayload`

- <span id="amsusersettingpayload-clone"></span>`fn clone(&self) -> AmsUserSettingPayload` — [`AmsUserSettingPayload`](#amsusersettingpayload)

##### `impl Debug for AmsUserSettingPayload`

- <span id="amsusersettingpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for AmsUserSettingPayload`

- <span id="amsusersettingpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `ChangeTemps`

```rust
struct ChangeTemps {
    pub current: i32,
    pub target: i32,
}
```

The nozzle temperatures an `ams_change_filament` carries, °C; `-1` lets the firmware decide.

#### Fields

- **`current`**: `i32`

  Current nozzle temperature (`curr_temp`).

- **`target`**: `i32`

  Target nozzle temperature (`tar_temp`).

#### Implementations

- <span id="changetemps-const-firmware"></span>`const FIRMWARE: Self`

#### Trait Implementations

##### `impl Clone for ChangeTemps`

- <span id="changetemps-clone"></span>`fn clone(&self) -> ChangeTemps` — [`ChangeTemps`](#changetemps)

##### `impl Copy for ChangeTemps`

##### `impl Debug for ChangeTemps`

- <span id="changetemps-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for ChangeTemps`

##### `impl Hash for ChangeTemps`

- <span id="changetemps-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for ChangeTemps`

- <span id="changetemps-partialeq-eq"></span>`fn eq(&self, other: &ChangeTemps) -> bool` — [`ChangeTemps`](#changetemps)

### `DryingParams`

```rust
struct DryingParams {
    pub filament: String,
    pub temp: u32,
    pub duration_hours: u32,
    pub humidity: u32,
    pub rotate_tray: bool,
    pub cooling_temp: u32,
    pub zone_id: u8,
}
```

Everything a drying-cycle start carries besides the unit and the mode.

`Default` is the all-zero/empty set BambuStudio sends to stop a cycle; a start needs at
least `temp` and `duration_hours`.

#### Fields

- **`filament`**: `String`

  Filament material type being dried (e.g. "PA-CF").

- **`temp`**: `u32`

  Drying temperature (°C).

- **`duration_hours`**: `u32`

  Drying duration in whole hours.

- **`humidity`**: `u32`

  Target humidity (0 = firmware default / no target).

- **`rotate_tray`**: `bool`

  Whether to periodically rotate the tray during drying.

- **`cooling_temp`**: `u32`

  Cooling temperature applied after the cycle; BambuStudio sends the filament's
  softening temperature here.

- **`zone_id`**: `u8`

  The zone to dry on a unit with several (the AMS 3H); `0` otherwise, as BambuStudio sends.

#### Trait Implementations

##### `impl Clone for DryingParams`

- <span id="dryingparams-clone"></span>`fn clone(&self) -> DryingParams` — [`DryingParams`](#dryingparams)

##### `impl Debug for DryingParams`

- <span id="dryingparams-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for DryingParams`

- <span id="dryingparams-default"></span>`fn default() -> DryingParams` — [`DryingParams`](#dryingparams)

##### `impl Eq for DryingParams`

##### `impl PartialEq for DryingParams`

- <span id="dryingparams-partialeq-eq"></span>`fn eq(&self, other: &DryingParams) -> bool` — [`DryingParams`](#dryingparams)

### `FilamentSpec<'a>`

```rust
struct FilamentSpec<'a> {
    pub preset: &'a str,
    pub material: &'a str,
    pub nozzle_temp_min: u32,
    pub nozzle_temp_max: u32,
}
```

The description an `ams_filament_setting` can't do without.

Required by [`AmsFilamentSettingRequest::new`]: sending the command without them writes an
empty material with a 0–0 °C nozzle window to the tray, and the printer acks it as success.

#### Fields

- **`preset`**: `&'a str`

  **Short-format** filament preset code, e.g. `"GFA01"` — see
  [`AmsFilamentSettingPayload::tray_info_idx`](#amsfilamentsettingpayload).

- **`material`**: `&'a str`

  Material type, e.g. `"PLA"`.

- **`nozzle_temp_min`**: `u32`

  Minimum safe nozzle temperature, °C.

- **`nozzle_temp_max`**: `u32`

  Maximum safe nozzle temperature, °C.

#### Trait Implementations

##### `impl Clone for FilamentSpec<'a>`

- <span id="filamentspec-clone"></span>`fn clone(&self) -> FilamentSpec<'a>` — [`FilamentSpec`](#filamentspec)

##### `impl Copy for FilamentSpec<'a>`

##### `impl Debug for FilamentSpec<'a>`

- <span id="filamentspec-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for FilamentSpec<'a>`

##### `impl PartialEq for FilamentSpec<'a>`

- <span id="filamentspec-partialeq-eq"></span>`fn eq(&self, other: &FilamentSpec<'a>) -> bool` — [`FilamentSpec`](#filamentspec)

### `MultiSlotAmsChangeFilamentPayload`

```rust
struct MultiSlotAmsChangeFilamentPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub is_load: bool,
    pub temper_check: Option<bool>,
    pub request_array: Vec<MultiSlotChangeEntry>,
}
```

Loads or unloads several AMS slots in one `multi_slot_ams_change_filament` command.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"multi_slot_ams_change_filament"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`is_load`**: `bool`

  `true` to load the listed slots, `false` to unload them.

- **`temper_check`**: `Option<bool>`

  `Some(false)` to skip the chamber-temperature check; `None` (omitted) otherwise. See
  [`AmsChangeFilamentPayload::temper_check`](#amschangefilamentpayload).

- **`request_array`**: `Vec<MultiSlotChangeEntry>`

  The slots to act on.

#### Trait Implementations

##### `impl Clone for MultiSlotAmsChangeFilamentPayload`

- <span id="multislotamschangefilamentpayload-clone"></span>`fn clone(&self) -> MultiSlotAmsChangeFilamentPayload` — [`MultiSlotAmsChangeFilamentPayload`](#multislotamschangefilamentpayload)

##### `impl Debug for MultiSlotAmsChangeFilamentPayload`

- <span id="multislotamschangefilamentpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for MultiSlotAmsChangeFilamentPayload`

- <span id="multislotamschangefilamentpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `MultiSlotChangeEntry`

```rust
struct MultiSlotChangeEntry {
    pub ams_id: i32,
    pub slot_id: i32,
}
```

One slot of a [`MultiSlotAmsChangeFilamentRequest`](#multislotamschangefilamentrequest)'s `request_array`.

#### Fields

- **`ams_id`**: `i32`

  Wire AMS unit id.

- **`slot_id`**: `i32`

  Slot as encoded for the direction: the plain slot on a load; on an unload `255 - slot` for a
  rack unit and the `255` sentinel for any other.

#### Trait Implementations

##### `impl Clone for MultiSlotChangeEntry`

- <span id="multislotchangeentry-clone"></span>`fn clone(&self) -> MultiSlotChangeEntry` — [`MultiSlotChangeEntry`](#multislotchangeentry)

##### `impl Copy for MultiSlotChangeEntry`

##### `impl Debug for MultiSlotChangeEntry`

- <span id="multislotchangeentry-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for MultiSlotChangeEntry`

##### `impl PartialEq for MultiSlotChangeEntry`

- <span id="multislotchangeentry-partialeq-eq"></span>`fn eq(&self, other: &MultiSlotChangeEntry) -> bool` — [`MultiSlotChangeEntry`](#multislotchangeentry)

##### `impl Serialize for MultiSlotChangeEntry`

- <span id="multislotchangeentry-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillBlocked`

```rust
struct RefillBlocked {
    pub pos: i64,
    pub block: i64,
}
```

One entry of a query reply's `blocked` array.

#### Fields

- **`pos`**: `i64`

  The packed slot, `(ams_id << 8) | slot_id`.

- **`block`**: `i64`

  The block code; `0` means available.

#### Trait Implementations

##### `impl Clone for RefillBlocked`

- <span id="refillblocked-clone"></span>`fn clone(&self) -> RefillBlocked` — [`RefillBlocked`](#refillblocked)

##### `impl Copy for RefillBlocked`

##### `impl Debug for RefillBlocked`

- <span id="refillblocked-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for RefillBlocked`

- <span id="refillblocked-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillBlocked`

##### `impl Eq for RefillBlocked`

##### `impl PartialEq for RefillBlocked`

- <span id="refillblocked-partialeq-eq"></span>`fn eq(&self, other: &RefillBlocked) -> bool` — [`RefillBlocked`](#refillblocked)

### `RefillPayload`

```rust
struct RefillPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub version: i32,
    pub refill_command: i32,
    pub group_tag: Option<String>,
    pub pos: Option<RefillPos>,
    pub to_pos: Option<u16>,
    pub as_head: Option<bool>,
}
```

Reads or edits the AMS refill groups, whichever the `refill_command` selects.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"refill"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire, which pairs the reply with it.

- **`version`**: `i32`

  `0`, or `1` for the one-shot group edit.

- **`refill_command`**: `i32`

  `1` reset, `3` edit, `5` query, `6` query next.

- **`group_tag`**: `Option<String>`

  The group to reset (reset only).

- **`pos`**: `Option<RefillPos>`

  The slot to move (edit), or the group's other members (version 1 edit).

- **`to_pos`**: `Option<u16>`

  The slot to link `pos` to (edit), the group's head (version 1 edit), or the slot picked so far (query next).

- **`as_head`**: `Option<bool>`

  Whether `pos` becomes the chain's head (edit only).

#### Trait Implementations

##### `impl Clone for RefillPayload`

- <span id="refillpayload-clone"></span>`fn clone(&self) -> RefillPayload` — [`RefillPayload`](#refillpayload)

##### `impl Debug for RefillPayload`

- <span id="refillpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for RefillPayload`

- <span id="refillpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillQueryResult`

```rust
struct RefillQueryResult {
    pub result: RefillResult,
    pub blocked: Vec<RefillQuerySlot>,
}
```

What a query or query-next reply says, decoded.

Only slots the printer reported as blocked are listed; every other slot is available.
BambuStudio seeds its own result with every slot of the AMS units it knows and drops a
`blocked` entry for a slot outside them; this type has no such list, so it keeps every entry.

#### Fields

- **`result`**: `RefillResult`

  The reply's verdict, [`RefillResult::Success`](#refillresult) or [`RefillResult::SuccessWithWarning`](#refillresult).

- **`blocked`**: `Vec<RefillQuerySlot>`

  The blocked slots.

#### Implementations

- <span id="refillqueryresult-blocks-of"></span>`fn blocks_of(&self, slot: RefillSlot) -> &[RefillBlockCode]` — [`RefillSlot`](../../../types/telemetry/refill/index.md#refillslot), [`RefillBlockCode`](#refillblockcode)

  The reasons `slot` is blocked, empty when it is available.

  An A2L-attached AMS Lite is found by either id, `6` or its physical `16`.

#### Trait Implementations

##### `impl Clone for RefillQueryResult`

- <span id="refillqueryresult-clone"></span>`fn clone(&self) -> RefillQueryResult` — [`RefillQueryResult`](#refillqueryresult)

##### `impl Debug for RefillQueryResult`

- <span id="refillqueryresult-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillQueryResult`

##### `impl PartialEq for RefillQueryResult`

- <span id="refillqueryresult-partialeq-eq"></span>`fn eq(&self, other: &RefillQueryResult) -> bool` — [`RefillQueryResult`](#refillqueryresult)

### `RefillQuerySlot`

```rust
struct RefillQuerySlot {
    pub slot: crate::types::telemetry::RefillSlot,
    pub blocks: Vec<RefillBlockCode>,
}
```

A slot a query reported as blocked, with every distinct reason the printer gave.

#### Fields

- **`slot`**: `crate::types::telemetry::RefillSlot`

  The slot, the A2L-attached AMS Lite normalized to id `6`.

- **`blocks`**: `Vec<RefillBlockCode>`

  The reasons, in the order reported.

#### Implementations

- <span id="refillqueryslot-level"></span>`fn level(&self) -> RefillBlockLevel` — [`RefillBlockLevel`](#refillblocklevel)

  The most severe level among the reasons.

#### Trait Implementations

##### `impl Clone for RefillQuerySlot`

- <span id="refillqueryslot-clone"></span>`fn clone(&self) -> RefillQuerySlot` — [`RefillQuerySlot`](#refillqueryslot)

##### `impl Debug for RefillQuerySlot`

- <span id="refillqueryslot-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillQuerySlot`

##### `impl PartialEq for RefillQuerySlot`

- <span id="refillqueryslot-partialeq-eq"></span>`fn eq(&self, other: &RefillQuerySlot) -> bool` — [`RefillQuerySlot`](#refillqueryslot)

### `RefillReply`

```rust
struct RefillReply {
    pub command: String,
    pub sequence_id: String,
    pub refill_command: Option<i32>,
    pub result: Option<i32>,
    pub blocked: Vec<RefillBlocked>,
}
```

The `print` object of a `refill` reply.

#### Fields

- **`command`**: `String`

  Wire command name, `"refill"`.

- **`sequence_id`**: `String`

  The request's `sequence_id`, which pairs the reply with it.

- **`refill_command`**: `Option<i32>`

  The `refill_command` the reply answers; BambuStudio requires `5` or `6` before reading a query's `blocked`.

- **`result`**: `Option<i32>`

  The integer verdict; decode it with [`result_code`](#refillreply).
  
  Read through the crate's permissive integer reader, which also takes a decimal string;
  BambuStudio accepts only a JSON integer.

- **`blocked`**: `Vec<RefillBlocked>`

  A query's blocked slots; an entry that isn't an object with integer `pos` and `block` is dropped, as BambuStudio does.

#### Implementations

- <span id="refillreply-from-reply"></span>`fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>>` — [`Error`](../../../error/index.md#error)

  Reads a `refill` reply out of a report-topic payload.

  Works on the payload of a `TelemetryEvent::Command` message and of a
  `TelemetryEvent::Unknown` one alike. The event's `CommandOutcome` is not this reply's
  verdict: `result` is an integer, which the outcome decoder doesn't read. Decide with
  [`verdict`](#refillreply) or [`query_verdict`](#refillreply).

  - `None`: the payload is not a reply to this command (another or no `command`, or not JSON).
  - `Some(Err(Error::Serialization(_)))`: it names this command but doesn't parse.
  - `Some(Ok(_))`: parsed.

  The `sequence_id` is not checked; matching a reply to a request is the command handle's job.

- <span id="refillreply-verdict"></span>`fn verdict(&self) -> Result<RefillResult, Error>` — [`RefillResult`](#refillresult), [`Error`](../../../error/index.md#error)

  Decodes an edit reply's `result`, failing for a refusal or a code BambuStudio doesn't know.

  # Errors

  [`Error::ProtocolViolation`](../../../error/index.md#error) for a refusal, an unknown code or a reply with no integer
  `result`.

- <span id="refillreply-query-verdict"></span>`fn query_verdict(&self) -> Result<RefillQueryResult, Error>` — [`RefillQueryResult`](#refillqueryresult), [`Error`](../../../error/index.md#error)

  Decodes a query reply, refusing a failed one or one that doesn't answer a query.

  # Errors

  As [`verdict`](#refillreply), plus [`Error::ProtocolViolation`](../../../error/index.md#error) when the reply isn't a
  query result (its `refill_command` isn't `5` or `6`).

- <span id="refillreply-result-code"></span>`fn result_code(&self) -> Option<RefillResult>` — [`RefillResult`](#refillresult)

  The decoded `result`, `None` when it is absent or a code BambuStudio doesn't know.

- <span id="refillreply-query-result"></span>`fn query_result(&self) -> Option<RefillQueryResult>` — [`RefillQueryResult`](#refillqueryresult)

  Decodes a query or query-next reply's `blocked` array, as BambuStudio's `ParseQueryResult` does.

  `None` unless `refill_command` is `5` or `6` and `result` is a success. An entry with a
  `pos` outside `0..=65535` or a `block` of `0` or outside `i32` is dropped.

#### Trait Implementations

##### `impl Clone for RefillReply`

- <span id="refillreply-clone"></span>`fn clone(&self) -> RefillReply` — [`RefillReply`](#refillreply)

##### `impl Debug for RefillReply`

- <span id="refillreply-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for RefillReply`

- <span id="refillreply-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillReply`

### `RefillResponse`

```rust
struct RefillResponse {
    pub print: RefillReply,
}
```

A `refill` reply, the whole `print` message.

#### Fields

- **`print`**: `RefillReply`

  The reply's `print` object.

#### Trait Implementations

##### `impl Clone for RefillResponse`

- <span id="refillresponse-clone"></span>`fn clone(&self) -> RefillResponse` — [`RefillResponse`](#refillresponse)

##### `impl Debug for RefillResponse`

- <span id="refillresponse-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Deserialize<'de> for RefillResponse`

- <span id="refillresponse-deserialize"></span>`fn deserialize<__D>(__deserializer: __D) -> _serde::__private228::Result<Self, <__D as >::Error>`

##### `impl DeserializeOwned for RefillResponse`

### `SetFilamentWeightPayload`

```rust
struct SetFilamentWeightPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub ams_id: i32,
    pub slot_id: i32,
    pub total: i32,
    pub remain: i32,
    pub src_id: i32,
}
```

Payload of `set_filament_weight`: a tray's spool weight and the weight left on it.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"set_filament_weight"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`ams_id`**: `i32`

  Target AMS unit or external-spool address.

- **`slot_id`**: `i32`

  Target slot within the unit.

- **`total`**: `i32`

  The full spool weight in grams.

- **`remain`**: `i32`

  The weight left on the spool in grams.

- **`src_id`**: `i32`

  Always `1`, as BambuStudio sends it.

#### Trait Implementations

##### `impl Clone for SetFilamentWeightPayload`

- <span id="setfilamentweightpayload-clone"></span>`fn clone(&self) -> SetFilamentWeightPayload` — [`SetFilamentWeightPayload`](#setfilamentweightpayload)

##### `impl Debug for SetFilamentWeightPayload`

- <span id="setfilamentweightpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for SetFilamentWeightPayload`

- <span id="setfilamentweightpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `TrayFilamentDetails<'a>`

```rust
struct TrayFilamentDetails<'a> {
    pub color: Option<&'a str>,
    pub sub_brands: Option<&'a str>,
    pub setting_id: Option<&'a str>,
}
```

The optional parts of an `ams_filament_setting`, each applied only when `Some`.

Passed to `PrinterClient::set_tray_filament` beside the required [`FilamentSpec`](#filamentspec). Each field
maps to the [`AmsFilamentSettingRequest`](#amsfilamentsettingrequest) builder of the same meaning:

* `color` is [`with_color`](#amsfilamentsettingrequest), or
  [`with_color_list`](#amsfilamentsettingrequest) on a printer that reports
  `fun2` bit 23, so it is normalized and an invalid value is an error.
* `sub_brands` is [`with_sub_brands`](#amsfilamentsettingrequest).
* `setting_id` is [`with_setting_id`](#amsfilamentsettingrequest).

#### Fields

- **`color`**: `Option<&'a str>`

  Tray colour as `RRGGBB` or `RRGGBBAA` hex, optionally `#`-prefixed.

- **`sub_brands`**: `Option<&'a str>`

  Sub-brand label; the default is `"{material} Basic"`.

- **`setting_id`**: `Option<&'a str>`

  Long-form preset identifier, e.g. `"GFSL05_07"` or a `"PF"`-prefixed id.

#### Trait Implementations

##### `impl Clone for TrayFilamentDetails<'a>`

- <span id="trayfilamentdetails-clone"></span>`fn clone(&self) -> TrayFilamentDetails<'a>` — [`TrayFilamentDetails`](#trayfilamentdetails)

##### `impl Copy for TrayFilamentDetails<'a>`

##### `impl Debug for TrayFilamentDetails<'a>`

- <span id="trayfilamentdetails-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for TrayFilamentDetails<'a>`

- <span id="trayfilamentdetails-default"></span>`fn default() -> TrayFilamentDetails<'a>` — [`TrayFilamentDetails`](#trayfilamentdetails)

##### `impl Eq for TrayFilamentDetails<'a>`

##### `impl PartialEq for TrayFilamentDetails<'a>`

- <span id="trayfilamentdetails-partialeq-eq"></span>`fn eq(&self, other: &TrayFilamentDetails<'a>) -> bool` — [`TrayFilamentDetails`](#trayfilamentdetails)

### `AmsControlOp`

```rust
enum AmsControlOp {
    Resume,
    Pause,
    Reset,
    Done,
    Abort,
}
```

An `ams_control` operation on the AMS feed mechanism.

#### Variants

- **`Resume`**

  Resume feeding (`resume`).

- **`Pause`**

  Pause feeding (`pause`).

- **`Reset`**

  Reset the feed state (`reset`).

- **`Done`**

  Confirm that the filament came out of the nozzle (`done`).

- **`Abort`**

  Abandon the filament change in progress (`abort`).

#### Implementations

- <span id="amscontrolop-as-wire"></span>`const fn as_wire(self) -> &'static str`

  The wire `param` value.

#### Trait Implementations

##### `impl Clone for AmsControlOp`

- <span id="amscontrolop-clone"></span>`fn clone(&self) -> AmsControlOp` — [`AmsControlOp`](#amscontrolop)

##### `impl Copy for AmsControlOp`

##### `impl Debug for AmsControlOp`

- <span id="amscontrolop-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsControlOp`

##### `impl Hash for AmsControlOp`

- <span id="amscontrolop-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AmsControlOp`

- <span id="amscontrolop-partialeq-eq"></span>`fn eq(&self, other: &AmsControlOp) -> bool` — [`AmsControlOp`](#amscontrolop)

### `AmsUserOption`

```rust
enum AmsUserOption {
    ReadOnStartup,
    ReadOnInsert,
    UpdateRemaining,
}
```

One of the AMS options `ams_user_setting` carries.

#### Variants

- **`ReadOnStartup`**

  Read RFID tags when the printer starts (`startup_read_option`).

- **`ReadOnInsert`**

  Read the RFID tag when a spool is inserted (`tray_read_option`).

- **`UpdateRemaining`**

  Update the remaining filament capacity (`calibrate_remain_flag`).

#### Trait Implementations

##### `impl Clone for AmsUserOption`

- <span id="amsuseroption-clone"></span>`fn clone(&self) -> AmsUserOption` — [`AmsUserOption`](#amsuseroption)

##### `impl Copy for AmsUserOption`

##### `impl Debug for AmsUserOption`

- <span id="amsuseroption-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AmsUserOption`

##### `impl Hash for AmsUserOption`

- <span id="amsuseroption-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AmsUserOption`

- <span id="amsuseroption-partialeq-eq"></span>`fn eq(&self, other: &AmsUserOption) -> bool` — [`AmsUserOption`](#amsuseroption)

### `RefillBlockCode`

```rust
enum RefillBlockCode {
    EmptySlot,
    InvalidFeedChannel,
    ToolheadDisconnected,
    ToolheadIsNotNozzle,
    ToolRackSlotNotCalibrated,
    FilamentNotLoadedToExtruder,
    HiddenByNozzleExclusion,
    FilamentIdentityUnavailable,
    AlreadyInAnotherChain,
    AutoAssignedToAnotherChain,
    SourceFilamentTagUnknown,
    DuplicateTargetPosition,
    NozzleDiameterMismatch,
    NozzleFlowMismatch,
    CustomFilamentNotFound,
    FilamentCategoryMismatch,
    SupportPropertyMismatch,
    NozzleNotCalibrated,
    FilamentSubtypeMismatch,
    VisibleLayerLines,
    NozzleInfoUnknown,
    Unknown(i32),
}
```

Why a query reported a slot as blocked (BambuStudio `DevFilaRefillBlockCode`).

#### Variants

- **`EmptySlot`**

  `1`: the slot is empty.

- **`InvalidFeedChannel`**

  `2`: the feed channel is invalid.

- **`ToolheadDisconnected`**

  `3`: the toolhead is disconnected.

- **`ToolheadIsNotNozzle`**

  `4`: the toolhead is not a nozzle.

- **`ToolRackSlotNotCalibrated`**

  `5`: the tool-rack slot is not calibrated.

- **`FilamentNotLoadedToExtruder`**

  `6`: the filament is not loaded to the extruder.

- **`HiddenByNozzleExclusion`**

  `7`: hidden by a nozzle exclusion.

- **`FilamentIdentityUnavailable`**

  `8`: the filament identity is unavailable.

- **`AlreadyInAnotherChain`**

  `9`: the slot is already in another chain.

- **`AutoAssignedToAnotherChain`**

  `10`: the printer assigned the slot to another chain itself.

- **`SourceFilamentTagUnknown`**

  `20`: the source filament's tag is unknown.

- **`DuplicateTargetPosition`**

  `21`: the target position is duplicated.

- **`NozzleDiameterMismatch`**

  `22`: the nozzle diameter differs.

- **`NozzleFlowMismatch`**

  `23`: the nozzle flow differs.

- **`CustomFilamentNotFound`**

  `24`: the custom filament was not found.

- **`FilamentCategoryMismatch`**

  `25`: the filament category differs.

- **`SupportPropertyMismatch`**

  `26`: the support property differs.

- **`NozzleNotCalibrated`**

  `27`: the nozzle is not calibrated (a warning).

- **`FilamentSubtypeMismatch`**

  `28`: the filament subtype differs (a warning).

- **`VisibleLayerLines`**

  `29`: layer lines would be visible (a warning).

- **`NozzleInfoUnknown`**

  `30`: the nozzle information is unknown.

- **`Unknown`**

  A code BambuStudio has no name for; it classifies it as disabling.

#### Implementations

- <span id="refillblockcode-from-code"></span>`const fn from_code(code: i32) -> Self`

  Maps a wire `block` other than `0` (which means available and is never reported as blocked).

- <span id="refillblockcode-code"></span>`const fn code(self) -> i32`

  The wire `block`.

- <span id="refillblockcode-level"></span>`const fn level(self) -> RefillBlockLevel` — [`RefillBlockLevel`](#refillblocklevel)

  How BambuStudio classifies the code: `27..=29` warn, every other reported code disables.

#### Trait Implementations

##### `impl Clone for RefillBlockCode`

- <span id="refillblockcode-clone"></span>`fn clone(&self) -> RefillBlockCode` — [`RefillBlockCode`](#refillblockcode)

##### `impl Copy for RefillBlockCode`

##### `impl Debug for RefillBlockCode`

- <span id="refillblockcode-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillBlockCode`

##### `impl Hash for RefillBlockCode`

- <span id="refillblockcode-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RefillBlockCode`

- <span id="refillblockcode-partialeq-eq"></span>`fn eq(&self, other: &RefillBlockCode) -> bool` — [`RefillBlockCode`](#refillblockcode)

### `RefillBlockLevel`

```rust
enum RefillBlockLevel {
    Available,
    Warning,
    Disabled,
}
```

How a blocked slot may still be used when building a group (BambuStudio `DevFilaRefillBlockLevel`).

#### Variants

- **`Available`**

  Nothing blocks the slot.

- **`Warning`**

  The slot may be used after a warning.

- **`Disabled`**

  The slot may not be used.

#### Trait Implementations

##### `impl Clone for RefillBlockLevel`

- <span id="refillblocklevel-clone"></span>`fn clone(&self) -> RefillBlockLevel` — [`RefillBlockLevel`](#refillblocklevel)

##### `impl Copy for RefillBlockLevel`

##### `impl Debug for RefillBlockLevel`

- <span id="refillblocklevel-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillBlockLevel`

##### `impl Hash for RefillBlockLevel`

- <span id="refillblocklevel-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl Ord for RefillBlockLevel`

- <span id="refillblocklevel-ord-cmp"></span>`fn cmp(&self, other: &RefillBlockLevel) -> cmp::Ordering` — [`RefillBlockLevel`](#refillblocklevel)

##### `impl PartialEq for RefillBlockLevel`

- <span id="refillblocklevel-partialeq-eq"></span>`fn eq(&self, other: &RefillBlockLevel) -> bool` — [`RefillBlockLevel`](#refillblocklevel)

##### `impl PartialOrd for RefillBlockLevel`

- <span id="refillblocklevel-partialord-partial-cmp"></span>`fn partial_cmp(&self, other: &RefillBlockLevel) -> option::Option<cmp::Ordering>` — [`RefillBlockLevel`](#refillblocklevel)

### `RefillPos`

```rust
enum RefillPos {
    One(u16),
    Many(Vec<u16>),
}
```

A `refill` command's `pos`: one packed slot, or the members of a group created in one shot.

#### Variants

- **`One`**

  One packed slot, `(ams_id << 8) | slot_id`.

- **`Many`**

  The packed slots that follow the head of a group created by version 1.

#### Trait Implementations

##### `impl Clone for RefillPos`

- <span id="refillpos-clone"></span>`fn clone(&self) -> RefillPos` — [`RefillPos`](#refillpos)

##### `impl Debug for RefillPos`

- <span id="refillpos-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RefillPos`

##### `impl PartialEq for RefillPos`

- <span id="refillpos-partialeq-eq"></span>`fn eq(&self, other: &RefillPos) -> bool` — [`RefillPos`](#refillpos)

##### `impl Serialize for RefillPos`

- <span id="refillpos-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `RefillResult`

```rust
enum RefillResult {
    Success,
    SuccessWithWarning,
    RequestParseFailed,
    AutoRefillDisabled,
    InvalidArgument,
    SlotNotOperable,
    EmptySlot,
    HeadConfigureFailed,
}
```

The integer `result` a `refill` reply carries (BambuStudio `DevFilaRefillAckResult`).

#### Variants

- **`Success`**

  `0`: done.

- **`SuccessWithWarning`**

  `1`: done, with a warning.

- **`RequestParseFailed`**

  `-1`: the printer could not parse the request.

- **`AutoRefillDisabled`**

  `-2`: the auto-refill switch is off.

- **`InvalidArgument`**

  `-3`: `pos`, `to_pos` or `group_tag` is invalid.

- **`SlotNotOperable`**

  `-4`: the slot cannot be operated.

- **`EmptySlot`**

  `-5`: the slot is empty.

- **`HeadConfigureFailed`**

  `-6`: the group head or target chain could not be configured.

#### Implementations

- <span id="refillresult-from-code"></span>`const fn from_code(code: i32) -> Option<Self>`

  Maps a wire `result`, or `None` for a code BambuStudio doesn't know.

- <span id="refillresult-code"></span>`const fn code(self) -> i32`

  The wire `result`.

- <span id="refillresult-is-success"></span>`const fn is_success(self) -> bool`

  Whether the printer accepted the command: `0` and `1`.

- <span id="refillresult-message"></span>`const fn message(self) -> &'static str`

  BambuStudio's own wording for the code.

#### Trait Implementations

##### `impl Clone for RefillResult`

- <span id="refillresult-clone"></span>`fn clone(&self) -> RefillResult` — [`RefillResult`](#refillresult)

##### `impl Copy for RefillResult`

##### `impl Debug for RefillResult`

- <span id="refillresult-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Display for RefillResult`

- <span id="refillresult-display-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

##### `impl Eq for RefillResult`

##### `impl Hash for RefillResult`

- <span id="refillresult-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RefillResult`

- <span id="refillresult-partialeq-eq"></span>`fn eq(&self, other: &RefillResult) -> bool` — [`RefillResult`](#refillresult)

##### `impl ToString for RefillResult`

- <span id="refillresult-tostring-to-string"></span>`fn to_string(&self) -> String`

### `AmsChangeFilamentRequest`

```rust
type AmsChangeFilamentRequest = super::Print<AmsChangeFilamentPayload>;
```

Loads or unloads filament from an AMS slot or external spool to the toolhead.

### `AmsControlRequest`

```rust
type AmsControlRequest = super::Print<AmsControlPayload>;
```

Sends an [`AmsControlOp`](#amscontrolop) to the AMS feed mechanism.

### `AmsFilamentDryingRequest`

```rust
type AmsFilamentDryingRequest = super::Print<AmsFilamentDryingPayload>;
```

Starts or stops a filament drying cycle on an AMS unit with a built-in heater.

### `AmsFilamentSettingRequest`

```rust
type AmsFilamentSettingRequest = super::Print<AmsFilamentSettingPayload>;
```

Sets filament properties (type, color, temperature range) on an AMS tray or external spool.

### `AmsGetRfidRequest`

```rust
type AmsGetRfidRequest = super::Print<AmsGetRfidPayload>;
```

Requests an RFID tag scan on a specific AMS slot.

### `AmsGetSlotsRfidRequest`

```rust
type AmsGetSlotsRfidRequest = super::Print<AmsGetSlotsRfidPayload>;
```

Requests an RFID read of every slot of one AMS unit, as BambuStudio does for an AMS 3P.

Single-source (BambuStudio `MachineObject::command_ams_read_all` and
`DevAmsRfidRefreshCtrl::PublishAutoRefresh`/`PublishProbe`); neither bambuddy nor ha-bambulab
sends it. No ack evidence, so it is not in `ACK_CORRELATED_COMMANDS`. Wire framing is
unverified on hardware.

### `AmsUserSettingRequest`

```rust
type AmsUserSettingRequest = super::Print<AmsUserSettingPayload>;
```

Sets all of the AMS's user options in one command.

The command always carries the three base options together, so changing one means sending
the other two as well. Single-source (BambuStudio `MachineObject::command_ams_user_settings`);
neither bambuddy nor ha-bambulab sends it. No ack evidence, so it is not in
`ACK_CORRELATED_COMMANDS`. Wire framing is unverified on hardware.

### `MultiSlotAmsChangeFilamentRequest`

```rust
type MultiSlotAmsChangeFilamentRequest = super::Print<MultiSlotAmsChangeFilamentPayload>;
```

Loads or unloads several AMS slots at once, as BambuStudio's rack "Unload All" does.

### `RefillRequest`

```rust
type RefillRequest = super::Print<RefillPayload>;
```

Requests a read or an edit of the AMS refill groups, as BambuStudio's refill manager sends.

Single-source (BambuStudio `DevFilaAutoRefillMgrCtrl.cpp`); neither bambuddy nor ha-bambulab
sends it, and no request or reply was ever captured. In `ACK_CORRELATED_COMMANDS`, on
BambuStudio's reply matching alone. The reply carries an integer `result`, not `"success"`,
so it is the answer: decode it with [`RefillReply::from_reply`](#refillreply), not the event's outcome.
[`PrinterClient::refill_query`](../../../client/index.md#printerclient) matches it by
`sequence_id`. Wire framing is unverified on hardware.

### `SetFilamentWeightRequest`

```rust
type SetFilamentWeightRequest = super::Print<SetFilamentWeightPayload>;
```

Sets a tray's spool weight and remaining weight, as BambuStudio's AMS material dialog does.

BambuStudio (`DevFilaSystem::CtrlSetFilamentWeight`, `DeviceCore/DevFilaSystemCtrl.cpp`) and
bambuddy (`ams_set_filament_weight`, `bambu_mqtt.py`) send the same fields. The printer answers
with a `set_filament_weight` report carrying `result` and `reason`, which bambuddy logs. Neither
matches that answer by `sequence_id`, so the command is not in `ACK_CORRELATED_COMMANDS` and its
handle settles on publish. bambino's own framing is unverified on hardware.


---

## Constants

### `FILAMENT_WEIGHT_MAX_GRAMS`
```rust
const FILAMENT_WEIGHT_MAX_GRAMS: i32 = 10_000i32;
```

Largest weight in grams `set_filament_weight` accepts, for `total` and for `remain`.

BambuStudio's `DevFilamentWeight::MAX_TOTAL_GRAMS`. Its dialog additionally caps `remain` at
`1000` g for a Bambu RFID spool (`MAX_RFID_REMAIN_GRAMS`), which is an input limit in the UI,
not part of `DevFilamentWeight::Validate`, so it is not enforced here.

### `FILAMENT_WEIGHT_MIN_GRAMS`
```rust
const FILAMENT_WEIGHT_MIN_GRAMS: i32 = 1i32;
```

Smallest weight in grams `set_filament_weight` accepts, for `total` and for `remain`.

BambuStudio's `DevFilamentWeight::MIN_TOTAL_GRAMS` (`DeviceCore/DevFilamentWeight.h`), which it
applies to `remain` as well, so `0` is refused for both.

