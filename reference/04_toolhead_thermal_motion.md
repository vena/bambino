# Chapter 4: Toolhead, Thermal, Motion & Climate Systems

---

### 4.1 Network Boundary & Interface Parameters [REF-MOTO-GCODE]

All toolhead positioning, thermal profiles, and climate adjustments are executed on the physical printer through standard G-code instructions. To dispatch these commands, the raw G-code strings are encapsulated inside the JSON `gcode_line` control wrapper defined in `[REF-MQTT-LIFECYCLE]` and routed over MQTTS Port `8883` to the publish topic:

`device/{serial_number}/request`

Multiple G-code commands can be executed sequentially by separating distinct G-code lines with newline characters (`\n`) within a single serialized JSON parameter string.

#### Relative-Move Feedrates

`PrinterClient::move_relative` takes `feedrate: Option<u32>` in mm/min.

**Jog speeds** (`None`), the same on every model: X and Y `3000`, Z `900`. Source: BambuStudio `StatusPanel.cpp`, the `Ctrl_Axis("X"/"Y", 1.0, ±1/±10, 3000)` and `Ctrl_Axis("Z", 1.0, ±1/±10, 900)` calls. The sender, `DevAxis::Ctrl_Axis` in `DeviceCore/DevAxisCtrl.cpp`, emits `G1 <axis><v> F<speed>`, but only on a printer without `xyz_ctrl` support; one with it gets `xyz_ctrl`, which carries no speed ([REF-MOTO-MQTTCTRL]). bambino always jogs with G-code.

**Maximum feedrates** (`Some(f)` above the bound is refused with `Error::ModelMismatch`; `Some(0)` with `Error::InvalidArgument`). Source: the first element (normal mode; the second is silent mode) of `machine_max_speed_x`, `machine_max_speed_y` and `machine_max_speed_z` in BambuStudio `resources/profiles/BBL/machine/*.json`, in mm/s, multiplied by 60. X and Y are equal on every model.

| Models | X / Y (mm/s) | Z (mm/s) | X / Y (mm/min) | Z (mm/min) |
|---|---|---|---|---|
| A1, A1 mini, A2L | 500 | 30 | 30000 | 1800 |
| P1P, P1S, X1, X1 Carbon, X1E | 500 | 20 | 30000 | 1200 |
| H2D, H2D Pro, H2C, H2S | 1000 | 30 | 60000 | 1800 |
| P2S, X2D | 1000 | 20 | 60000 | 1200 |
| H3C, P3C | 1400 | 35 | 84000 | 2100 |

The H3C and P3C row is from their 0.4 mm nozzle profiles. The H3C's 0.2 mm nozzle profile alone lists 1000 X/Y and 30 Z; bambino's limit is per model and doesn't apply that. Bambu Lab's H3C and P3C spec sheets also give 1,400 mm/s as the toolhead maximum; they don't state a Z speed.

The fallback row for an unrecognized model uses the lowest value of each column (30000 and 1200).

---

---

### 4.2 State Telemetry Decoding [REF-THER-DECODE]

Thermal, configuration, and structural climate performance data are evaluated using specific mathematical unpacking algorithms applied to the raw state telemetry fields mapped in `[REF-MQTT-ENV]`.

#### Temperature Decoding [REF-THER-DECODE]
For models supporting advanced thermal monitoring (such as the heatbed, active chamber heaters, and dual-nozzle extruders on H2D platforms), actual and target temperatures are packed and transmitted as a single composite 32-bit unsigned integer to conserve network bandwidth and indicate active heating states.

The system evaluates the raw telemetry field value to determine the encoding state:
*   **Direct Value (value ≤ `500`)**: The reported integer value represents the raw actual temperature directly in degrees Celsius. The target temperature is implicitly 0 °C (or is tracked via separate target registers).
*   **Composite Packed Value (value > `500`)**: When a heater is active and a non-zero target temperature is set, the field value exceeds 500. The field is transmitted as a single composite 32-bit unsigned integer containing both the target and actual temperatures.

The system must unpack these composite integers dynamically:

*   **Target Temperature**: Extracted by shifting the composite integer right by 16 bits:

    ```text
    target = packed_val >> 16
    ```

*   **Actual Temperature**: Extracted from the lower 16 bits of the composite integer using a bitwise AND mask:

    ```text
    actual = packed_val & 0xFFFF
    ```

##### Bed Temperature Wire Paths
Bed temperature telemetry arrives via different wire paths depending on the hardware generation:
*   **New-gen models (H2, P2, X2 series)**: Bed temperature is reported at `device.bed.info.temp` as a composite-packed integer (values > 500 encode target and actual). The `device.bed.state` field indicates heater state (e.g. `2` = heating).
*   **Old-gen models (P1, A1, X1 series)**: Bed temperature is reported via two direct fields: `print.bed_temper` (actual temperature as a float) and `print.bed_target_temper` (target temperature as a float). These are not composite-packed.

Clients should check `device.bed` first (including the nested `print.device.bed` path used in pushall responses on new-gen models), then fall back to the old-gen direct fields.

New-gen payloads also carry a top-level `device.bed_temp` field, composite-packed identically to `device.bed.info.temp` — a captured payload shows both fields holding the same value. Cross-referenced against `pybambu` (`models.py`, reads only `device.bed.info.temp`) and `Bambuddy`: neither consults `device.bed_temp`, confirming it is redundant wire data, not a distinct fallback source. Clients should ignore it and decode via `device.bed.info.temp` only.

##### Case Study: Bed Temperature Composite Encoding
When the heatbed target temperature and actual temperature are both set to 100°C, the telemetry channel transmits the packed decimal integer `6553700` (which is hex `0x00640064`).
*   `target = 0x00640064 >> 16 = 0x0064` = 100 °C
*   `actual = 0x00640064 & 0xFFFF = 0x0064` = 100 °C

##### Chamber Temperature Target & Heater State Encoding (H2D Series)
On dual-extruder platforms equipped with active chamber heaters (such as the `H2D` series), this composite encoding applies to the chamber temperature parameters (`chamber_temper` and `info.temp` fields). The parser must evaluate the value dynamically:
*   **Value > `500`**: The chamber heater is actively enabled. The value is composite-encoded representing `(target * 65536) + current`.
*   **Value ≤ `500`**: The chamber heater is inactive. The telemetry reports direct Celsius temperature, and the target is implicitly `0`.

##### Chamber Temperature Sensor Availability Constraints
Only specific hardware lines (specifically the `X1C`, `X1E`, `X2D`, `P2S`, `H2C`, `H2D`, `H2D Pro`, and `H2S`) are equipped with physical chamber temperature sensors. For open-frame or entry-level models (specifically the `P1P`, `P1S`, `A1`, `A1 Mini`, and `A2L` series), no physical chamber temperature sensor exists on the toolhead or enclosure bus. Consequently, any `chamber_temper` or `ctc.info.temp` values reported in their telemetry status streams are meaningless static or junk values and must be ignored by state tracking systems.

##### Temperature Operating Limits [REF-THER-LIMITS]
Maximum safe operating temperatures per model, sourced from OrcaSlicer printer configuration files and Bambu Lab product specifications (bambulab.com/en/compare). These limits represent the hardware-enforced maximum values accepted by the firmware for `M104` (nozzle), `M140` (bed), and `M141` (chamber) G-code commands.

| Model | Nozzle Max (°C) | Bed Max (°C) | Chamber Max (°C) | Notes |
| :--- | :--- | :--- | :--- | :--- |
| A1 | 300 | 100 | — | |
| A1 Mini | 300 | 80 | — | |
| A2L | 300 | 80 | — | |
| P1P | 300 | 100 | — | |
| P1S | 300 | 100 | — | |
| P2S | 300 | 110 | — | Has chamber sensor but no active PTC heater |
| X1C | 300 | 120 | — | Bed limit 110°C on 220V, 120°C on 110V |
| X1 | 300 | 120 | — | Same limits as X1C; BambuStudio's X1 and X1 Carbon profiles share every limit field |
| X1E | 320 | 110 | 60 | |
| X2D | 300 | 120 | 65 | |
| H2S | 350 | 120 | 65 | |
| H2D | 350 | 120 | 65 | |
| H2D Pro | 350 | 120 | 65 | |
| H2C | 350 | 120 | 65 | |

#### Dual-Extruder Temperature Routing
On dual-extruder IDEX architectures (such as the H2D), standard telemetry keys are mapped as follows:
*   `nozzle_temper`: Mirrors the actual temperature of the left nozzle (Extruder 1 / Deputy).
*   `nozzle_target_temper`: Mirrors the target temperature of the right nozzle (Extruder 0 / Main).
*   The actual temperature of the right nozzle and target temperature of the left nozzle must be parsed from the `device.extruder.info` array:
    *   Index `0` represents the Right/Main nozzle.
    *   Index `1` represents the Left/Deputy nozzle.

##### Extruder Collection State Bitmask
The `device.extruder.state` field is a 32-bit unsigned integer encoding the physical extruder topology:
*   **Bits 0–3 (low nibble)**: Extruder count (e.g. `2` for dual-nozzle IDEX).
*   **Bits 4–7**: Active extruder index (`0` = Right/Main, `1` = Left/Deputy). `0xF` means the printer is switching extruders and none is active: BambuStudio's `DevExtderSystem::GetExtderById` (`DeviceCore/DevExtruderSystem.cpp`) returns no extruder for it and logs "the extruder maybe changing", which makes its extrude and retract buttons refuse (`StatusPanel::on_axis_ctrl_e_down_10`).

To extract: `extruder_count = state & 0xF`, `active_index = (state >> 4) & 0xF`.

#### Nozzle & Carriage Kinematics
Carriage structural parameters are parsed from `device.nozzle.info` (refer to `[REF-NOZZLE-KEYS]` for raw key mappings). 
*   **Standard & Dual-Nozzle Systems (X1, P1, A1, P2S, H2D, H2D Pro, H2S)**: Actively evaluate extruder carriage IDs `0` (Right/Main) and `1` (Left/Deputy) to track physical temperature offsets and toolhead alignment during IDEX printing operations.
*   **Vortek Tool Changer Systems (H2C)**: Interpret nozzle IDs `16` to `21` strictly as physical hotends resting inside the passive hotend storage rack. The `"stat"` parameter for these rack slots indicates tool status (such as `0` for empty, or bitmask states representing presence, alignment, and locking confirmations).

#### Rack Hotend and Holder Telemetry (H3C, P3C)
**Single-source.** Every layout below is read out of BambuStudio (`DeviceCore/DevNozzleSystem.cpp`, `DeviceCore/DevNozzleRack.cpp`/`.h`, `DeviceCore/DevExtruderSystem.cpp`); no wire capture decodes a non-zero rack job or a non-idle status. Field presence (not meaning) is corroborated by ha-bambulab's `MOCK-H3C.json`: `device.holder` = `{info:1, info2:16355, job:0, pos:2, stat:0, step:[0]}`, `device.nozzle` = `{exist:33488896, hc:511, state:2101248, src_id:255, tar_id:255}`, and per hotend `temp` (17 or 18), `stat` (160 on two hotends, 1 on the rest) and `c_t`.

**Per-hotend, `device.nozzle.info[]`** (`DevNozzleSystemParser::ParseV2_0`):

| Field | Layout |
|---|---|
| `temp` | Always packed: bits 0–15 current, bits 16–31 target, °C. No `> 500` threshold, unlike `extruder.info[].temp`. |
| `c_t` | Hotend switch count (`m_nozzle_switch_count`). |
| `stat` bits 3–4 | Rack temperature state: `0` idle, `1` heating, `2` keeping, `3` cooling (`DevNozzle::SetRackNozzleTempStatus`). Read only on a directly connected rack. |
| `stat` bit 5, bits 6–8 | Inlet filament, as in `has_filament_at_inlet`. Bits 6–8 alone are the engagement (`DevNozzle::GetFilamentEngagementStatus`): `1` suspect, `2` engaged, anything else none; none for a hotend that is not present. |
| `addr_id` | Dock address; position id is `0x10 + addr_id`. |

**Collection, `device.nozzle`:**

| Field | Layout |
|---|---|
| `exist` | Present bitmask indexed by the entry's `id` (`16..=24` on the H3C: `33488896` is bits 16–24). |
| `hc` | Tool-connected bitmask indexed by `addr_id` (`511` is bits 0–8), read into `DevNozzle::m_hc_state`. `DevNozzle::IsToolLostInHolder` is `m_hc_state && !m_is_exist`. BambuStudio defaults both to true when the key is absent; bambino reports not lost instead. |
| `state` bits 4–7 | Rack reading count (`m_reading_count`); `0` means no read. |
| `state` bits 8–11 | Reading index (`m_reading_idx`). |
| `state` bits 13–20 | Reading target (`m_reading_nozzle_id_flag`): `0` none, `0xFF` every hotend, otherwise the position id (`0x10 + addr_id`) of the hotend being read. It is a position id, not a bitmask. |

**Holder, `device.holder`** (`DevNozzleRack::ParseRackInfoV1_0`):

| Field | Layout |
|---|---|
| `stat` | Rack status (`RACK_STATUS_*`): `0` idle, `1` hotend centre, `2` toolhead centre, `3` calibrate hotend rack, `4` wait hotend heating, `5` cut material, `6` unlock hotend, `7` lift hotend rack, `8` place hotend, `9` pick hotend, `10` lock hotend, `11` move, `12` hotend info refresh. `-1`, a missing key and anything out of range read as unknown. |
| `info` | Calibration status (`RackCaliStatus`): `-1` unknown, `0` not calibrated, `1` calibrated. Its presence alone sets the rack type to AB. |
| `info2` | Bit 0 calibrated; bits 1–4 rack type (`0` AB, `1` A = `ZMULTI_A`/AMS 3H, `2` B = `ZMULTI_B`, `3` C). Overrides both `info` readings. `16355` is calibrated, type A. |
| `job`, `step[]` | Rack job code and its step list (integers only). Code meanings are unrecorded. |
| `pos` | Rack position; read only when the rack is not directly connected (type above AB). |

A directly connected rack (`IsDirectConnectedRack`) is any type above AB.

**After a tool change the nozzle temperature can be the parked tool's.** On a P3C (`01.01.00.00`), the value ha-bambulab read from `device.extruder.info[id 0].temp`, or from `nozzle_temper` in a message with no extruder block, followed the tool just parked as it cooled to its 80 °C standby. That lasted 20–40 s after most changes and once about 5 minutes; the target was sometimes wrong too. The mounted tool's own `device.nozzle.info[]` entry, matched by `addr_id`, stayed right. ha-bambulab now reads that entry on the P3C and H3C, and the reporter confirmed the fix on the P3C (its #2490, PR #2498). There is no raw MQTT capture, so which of the two fields is stale is unknown, and the H3C is untested. bambino's getters still read the extruder block. Its cold-extrusion check doesn't depend on the answer (#889): on a rack printer with one extruder (P3C, H3C) `extrude` also refuses while the mounted entry (`id` 0) reports less than 170 °C, whatever the extruder block says. A missing entry, or one without `temp`, leaves the extruder block as the only judge. The H2C is excluded: it mounts two hotends, and its one capture has no `temp` on these entries.

bambuddy reports the same of the H3C: after a swap `nozzle_temper` keeps reporting the hotend put back in the rack, so on a rack printer it ignores `nozzle_temper` and `nozzle_target_temper` and reads `device.extruder.info` (commit `f71e29f87`, #3442; `_update_state` in `backend/app/services/bambu_mqtt.py`). bambino's cold-extrusion check never passes on a rack printer's flat `nozzle_temper`.

**Extruder, `device.extruder.info[].info` bits 11–12** (`decode_extrusion_direction`): `0` idle, `1` extruding, `2` retracting, `3` unknown.

#### Rack Control Commands (H2C, H3C, P3C)
**Single-source and unverified.** Every command below is read out of BambuStudio (`DeviceCore/DevNozzleRackCtrl.cpp`: `DevNozzleRack::CtrlNozzleExchange`, `CtrlRackPosMove`, `CtrlRackPosGoHome`, `CtrlRackConfirmNozzle`, `CtrlRackConfirmAll`, `CrtlRackReadNozzle`, `CtrlRackReadAll`). No capture of any of them, or of the printer's answer, exists, so bambino sends each fire-and-forget (not in `ACK_CORRELATED_COMMANDS`) and the printer's ack is unverified. Each is a `print` command with a fresh `sequence_id`.

| Command | Fields |
|---|---|
| `nozzle_exchange` | `from`, `to`: `0` is the toolhead, `0x10 + n` is rack dock `n` (from 0). `temper_check: false` only when the printer's chamber-temperature check is skipped; absent otherwise. |
| `nozzle_holder_ctrl` | `action`, whose meaning depends on the rack kind (below). |
| `nozzle_info_confirm` | `id`: `0x10 + n` for dock `n`, or `255` for every hotend. (BambuStudio's source comment says "from 0x16" but adds decimal 16.) |
| `holder_nozzle_refresh` | `id`: `0x10 + n`, or `255` with `mode: 1` for every hotend. |

`nozzle_holder_ctrl` `action` by rack kind (`HolderTelemetry::is_direct_connected`):

| `action` | Directly connected rack (H3C, P3C): `DirectRackPos` | H2C AB rack: `RackABPos` / `CtrlRackPosGoHome` |
|---|---|---|
| `0` | centre | home |
| `1` | up | row A on top |
| `2` | down | row B on top |

**What BambuStudio guards** (the client methods in `src/client/rack.rs` refuse in the same states):

* Every command but `nozzle_info_confirm` first shows "The toolhead and hotend rack may move" (`CheckRackMoveWarningDlg`). bambino leaves the warning to the caller.
* `nozzle_exchange` always has the toolhead on exactly one side (`take_hotend` and `place_hotend` in `PageHotend.cpp`). What the firmware does with a dock-to-dock or toolhead-to-toolhead move is unknown; the client methods refuse both.
* `nozzle_exchange` taking a rack hotend with filament at its inlet on a directly connected rack: `MachineObject::check_chamber_soft_temp` asks the user to confirm when the chamber is within 5 °C of the filament's softening temperature (`43` for an unknown filament), then resends with `temper_check: false`. The softening temperature comes from slicer presets, which bambino does not have, so the check is not reproduced; the default method leaves `temper_check` out and the printer checks. `temper_check: false` skips the printer's chamber-temperature check and is sent only by the explicitly named method.
* Motion commands (`move_row`, the rack move widgets): refused while the rack is reading (`nozzle.state` reading count above 0) or its status is neither idle nor unknown (`wgtHotendRackControl`, `HotendRack/ViewModelActions`). The H2C controls require the AB rack type (`require_ab_rack`).
* `holder_nozzle_refresh` for all (`DevNozzleRack::CtrlCanReadAll`): not printing (`is_in_printing`), not upgrading (`is_in_upgrading`), a hotend on the rack or on the main extruder (`MAIN_EXTRUDER_ID`, id 0; a hotend on id 1, such as the H2C's fixed left one, doesn't count), no filament change (`ams_status` main state `1`) or extruder busy loading (`device.extruder.state` bit 19, `DevExtderSystem::IsBusyLoading`), reading count `0`, rack status exactly idle.
* Single `holder_nozzle_refresh` (`CrtlRackReadNozzle`): the hotend exists (`addr_id` match) and is a hotend tool.
* Sending a print (`SelectMachineDialog::CheckErrorRackStatus`, `SelectMachine.cpp`, from `update_show_status`): Send is disabled while the rack is reading (reading count above 0) or its status is above idle (`1..=12`; its comment says `1..11`); an unknown status passes, so that a rack that hasn't reported yet isn't blocked. It applies to every job, a file already on the printer included, on a printer whose `fun` bit 60 says it has a rack (`DevNozzleSystem::SetSupportNozzleRack`). `start_print` refuses in the same two states on a model whose quirks row has a rack (H3C, P3C, H2C). Single source (bambuddy has no such check), and what the firmware does with a job sent in these states is unknown. The same function also blocks a directly connected rack with no hotend on the toolhead or the rack, which `start_print` does not check.

**bambino is stricter than BambuStudio on the motion commands.** BambuStudio sends on an unknown rack status and on an unobserved print state. The client methods refuse unless, on the current connection, a full status report has arrived, the print state was reported and is not busy, and the rack reported `device.holder.stat` idle. Values cached from an earlier connection don't count, since a print may have started meanwhile (ha-bambulab also requires both again after a disconnect: `HotendRack.invalidate_control_state` in `pybambu/models.py`). They also apply the reading-count refusal to `nozzle_exchange` and the single `holder_nozzle_refresh`, whose BambuStudio handlers (`PageHotend.cpp`, `CtrlNozzleExchange`, `CrtlRackReadNozzle`) don't check it; a missing count passes. ha-bambulab's H3C, P3C and H2C captures all carry `device.holder` (the H2C's with `info` and no `info2`, so it reads as rack type AB); until it has been reported on the current connection, the methods refuse. `nozzle_info_confirm` is gated only on rack presence and dock range.

bambino does not model the upgrade state, so that condition of `CtrlCanReadAll` is not applied.

#### Fan Speed Telemetry Step-to-Percentage Conversions [REF-CLIM-FANS]
The speed values for the cooling fans (excluding the X2D secondary auxiliary fan) are reported on the MQTTS status channel as discrete step integers on a scale of `0` to `15` (mapped in `[REF-CLIM-FANS]`). Receiving applications must map these steps (`S`) to standard percentage values:

```text
percentage = round(S * 100 / 15)   # ≈ round(S * 6.67)
```

*   **Secondary Auxiliary Fan (port 10; right side on X2D, left side on P2S and H3C, see [REF-CLIM-FANS] in chapter 3)**: Mapped to `device.airduct.parts` with `id: 160`. The `"state"` parameter of this part object represents the actual speed directly as an integer percentage value (`0` to `100`) and does not require step conversion.
*   **Every fan, on a printer that lists airduct modes**: `device.airduct.parts` also carries part cooling (`16`), auxiliary (`32`) and chamber exhaust (`48`) as percentages, and is the better source; see [REF-CLIM-FANS] in chapter 3.

##### Fan Oscillation Telemetry Artifacts
Due to discrete 0–15 PWM-step quantization within the physical fan controller, the reported fan speed value in telemetry may oscillate rapidly between adjacent integer steps when trying to maintain fractional target speeds. Downstream systems parsing this status stream must handle this oscillation to prevent interface flickering or false fan speed alert triggers.

---

### 4.3 Over-the-Wire Control G-Code Streams

The following raw G-code command sequences are serialized and transmitted within the `"param"` field of the `gcode_line` JSON envelope defined in `[REF-MQTT-LIFECYCLE]`.

#### Manual Bed and Nozzle Temperature Targets
Sets the target temperature of the heatbed to 60°C:
```gcode
M140 S60
```
Sets the nozzle target to 220°C on a printer with one extruder (every single-nozzle model, and the H3C and P3C, which swap hotends onto one extruder):
```gcode
M104 S220
```
**No `T` word there: an H3C ignores `M104 T0 S220`** while the command still succeeds (bambuddy #3962, seen on an H3C). BambuStudio (`MachineObject::command_set_nozzle`) and bambuddy (`BambuMQTTClient.set_nozzle_temperature`) both send the plain form when the printer has one extruder.

Sets the Right/Main hotend (T0) to 220°C on a printer with two extruders (H2D, H2D Pro, X2D, H2C); `T1` is the Left/Deputy:
```gcode
M104 T0 S220
```
bambuddy sends this form too. BambuStudio instead sends a JSON command there (`MachineObject::command_set_nozzle_new`): `{"print":{"command":"set_nozzle_temp","extruder_index":0,"target_temp":220}}`, with a rack position id of `0x10` or above sent as `id - 0x10`. bambino keeps the G-code.

#### Manual Active Chamber Temperature Target
Sets the target temperature of the active chamber heating loop to 45°C (supported on enclosed models equipped with active PTC chamber heaters: `X1E`, `X2D`, `H2S`, `H2D`, `H2D Pro`, `H2C`). Note: `P2S` has a chamber temperature sensor and airduct-based heat retention but no dedicated PTC heater element — `M141` is silently ignored by P2S firmware:
```gcode
M141 S45
```

#### Manual Fan Speed Controls
Configures fan PWM duty cycles on a standard scale of `0` (off) to `255` (maximum speed).

Sets the part cooling fan speed to 100%:
```gcode
M106 P1 S255
```
Sets the port-2 auxiliary fan speed to approximately 50% (left side on X2D, right side on P2S and H3C):
```gcode
M106 P2 S128
```
Sets the chamber exhaust/filtration fan speed to 100%:
```gcode
M106 P3 S255
```
Sets the second auxiliary fan (port 10, X2D/P2S/H3C; right side on X2D, left side on P2S and H3C) speed to 100%:
```gcode
M106 P10 S255
```

#### Manual Relative Axis Movement
Performs manual positioning on the Z-axis. To ensure safe execution during an `IDLE` state, motion blocks wrap relative commands with travel limit registrations:
```gcode
M211 S
M211 X1 Y1 Z1
M1002 push_ref_mode
G91
G0 Z10.00 F3000
G90
M1002 pop_ref_mode
M211 R
```
*   `M211 S` / `M211 X1 Y1 Z1` / `M211 R`: Save the soft-endstop state, enable it on all axes, and restore the saved state after the move — BambuStudio's own jog sequence (`src/slic3r/GUI/DeviceCore/DevAxisCtrl.cpp`), so the printer's `M211` setting is left as it was. **Does not actually protect against crashes** — confirmed via real H2D hardware testing (bambuddy #2579, 2026-07-16) that firmware does not enforce software travel limits on G-code received over MQTT, regardless of `M211` state. The only real protection here is bambino's own client-side `z_max` distance cap on the single relative move (bounds how far one command can travel, not true position-aware crash prevention — the printer reports no absolute axis position over MQTT).
*   `M1002 push_ref_mode` / `pop_ref_mode`: Isolates and restores coordinate references to prevent frame shifting.
*   `G91` / `G90`: Switches to relative positioning for the move, then restores absolute mode.

#### Manual Material Extrusion [REF-GCODE-EXTRUDE]
Enables relative extruder positioning and commands the active extruder drive gear to feed filament. With no arguments `PrinterClient::extrude` feeds 10.0mm at 900mm/min:
```gcode
M83
G0 E10.00 F900
```
A negative length retracts (`G0 E-10.00 F900`). `PrinterClient::retract` sends that with no arguments: it ignores the sign of its length (default 10.0mm, Studio's "up" button) and always passes it to `extrude` as negative, so every rule below applies to it unchanged.

*   **Defaults** are BambuStudio's extrude button: `StatusPanel::on_axis_ctrl_e_down_10` / `on_axis_ctrl_e_up_10` (`StatusPanel.cpp`) and `run_extrude` (`DeviceWeb/ViewModels/DevicePage/ControlPanel/ViewModelActions.cpp`) send `Ctrl_Axis("E", 1.0, ±10.0, 900)` ("down" is +10 and extrudes, "up" is -10 and retracts), which `DevAxis::Ctrl_Axis` (`DeviceCore/DevAxisCtrl.cpp`) formats as `M83 \nG0 E%0.1f F%d\n`. bambino keeps two decimals and no space after `M83`. Studio sets no cap on the length, and neither does bambino.
*   **"np" firmware: `set_extrusion_length`.** When `is_enable_np` is set Studio sends `{"print": {"command": "set_extrusion_length", "sequence_id": "<n>", "extruder_index": <active extruder id>, "length": <int>}}` instead (`StatusPanel::on_axis_ctrl_e_up_10` / `on_axis_ctrl_e_down_10`, `run_extrude`, and `MachineObject::command_extruder_control` in `DeviceManager.cpp`, which sends `(int)val`). The branch reads `is_enable_np` only, not `is_enable_ams_np` (`flag3` bit 9, the RFID selector); `is_enable_np` is `cfg`, `fun`, `aux` and `stat` all present in `print` (`check_enable_np`). There is no feedrate field, and Studio parses no reply, so the command settles on publish and is not ack-correlated. bambino: `PrinterTelemetry::reports_np_payload` (the probe alone, unlike `reports_np_format`) feeds a cache with the same sticky rules; `extrude` sends `set_extrusion_length` when it is `Some(true)` and G-code otherwise, including before any `push_status` has been seen (Studio's flag is false until a report sets it, the opposite default to `scan_rfid`). Length is truncated toward zero, a length under 1 mm in magnitude is refused, an explicit feedrate is validated and then dropped, and `extruder_index` is the active extruder (0 without extruder state). **Source split:** bambuddy (`extruder_jog`, `backend/app/api/routes/printers.py`) sends the G-code `M83` / `G1 E<d> F300` / `M82` to every model with no np check, and open-bamboo-networking (`research/12.04-temps-extruder.md`) records the `set_extrusion_length` shape as "Not live-probed". BambuStudio wins where they disagree, so bambino follows it. **The np path is unverified on hardware.**
*   **Cold-nozzle gate.** Studio refuses unless the current extruder is at or above `TEMP_THRESHOLD_ALLOW_E_CTRL` (170 °C, a `#define` in `StatusPanel.cpp`): "Please heat the nozzle to above 170 degree before loading or unloading filament." The current extruder is `GetCurrentExtder()`; bambino uses the active index of `device.extruder.state`. `run_extrude` also lets a Bowden extruder with no filament loaded through; bambino does not. With no nozzle temperature seen yet, bambino warns and sends. On a P3C or H3C it also refuses on a cold mounted `device.nozzle.info[]` entry, which Studio doesn't check (see "After a tool change" above).
*   **Per-model E speed cap.** An explicit feedrate above the model's `machine_max_speed_e` (first, normal-mode element, mm/s, times 60; `resources/profiles/BBL/machine/*.json`) is refused. It is 30 mm/s (1800 mm/min) for A1, A1 mini, A2L, P1P, P1S, X1, X1 Carbon, X1E, H2S, P2S, H3C, P3C and X2D, and 50 mm/s (3000 mm/min) for H2D, H2D Pro and H2C. An unrecognized model takes 30. bambino: `ModelQuirks::max_extrude_feedrate`.

#### Active RFID Tag Scan [REF-GCODE-RFID]
Instructs the physical AMS slot corresponding to the global tray index to execute an active feed and RFID identification scan:
```gcode
M620 R{global_tray_index}
```

This is the form for firmware without BambuStudio's "np" payload format (its `is_enable_np` / `is_enable_ams_np` flags; Studio never expands "np", and it is unrelated to the MQTT version, which is 3.1.1 throughout). BambuStudio sends it only when the printer shows neither np signal — `cfg`, `fun`, `aux` and `stat` all present in `print` (`check_enable_np`, `DeviceManager.cpp`) or `flag3` bit 9 set (`is_enable_ams_np`, `DeviceManager.cpp`) — and sends the MQTT `ams_get_rfid {ams_id, slot_id}` otherwise (`StatusPanel.cpp`). Firmware without the np format acks `ams_get_rfid` and does nothing. No firmware release note marks the switch, so version tables (ha-bambulab's `Features.AMS_READ_RFID_COMMAND`) are not a valid selector. Both upstreams refuse the scan while filament is loaded to the toolhead (bambuddy: `tray_now != 255`).

#### LED, Airduct, and Buzzer Systems
The high-level JSON command envelopes for controlling enclosure lighting, airduct directional dampers, and buzzer alarms (`ledctrl`, `set_airduct`, `print_option`, and `buzzer_ctrl`) are transmitted directly via the MQTTS API schemas documented in `[REF-MQTT-LIFECYCLE]`.

*   **LED Systems**: Carriages and enclosures utilize dual physical light strips (`chamber_light` and `chamber_light2`) to provide illumination for camera-exposure and structural monitoring.
*   **Airduct Climate Systems**: `set_airduct` switches the airduct between modes. ModeId `0` (Cooling) "is suitable for printing PLA/PETG/TPU materials and filters the chamber air", ModeId `1` (Heating) "is suitable for printing ABS/ASA/PC/PA materials and circulates filters the chamber air", ModeId `2` is Exhaust, and ModeId `3` (Full Cooling) "is suitable for printing PLA/TPU materials. In this mode, the printouts will be fully cooled." (BambuStudio `AIR_DUCT`, `DeviceCore/DevFan.h`, and `Widgets/FanControl.cpp`). BambuStudio hides Exhaust from its mode list (`DevFan::ParseV3_0`); bambuddy implements only `0` and `1` (`set_airduct_mode`, `bambu_mqtt.py`). Mode `2` is probably the firmware-selected airflow for laser work (inferred); see `03_mqtt_telemetry.md` for the evidence. The printer reports available modes via `device.airduct.modeList` and the current mode via `device.airduct.modeCur`. Each `modeList` entry is `{"modeId": N, "ctrl": [...], "off": [...]}`, where `ctrl` and `off` are part ids as in `parts[].id` (ha-bambulab `tests/pybambu/X2D.json`: mode 0 `ctrl` `[16, 32, 160, 48]`, mode 1 `[16, 160, 48]`). BambuStudio `DevFan::ParseV3_0` shifts each right by 4 to a fan port, and `FanControlNew::update_mode` (`Widgets/FanControl.cpp`) shows a fan as **Off** when it is in the current mode's `off`, **Auto** when it is not in `ctrl`, and controllable otherwise; an `M106` to an Off or Auto fan is ignored. ha-bambulab applies the `off` half to one fan (`secondary_aux_fan_locked_off`, part `160` in heating mode on the P2S). bambino: `AirductCollection::fan_control`. Supported on: `H2S`, `H2D`, `H2D Pro`, `H2C`, `P2S`, `X2D` (confirmed by pybambu `Features.AIRDUCT_MODE` and `AIRDUCT_MODES` constant).
*   **Prompt Sound Notifications**: Configures onboard speaker prompt sounds during user-facing events. Supported on: `A1`, `A1 Mini`, `A2L` (confirmed by Bambu Studio profiles `support_prompt_sound`).
*   **Buzzer Alerting Systems**: The physical fire alarm buzzer module operates under strict safety limits, allowing silent, triggered alarm, or attention beeping states depending on firmware events. Supported on: `H2S`, `H2D`, `H2D Pro`, `H2C` (confirmed by pybambu `Features.FIRE_ALARM_BUZZER`).

#### External Tool Mount Telemetry (`device.ext_tool`)
On models supporting laser engraving or cutting attachments, the `device.ext_tool` object reports the current state of the externally mounted tool:
*   `mount`: Mount detection state (`0` = not mounted, `1` = mounted).
*   `type`: Tool type code string identifying the mounted accessory (`"LB00"` = 10W laser module, `"LB01"` = 40W laser module, `"CP00"` = cutting/plotting module).
*   `calib`: Calibration state indicator.
*   `low_prec`: Low-precision mode flag (boolean).
*   `th_temp`: Thermal head temperature of the mounted tool.
*   `mount_3d`: 3D print head mount state (tracks whether the standard FDM printhead is installed alongside or instead of the external tool).

---

### 4.4 Mechanical & Firmware Quirks

#### Axis Homing State Detection [REF-MOTO-HOME]
The per-axis homed state is reported via `home_flag` bits 0–2 in MQTT telemetry (see [REF-HOMEFLAG] for the full bitmask). The firmware does **not** reject motion gcode (`G0`, `G1`, `G91`) when axes are unhomed, and there is no magnitude-based limiting either — relative moves up to 20mm (tested on a P1S, both the bed-on-Z axis and the toolhead X/Y axes) execute the full requested distance without a valid coordinate frame. Homing enforcement exists only at the UI/slicer layer (touchscreen, OrcaSlicer), which checks `home_flag` client-side before allowing a jog — the firmware provides no backstop. Clients must check homed state before dispatching motion commands and block or warn at the application layer. During a `G28` homing sequence, `mc_print_sub_stage` transitions `0 → 1` (homing in progress) and back to `0` (homing complete) — observed via wire capture on a P1S. This field is **not homing-exclusive**: Bambuddy's independent reverse-engineering (`backend/app/services/bambu_mqtt.py`) documents the same field as a filament-change step indicator, used by OrcaSlicer/BambuStudio to track progress during filament load/unload. BambuStudio's own source (`DeviceManager.cpp`) only stores the raw int with no semantic dispatch, offering no corroboration either way. Treat a `0 → 1 → 0` transition as evidence of homing, not proof — corroborate against `home_flag` bits 0–2 (unhomed → homed) when disambiguating from an unrelated filament-change event matters. **Transient, not sustained**: a P1S probe run (`bambino-cli probe -t home_axes_with_busy_check`, run against a printer already several seconds into a UI-triggered `G28`) observed `mc_print_sub_stage` already back at its rest value while `home_flag` still showed all three axes unhomed — i.e. the `0 → 1` pulse occurs near the *start* of the homing cycle and reverts well before the ~20–40s cycle completes; it does not stay `1` for the cycle's duration. Do not gate "is currently homing" logic on observing `mc_print_sub_stage == 1` at an arbitrary later point — a client connecting partway through an externally-triggered home will likely miss the pulse entirely. `home_flag` (not all set, for the cycle's full duration) is the only field safe to use for that purpose. **Homing duration depends on physical starting position, not command origin**: two `bambino-cli probe -t home_axes_with_busy_check` runs measured 24s and 72s respectively — the 72s run had the bed positioned further from home, requiring more travel. Phase 8's self-triggered G28 data (P1S, n=6) was bounded at ~46s from typical starting positions; a printer with the bed near its lower limit can take considerably longer. 72s nearly halves the margin against `wait_for_homing()`'s 90s internal cap regardless of whether the command originated from this library or the touchscreen. If consumers may use `wait_for_homing()` from extreme bed positions, exposing `HOMING_WAIT_TIMEOUT_SECS` as a configurable parameter would be prudent.

#### MQTT-Native Motion Commands on Newer Models (Unverified) [REF-MOTO-MQTTCTRL]
Models that advertise support via the `fun` capability bitmask can dispatch homing and jogging as structured JSON commands instead of raw G-code: `{"print":{"command":"back_to_center","sequence_id":...}}` for homing (capability bit 32), and `{"print":{"command":"xyz_ctrl","axis":"X"|"Y"|"Z","dir":1|-1,"mode":0|1,"sequence_id":...}}` for jogging (capability bit 38). Source: Bambu Lab's official BambuStudio slicer (`DevAxisCtrl.cpp`) — not independently verified against any printer via wire capture. The `fun` field is absent entirely from P1/A1 ESP32-RTOS telemetry, so these commands are presumed unsupported on those models, but this is inferred from capability-flag absence, not confirmed by testing. Whether the firmware applies different homed-state or safety enforcement to this path versus raw G-code is unknown.

#### Z-Axis Homing Crash Hazards (Bed-on-Z vs. Bed-Slinger)
*   **Bed-on-Z Models (X1, P1, H2, P2S series)**: The build plate moves down on the Z-axis to increase nozzle clearance. Manual homing **must strictly be dispatched as a bare `G28` command**. This initiates the safe factory sequence: parking the XY toolhead prior to raising the Z bed. Transmitting restricted axis constraints (such as `G28 Z`) bypasses this safety check, causing the bed to drive immediately upward. If the toolhead is positioned over the build area, this results in a high-force nozzle collision with the plate.
*   **Bed-Slingers (A1, A1 Mini)**: The Z-axis controls toolhead height, not build plate position. The **G-code sign means the same thing on every model**: `Z+` opens the nozzle-to-bed gap and `Z-` closes it, whether that moves the bed down (bed-on-Z) or the toolhead up (bed-slinger). `G1 Z-10` on an A1 drives the hotend down toward the print surface, exactly as it drives the bed up toward the nozzle on a P1S. Only a UI that labels its buttons "bed up"/"bed down" needs a per-model flip, and that flip belongs in the UI, not in the G-code sent. *(Verification source: BambuStudio `DevAxisCtrl.cpp` flips the sign only to map its bed buttons; bambuddy issue #1334 removed its A1 sign inversion for the same reason.)*

#### No Soft-Limit Enforcement at Physical Travel End (P1S)
Even when fully homed, commanding further travel in the direction of a physical limit that has already been reached (e.g., continuing to jog the bed down on a bed-on-Z model after it has bottomed out) does not halt or reject the motion command. The firmware does not detect or prevent this — the motor simply grinds against the physical stop. Homed state alone does not imply the requested relative move is within safe physical travel range.

#### Physical Safety Fan Controls Override Lock
To protect against thermal creep, heatbreak clogging, or premature filament melting inside the cold zone of the extruder assembly, the motion-controller board enforces strict thermal-switch overrides. Manual speed overrides (`M106`) targeting the hotend fan (`heatbreak_fan`) are ignored by the queue during active print jobs or whenever the hotend temperature is 50°C or higher.
