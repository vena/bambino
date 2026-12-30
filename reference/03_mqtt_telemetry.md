# Chapter 3: Local Broker Control & State Telemetry

---

### 3.1 Network Boundary & Interface Parameters [REF-MQTT-CONN]

Local broker interaction occurs via MQTT over TLS (MQTTS) on Port `8883`. The local broker handles direct telemetry publishing and is the gateway for commands written to the printer's state machines.

#### Connection Parameters
*   **Host Port**: `8883`
*   **MQTT Authentication**:
    *   **Username**: `bblp`
    *   **Password**: `<access_code>` (The case-sensitive 8-character LAN access code, exactly as displayed — it may contain lowercase letters; see `01_network_discovery.md`, Authentication Credentials)
*   **Topic Topology**:
    *   **Publish Topic (Command channel)**: `device/{serial_number}/request`
    *   **Subscription Topic (Status channel)**: `device/{serial_number}/report`
*   **Quality of Service (QoS)**: QoS `1` (At Least Once) is mandatory for outbound requests. The local broker ignores QoS `0` payloads when processing high-volume status broadcasts.
*   **Clean Session Protocol**: Connections must negotiate Clean Session = True. Re-establishing a connection with a dirty session can trigger a re-delivery of duplicate QoS 1 commands, resulting in memory heap corruption or SD card read-write faults on the printer.
*   **Client ID Uniqueness**: Each connection must use a unique MQTT client ID. If a prior connection's TCP socket has not fully torn down, a reconnect using the same client ID forces the broker to disconnect the stale session, potentially losing in-flight QoS 1 messages. Appending a monotonic counter or random suffix to the client ID (e.g., `bambino_{serial}_{counter}`) avoids stale session conflicts.
*   **Connection Staleness Monitoring**: The printer's broker does not reliably deliver TCP-level connection reset notifications when the physical network link degrades. Clients must implement a general liveness monitor that triggers a forced reconnect if no packets of any kind (PUBLISH, PUBACK, PINGRESP) are received within 60 seconds. This is independent of the write-channel zombie detection described in [REF-MQTT-ZOMBIE].
*   **Broker In-Flight Limits & PUBACK Latency**: The printer's onboard broker exhibits substantial latency in returning PUBACK confirmations when processing multiple consecutive QoS 1 command payloads. To prevent command queue saturation and transaction stalls on the secure channel, the connecting peer must allow at least 200 concurrent unacknowledged in-flight packets before blocking transmission.
*   **Request Topic Subscription Rejection**: Some printer MQTT brokers (such as the P1S and A1 series) reject active client subscriptions to the request topic (`device/{serial_number}/request`) by abruptly terminating the TCP connection. Clients must restrict subscriptions exclusively to the report topic.

---

### 3.2 State Telemetry Payload Schema (The Read Stream) [REF-MQTT-ENV]

Status telemetry structures, string emission anomalies, and task-ID overflow limits are processed via the primary status channel.

**`plate_idx`** identifies which plate of a multi-plate 3MF the current job was sliced for. A consumer needs it to pull the right plate's metadata — thumbnail, filament list, bed temperature — out of the project file, since a 3MF indexes per-plate data on exactly this (`Metadata/plate_<N>.png` and friends).

**It is authoritative over the 3MF's own `slice_info`.** A printer can retain or reuse a 3MF whose embedded `slice_info` names a different plate, so a consumer that trusts the archive over this field renders a stale thumbnail. Prefer `plate_idx` whenever it is present and non-zero. *(Verification source: ha-bambulab PR #2067, whose cover-image path takes `plate_idx` over the archive's index metadata for exactly this reason.)*

**P1 and A1 printers don't send `plate_idx`.** A P1S printing a job sent from Bambu Studio over LAN reported `gcode_file` and `subtask_name` but no `plate_idx` in its `pushall` (2026-10-15). ha-bambulab's mock reports agree: present for H2C/H2D/H2S, P2S, X1C and X2D, absent for A1, A2L and P1P. Without it, BambuStudio's `MachineObject::parse_json` takes a local job's plate from `gcode_file`, as the number between its last `_` and last `.` (`snaps_plate_3.gcode.3mf` → 3), and `PartSkipDialog::DownloadPartsFile` falls back to plate 1 when that fails too. A file named without `_plate_N`, like the P1S job above (`benchy-multiobject-test.gcode.3mf`), gives no number, and the name is user-editable anyway; bambuddy's `resolve_plate_id` regex (`plate_(\d+)\.gcode` over `gcode_file`) has the same limits and falls back to plate 1 (their #1166).

Two exact sources remain, both checked on the P1S (2026-10-15, plate 2 of a two-plate project sent from Bambu Studio):

*   **The start command's echo.** The printer echoes the `project_file` command on the report topic with `"param":"Metadata/plate_2.gcode"`, `file`, `url` and `"result":"success"`, before `gcode_state` leaves `IDLE`. Exact, but only a client connected at that moment sees it, and **a print started from the printer's screen produces none** (P1S, plate 2 of the same two-plate file chosen on the screen: no `project_file` frame, `gcode_file` and `subtask_name` both `multi2.gcode.3mf`). For such a print the file is the only source, and a file with G-code for several plates leaves the plate unknown.
*   **The file.** The sent `.3mf` keeps every plate's images under their own numbers (`plate_1.png`, `plate_2.png`, `pick_1.png`, `pick_2.png`), so the images can't tell which plate prints, but it holds G-code, and a `Metadata/plate_N.gcode.md5`, for the sent plate only. Both exporters write all the `.md5` members in one loop before the first `.gcode`, just past the front section (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]). A file with G-code for one plate names the plate being printed; one with several can't say. Checked on the P1S with the same project exported through Bambu Studio's "Export all plate sliced file": `gcode_plates` read `[1, 2]` from the first 28 672 bytes (`bambino-cli files job`).

`Telemetry::job_plate` and `read_running_job_images` (`src/client/job.rs`) use, in order: `plate_idx`, the echoed start command for the running `gcode_file`, the file's single G-code plate, and otherwise no plate at all.

**`subtask_name` also carries the printer's own internal jobs.** A consumer asking "is this a real user print?" must filter these four names out:

*   `auto_cali_for_user`
*   `auto_pa_line_calib_mode`
*   `pa_line_calib_mode` — manual flow dynamics
*   `pa_pattern_calib_mode` — manual flow dynamics

The last two are the ones most easily missed: bare subtask names with no `/usr/` path and **no `auto_` prefix**, so a filter keyed on the prefix or the path lets them through as user prints. Match the four **exactly**, after normalizing path, suffix and case — never on a `pa_` stem, or a user's own `pa_bracket.3mf` gets swallowed with them. *(Verification source: bambuddy issue #2957 and its follow-ups.)*

**The printer does not echo a dispatched `subtask_name` verbatim.** A consumer matching the echo against what it sent must allow for three things:

*   **Spaces become `_`**, including a leading or trailing space: `Part ` is echoed as `Part_`.
*   **Long names are truncated** at about 100 characters and marked with a trailing `...`. The cut is not a fixed character count (a name with multibyte characters came back at 98), so match the marker, not a length.
*   **A print started from the printer's own screen** reports the file's full name, `.3mf` extension included, as `subtask_name` on the P1S. A dispatched print reports whatever the client sent.

*(Verification source: bambuddy `main.py` `_normalise_subtask_name` / `_SUBTASK_TRUNCATION_MARKER`, issues #2829, #3241 and #3009; single source.)*

**X2D, H2C and P2S name a screen-started print differently.** There `subtask_name` is the project title, `<metadata name="Title">` in the file's `3D/3dmodel.model`; only when the title is empty is it the file's base name, **without** the `.gcode.3mf` extension (`V1 - 12mm Height.gcode.3mf` → `"V1 - 12mm Height"`). With a title set, the file name is reported nowhere: on the H2C and P2S, `gcode_file` reads `/data/Metadata/plate_N.gcode`. The printer's own `project_file` report of a screen start carries `subtask_name: ""`; the name arrives in the next `push_status`. Do not derive a file name from either field without knowing the model. *(Verification source: open-bamboo-networking `research/12.01.01-fields-job.md`, X2D 2026-10-25 / 2026-11-02 and H2C `01.02.00.00`. P2S `01.03.00.00`: ha-bambulab #2421, a file `BaumNapf_-_Normal_-_11cm.gcode.3mf` reported as its title `Eck Baumnapf`, and #2417. The P2S reports cover the title only, not the empty-title case or the `project_file` report.)*

```json
{
  "print": {
    "gcode_state": "RUNNING",
    "gcode_file": "/Metadata/plate_1.gcode.3mf",
    "subtask_name": "MyPrintJob",
    "subtask_id": "14852932",
    "plate_idx": 2,
    "mc_print_sub_stage": 0,
    "mc_percent": 10,
    "layer_num": 12,
    "total_layer_num": 120,
    "mc_remaining_time": 3600,
    "spd_lvl": 2,
    "spd_mag": 100,
    "home_flag": 131072,
    "sdcard": true,
    "wifi_signal": "-52dBm",
    "print_type": "local",
    "lights_report": [{"node": "chamber_light", "mode": "on"}]
  }
}
```

#### Dual-Location Device Telemetry
The `device` sub-object containing nozzle, extruder, airduct, CTC (chamber temperature controller), bed, and ext_tool telemetry appears at two distinct wire locations:
*   **Top-level `{"device": {...}}`**: Sent as incremental updates (e.g., nozzle info pushes, airduct state changes).
*   **Nested `{"print": {"device": {...}}}`**: Included inside `pushall` responses on H2, P2, and X2 series models.

Both locations use the identical schema. Clients must merge data from both paths into a unified device state representation.

#### Telemetry Field Specifics
1.  **gcode_state**: Indicates the high-level operational state of the printer (such as `IDLE`, `RUNNING`, `PAUSE`, `FINISH`, `FAILED`).
2.  **mc_percent**: Motion controller progress percentage (integer, 0 to 100). This is the authoritative progress field. **It keeps the previous print's value while the next one prepares**: an A1 mini still read 100 in `PREPARE` and reset once the print was `RUNNING`, so treat it as 0 while `gcode_state` is `PREPARE` or `SLICING`, as ha-bambulab does (its PR #2353).
3.  **spd_lvl / spd_mag**: Active speed profile level (`1`=Silent, `2`=Standard, `3`=Sport, `4`=Ludicrous) and speed magnitude as a percentage of the nominal feedrate.
4.  **stat**: Hexadecimal bitmask string used on P2S, X2D, and H2 series models to track sensor states such as the enclosure door open sensor (bit 23). See §3.2.1 for door sensor routing details.
5.  **lights_report**: Array of `{"node": "<strip_name>", "mode": "<on|off|flashing>"}` objects reporting the current state of chamber, work, and heatbed light strips.
6.  **print_type**: Print source identifier string (`"cloud"`, `"local"`, `"idle"`, `"system"`). `"system"` marks a job the printer runs for itself, and the only producers any source names are calibration runs: the calibration sweep below (`subtask_name` `"auto_cali_for_user_param.gcode"`, P1S capture) and flow dynamics calibration (BambuStudio `MachineObject::is_in_extrusion_cali`, `DeviceManager.cpp`, matches `print_type == "system"` with a `gcode_file` containing `extrusion_cali`). BambuStudio treats every `"system"` job as calibration (`PrintingTaskPanel::enable_partskip_button`, `StatusPanel.cpp`, disables part skip for it); bambuddy never reads `print_type`, and ha-bambulab only validates it against the same four values (`PRINT_TYPE_OPTIONS`, `pybambu/const.py`). **Jobs started from the printer's own screen** (P1S, 2026-10-31, `bambino-cli print-type-probe`):

    | Job | `print_type` | `gcode_state` | `subtask_name` |
    | :--- | :--- | :--- | :--- |
    | Filament load / unload | stays `"idle"` | stays `IDLE` | unchanged |
    | Calibration (the P1S has one option, which runs the whole suite) | `"system"`, then `"idle"` at the end | `RUNNING` → `FINISH` | `"auto_cali_for_user_param.gcode"` |
    | Print from the printer's file list | `"local"`, then `"idle"` at the end | `PREPARE` → `RUNNING` (→ `PAUSE` → `RUNNING`) → `FINISH` | the file name |
    | AMS drying | stays `"idle"` | stays at the previous job's `FINISH` | the previous job's name, kept |

    So on a P1S only calibration reports `"system"`; load, unload and drying are not jobs at all, and a screen-started print is `"local"`, like one sent over LAN. The calibration run carried `print_type` in an incremental push, so a change during the other jobs would have shown. `print_type` returns to `"idle"` when a job finishes, while `subtask_name` keeps the last job's name. The P1S has no cold pull or separate nozzle-wipe job; other models are unchecked.
7.  **sdcard**: The top-level `sdcard` field is a permissive truthy check covering boolean, integer, or string (`HAS_SDCARD_NORMAL`) formats depending on firmware; it can't report a degraded card. BambuStudio reads three signals and the later one wins (`DeviceManager.cpp`): this flag (`DevStorage::ParseV1_0`, `:3089`), then `home_flag` bits 8–9 (`parse_home_flag`, `:1075`), then on "np" firmware `aux` bits 12–13 (`:4514`). bambino's `PrinterTelemetry::sdcard_status()` follows that precedence. bambuddy reads only this flag, stating that heartbeat pushes clear `home_flag` bits 8–9 with a card inserted (`bambu_mqtt.py`); BambuStudio, authoritative where the two disagree, reads the bits on every frame carrying `home_flag`, so that claim is recorded here as bambuddy's own observation, not confirmed.
8.  **gcode_file Emission Anomaly**: The `gcode_file` property does not strictly guarantee a `.gcode` path. On certain firmwares (such as P1S `01.10.00.00`), the printer transmits the parent `.3mf` filename instead of the specific sliced plate `.gcode` path.
9.  **total_layer_num**: Total layers within the sliced print pipeline. Some firmware versions send this as `total_layers` instead — clients should accept both keys.
10.  **gcode_start_time**: Unix epoch string for when the current job started. Never observed in a complete local (`print_type: "local"`) print lifecycle capture on a P1S (FAILED→IDLE→PREPARE→RUNNING→FINISH, zero occurrences) — may be cloud-print-only or otherwise absent on LAN-dispatched jobs. Unconfirmed either way; treat its absence as expected on local prints.
11.  **A1/P1 Series `stg_cur = 0` Idle Bug [REF-MQTT-IDLEBUG]**: The firmware on the A1, A1 Mini, and P1 series exhibits an idle reporting anomaly where `stg_cur = 0` (which normally maps to `"Printing"`) is transmitted in telemetry even when the machine is in an idle, non-printing state. Wire-state evaluation models must ignore the `stg_cur` value when the high-level `gcode_state` is not `RUNNING` or `PAUSE`. **`stg_cur`/`stg` are emitted in incremental telemetry when a stage is actually queued — a previous claim to the contrary here was wrong and is corrected; do not trust older notes on this.** The earlier claim (that P1S sends both only in the one-time `pushall` dump) was generalized from `probe_report-from_unhomed.json` and `probe_report-home_axes_repeat-from_homed.json`, captured during `home_axes`/`home_axes_repeat` probe runs — runs that queue no stage at all, so both fields were absent for want of content, not by protocol rule. Direct refutation: a standalone `calibration` run on a P1S (firmware `01.10.00.00`) emits `stg` and `stg_cur` in `msg: 1` incremental `print` updates throughout, in a capture containing **zero** `msg: 0` frames. See "Hardware Calibration Routines" below for the full stage sequence. The idle-bug pollution itself remains real and was directly observed in a `pushall` dump (`stg_cur=0` while `gcode_state="IDLE"`) — that is what the `gcode_state` gate above is for, and it is unaffected by this correction. pybambu's `CURRENT_STAGE_IDS` table (`const.py`) documents per-code semantics for `stg_cur` (e.g. `4`="changing_filament", `13`="homing_toolhead") and does resolve the `mc_print_sub_stage` ambiguity in [REF-MOTO-HOME]. Real-time activity detection on `stg_cur` is therefore viable, subject to the `gcode_state` gate; treat the stage-ID semantics as still unverified on non-P1S models.

#### Task Tracking & Sequence Boundaries
When generating identity fields for command payloads and print job submissions (such as `task_id` and `subtask_id`), values must strictly conform to hardware parser limits.
*   **32-Bit Signed Integer Overflow Hazard**: The embedded firmware strictly clamps task identity parameters to a 32-bit signed integer maximum (`2147483647`). If a client utilizes standard Epoch milliseconds (a 13-digit integer) to generate unique tracking IDs, the value will overflow the 32-bit limit. This causes the printer to permanently lock into an `IDLE` state, treating every new print dispatch as an illegal continuation of a previously aborted job. Unique sequence IDs must be mathematically constrained within the signed 32-bit integer boundary (e.g., using `Epoch ms % 2147483647`).

---

### 3.2.1 Model-Specific Telemetry Polymorphism & Bitmasks

Decoded parameters within the status stream vary conditionally based on the discovered hardware model profile and firmware version track.

#### `home_flag` Bitmask Reference [REF-HOMEFLAG]

The `home_flag` integer field is a packed bitmask encoding printer hardware state. It is transmitted as a signed 32-bit integer (negative values on the wire must be masked to unsigned via `flag & 0xFFFFFFFF`). Verification sources: OrcaSlicer (`DeviceManager.cpp`), pybambu (`const.py` `Home_Flag_Values`), wire captures from P1S probe runs.

| Bit | Mask | Field | Description |
| :--- | :--- | :--- | :--- |
| 0 | `0x00000001` | X axis homed | Set when the X axis has been homed via `G28` |
| 1 | `0x00000002` | Y axis homed | Set when the Y axis has been homed via `G28` |
| 2 | `0x00000004` | Z axis homed | Set when the Z axis has been homed via `G28` |
| 3 | `0x00000008` | 220V power | Printer is on a 220V power supply |
| 4 | `0x00000010` | XCam auto-recovery step loss | XCam step-loss auto-recovery enabled |
| 5 | `0x00000020` | Camera recording | Timelapse/recording is active |
| 7 | `0x00000080` | AMS calibrate remaining | AMS remaining filament calibration enabled |
| 8–9 | `0x00000300` | SD card state | 2-bit value (`get_flag_bits(flag, 8, 2)`): `0`=no card, `1`=normal, `2`=abnormal, `3`=read-only (BUG-123; confirmed against BambuStudio's `DeviceManager.cpp` and pybambu's `const.py`/`models.py` — the top-level `sdcard` boolean can never report a degraded state, only this bitmask can) |
| 10 | `0x00000400` | AMS Filament Backup | Same setting as `cfg` bit 18 (auto-refill), and the only source for it on families that never send `cfg` — see the `cfg` table below |
| 15 | `0x00008000` | Supports flow calibration | Hardware supports flow calibration (false on H2D despite firmware reporting — OrcaSlicer overrides) |
| 16 | `0x00010000` | Supports PA calibration | Per-job flow dynamics (pressure advance) calibration supported. BambuStudio forces it false on `series_p1p` (P1P/P1S), which push it set (`tests/mocks/P1S.json`); `fun` bit 7 and `print.support_flow_calibration` report the same capability. Read via `ModelQuirks::pa_calibration_support` |
| 17 | `0x00020000` | XCam prompt sound enabled | XCam prompt sound is currently enabled |
| 18 | `0x00040000` | Supports prompt sound | Hardware supports prompt sound configuration. Note: pybambu incorrectly labels this as "wired network" |
| 19 | `0x00080000` | Supports filament tangle detect | Hardware supports tangle detection (model-specific: requires XCam AI engine) |
| 20 | `0x00100000` | Filament tangle detect enabled | Filament tangle detection is currently enabled |
| 21 | `0x00200000` | Supports motor noise calibration | Hardware supports motor noise calibration |
| 22 | `0x00400000` | Supports user presets | Hardware supports user-defined presets |
| 23 | `0x00800000` | Door open | Enclosure door open — X1 family only (see §3.2.1 Door Sensor Routing) |
| 24 | `0x01000000` | Nozzle blob detect enabled | Nozzle blob detection is currently enabled (model-specific: requires XCam AI engine) |
| 25 | `0x02000000` | Supports nozzle blob detect | Hardware supports nozzle blob detection |
| 26 | `0x04000000` | Upgrade kit installed | The P1P's P1S upgrade kit is fitted. BambuStudio `MachineObject::parse_home_flag` (`DeviceManager.cpp`) sets `installed_upgrade_kit` from it, and `get_show_printer_type` then shows an upgraded P1P as a P1S (C12). `parse_new_info` reads the same flag from `cfg` bit 25. pybambu calls it `INSTALLED_PLUS` and ha-bambulab exposes it on the P1P |
| 27 | `0x08000000` | Supports upgrade kit | The printer accepts the P1S upgrade kit (`is_support_upgrade_kit` in `parse_home_flag`; `parse_new_info` reads it from `fun` bit 14). pybambu: `SUPPORTED_PLUS` |
| 28 | `0x10000000` | Non-visual air-printing detection enabled | Set by `print_option` `air_print_detect`. Not the camera spaghetti/air-printing detector: BambuStudio's UI calls it the *non-visual* detector (`PrintOptionsDialog.cpp`, `m_cb_non_visual_airprinting_detection`), and it ships on A1/A1 Mini, which have no AI camera (`air_print_detection_position: "ams_setting"` in `N1.json`/`N2S.json`) |
| 29 | `0x20000000` | Supports non-visual air-printing detection | BambuStudio forces this false while the AMS runs its AMS2/AMS-HT firmware (`DeviceManager.cpp`) |

The "supports" vs "enabled" bit pairs (e.g., 19/20, 25/24, 29/28) follow a pattern where the higher bit indicates hardware capability and the lower bit indicates user-toggled state. Detection features (tangle, blob, air print) are model-specific; air-printing detection is non-visual and needs no camera (bit 28 above). The `print_option` section below lists every setting's value and support bits. See `MODEL_MATRIX.md` for per-model capability availability.

**Axis homing state (bits 0–2):** During a `G28` homing sequence, bits are set progressively as each axis completes. On a P1S the observed sequence is: all three bits clear (unhomed) → bits 0–1 set (X and Y homed, Z pending) → all three bits set (fully homed). The firmware does not reject motion gcode when axes are unhomed — the motion controller executes regardless. Clients must check bits 0–2 before dispatching motion commands and block or warn at the application layer (matching OrcaSlicer's behavior). See [REF-MOTO-GCODE] for homing safety constraints.

#### Wired Ethernet Detection (`net.conf`) [REF-NET-CONF]
The confirmed-authoritative source for wired-Ethernet state is bit 0 of `print.net.conf` — confirmed directly against BambuStudio source (`DeviceManager.cpp`: `network_wired = (net.conf & 0x1) != 0`; identical in OrcaSlicer):

```json
"net": { "conf": 1 }
```

`conf & 0x1 != 0` means wired Ethernet is the active connection. See the Wi-Fi signal sentinel below for a fallback when `net.conf` isn't present.

#### Wired Ethernet Wi-Fi Signal Sentinel [REF-NET-PORTS]
For Ethernet-equipped models (`X1E`, `X2D`, `P2S`, or `H2D Pro`), when the machine is connected via a physical Ethernet cable and Wi-Fi is disabled, the printer transmits a static sentinel value:

```json
"wifi_signal": "-90dBm"
```

This represents an active Wired Ethernet Mode rather than a degraded Wi-Fi link. This sentinel is a fallback signal only — the confirmed-authoritative source is `print.net.conf` bit 0 (`network_wired = (net.conf & 0x1) != 0`, see [REF-NET-CONF]); pybambu's `home_flag` bit 18 (`0x00040000`) attribution was checked directly against both BambuStudio and OrcaSlicer source (BUG-110) and confirmed wrong — that bit is `is_support_prompt_sound_detection`, unrelated to networking.

#### Enclosure Door Open Sensor Routing [REF-NET-DOOR]
The active state of the front enclosure door is tracked via bit 23 (`0x00800000`) of a telemetry status field. This diagnostic function is physically restricted to enclosed models equipped with an electronic door sensor switch (`X1`, `X1C`, `X1E`, `X2D`, `P2S`, `H2C`, `H2D`, `H2D Pro`, `H2S`). Open-frame bed-slingers and non-sensor models (`P1P`, `P1S`, `A1`, `A1 Mini`) do not support physical door sensing on the hardware bus. For supported sensor-equipped models, routing is model-dependent:
*   X1 Series (X1, X1C, X1E): Monitored via bit 23 of `home_flag`.
*   Other Sensor Families (P2S, X2D, H2C, H2D, H2D Pro, H2S): Monitored via bit 23 of the `stat` field (hex string) nested inside the `"print"` status object (e.g., `payload["print"]["stat"]`).

Supported sensor-equipped architectures share the same bitmask (`0x00800000`) but live in different telemetry fields. For unmonitored models, this bit remains static or fluctuates meaninglessly and must be ignored.

**`stat` bits 23–26 are four door hall sensors**, per BambuStudio's comment in `MachineObject::parse_new_info` (`DeviceManager.cpp`): "stat[23-26]: door hall state, bit0 front door, bit1 top cover, bit2 left door, bit3 right door".

| `stat` bit | Mask | Sensor |
|---|---|---|
| 23 | `0x00800000` | Front door (the bit above) |
| 24 | `0x01000000` | Top cover |
| 25 | `0x02000000` | Left door |
| 26 | `0x04000000` | Right door |

BambuStudio itself reads only bit 23. ha-bambulab reads bit 24 as the H2 top cover and records an H2C capture: `stat` `"640258000"` with the cover closed, `"641258000"` open (commit `229df2b`). bambuddy reads neither. Which models fit the left and right door sensors is not recorded anywhere upstream. These are `stat` bits; `home_flag` bit 24 is an unrelated flag (see [REF-HOMEFLAG]).

#### Divergent Nozzle Info Telemetry Keys [REF-NOZZLE-KEYS]
The structured array nested within `device.nozzle.info` contains nozzle characteristics that programmatically vary based on the physical extruder and carriage architecture. Evaluators must map these keys conditionally based on the active model prefix:

**Older shape: `info` is an integer.** X1C firmware `01.08.02.00`, the last before Authorization Control and the base X1Plus runs on, sends one key per nozzle and an integer `info`:

```json
"device": { "fan": 57130, "nozzle": { "0": { "info": 136, "temp": 14418139 }, "info": 7 } }
```

There is no list to read; the flat `nozzle_temper`, `nozzle_diameter` and `nozzle_type` fields carry the nozzle. bambino ignores the numeric keys. Sources: two users' X1C diagnostics (greghesp/ha-bambulab#1348, whose firmware version is masked, and #1559, which shows `01.08.02.00`), ha-bambulab's `MOCK-MISC.json` and `Info.print_update` (`pybambu/models.py`), and SpoolEase's `PrintDevice::nozzle` (`core/src/bambu_api.rs`). BambuStudio has no parser for this shape. By `01.09.00.01` the X1C sends the list; which release changed it, and whether the X1 or X1E sent the old shape, is not known.

*   **Standard Platforms (X1, P1, A1, A2L, P2S, H2S)**:
    These models utilize standard abbreviated telemetry keys inside the `device.nozzle.info` array:
    *   `"diameter"`: Nozzle diameter (e.g. `0.4`).
    *   `"id"`: Extruder/hotend ID (always `0` on single-nozzle configurations).
    *   `"tm"`: Target maximum temperature.
    *   `"type"`: Nozzle material/type code (e.g. `"HS01"`).
    *   `"wear"`: Nozzle wear index.

*   **Dual-Nozzle IDEX Platforms (H2D, H2D Pro, X2D)**:
    These models support dual independent extruders (ID `0` for Right/Main, `1` for Left/Deputy). They expand the telemetry dictionary with alternative descriptive keys:
    *   `"diameter"`: Nozzle diameter.
    *   `"id"`: Extruder carriage ID (`0` or `1`).
    *   `"max_temp"`: Target maximum temperature. *(Note: This replaces the standard `"tm"` key)*.
    *   `"serial_number"`: Unique serial number of the hotend assembly. *(Note: This replaces the standard `"sn"` key)*.
    *   `"filament_colour"`: Hex color of the loaded filament (RRGGBBAA format). *(Note: This replaces the standard `"color_m"` key)*.
    *   `"filament_id"`: Filament profile preset identifier. *(Note: This replaces the standard `"fila_id"` key)*.

*   **Vortek Tool Changer Systems (H2C)**:
    These models utilize an array representing both the active carriage and the passive storage rack slots (slots `16` to `21`). They use standard abbreviations:
    *   `"diameter"`: Nozzle diameter.
    *   `"id"`: Carriage ID (`0` or `1`) or rack slot index (`16` to `21`).
    *   `"tm"`: Target maximum temperature.
    *   `"sn"`: Unique serial number of the hotend assembly.
    *   `"color_m"`: Hex color of the loaded filament.
    *   `"fila_id"`: Filament profile preset identifier.
    *   `"p_t"`: Cumulative print time **in seconds** for this individual hotend. A wear/usage counter tied to the physical hotend rather than the position it occupies, which is what makes it meaningful on a rack machine where hotends are swapped between slots. Divide by 3600 for hours. *(Verification source: ha-bambulab PR #2094, which surfaces it as an hours sensor.)*

*   **Rack-AMS routing keys (H3C, P3C)**:
    On every `nozzle.info[]` entry of ha-bambulab's `MOCK-H3C.json`, and read by BambuStudio's `DevNozzleSystemParser::ParseV2_0` (`DevNozzleSystem.cpp`):
    *   `"snow"`: Packed AMS routing, integer. Low byte is the slot (`0xFF` = no slot), next byte is the `ams_id`. `8192` is unit 32 slot 0, `8193` is unit 32 slot 1, `65023` (`0xFDFF`) has slot byte `0xFF` and means no slot. bambuddy (`utils/tray_ids.py` `rack_slot_in_hotend`, P3C issue #3737, tested on a P3C) uses `snow == (33 << 8) | slot` as the AMS 3P's only loaded signal. bambino: `NozzleInfo::snow` / `current_ams_slot()`.
    *   `"addr_id"`: Integer address id (`0`, `1`, `2` in the capture). Meaning not established. bambino: `NozzleInfo::addr_id`.
    *   `"bind_ams"`: Integer list of bound AMS ids; `[]` or `null` in the capture. Issue #681 waits on a capture with a non-empty one. bambino: `NozzleInfo::bind_ams`.

##### Empty Hotend Reporting and Stale `diameter`
An **empty mounted position is still reported** in `nozzle_info`, and it keeps the **diameter of the nozzle it last held**. Measured on an idle H2C, an unoccupied position read `diameter: 0.4`, `max_temp: 0`, serial `"N/A"`. *(bambuddy issue #2885.)* So `diameter` cannot be trusted without first establishing that a hotend is present.

**Read presence from `device.nozzle.exist`**, the bitmask indexed by the entry's `id`. BambuStudio's `DevNozzle::IsExist()` uses nothing else, and counts the hotend as present when `exist` is absent (`DevNozzleSystemParser::ParseV2_0`, `DevNozzleSystem.cpp`). bambino: `NozzleCollection::is_present()`.

**The entry's own fields do not state it:**

*   Serial `"N/A"` with no temperature rating is what an empty H2C carriage (id `0`) reads, but the H2C's fixed left hotend (id `1`) has no chip and reads the same with a nozzle fitted. *(bambuddy issue #3803, real H2C.)* bambuddy, which does not read `exist`, applies the serial-and-rating test to the carriage only.
*   `stat` read `0` on every entry, occupied and empty alike.

ha-bambulab's `MOCK-H2C.json` has `exist: 3080195`: bits 0 and 1 for the two mounted hotends, and 16-19 and 21 for the rack, matching the ids it lists. No capture shows `exist` with the H2C carriage empty.

An empty **rack dock** is absent from the payload entirely, so an id in `16`-`21` already implies a nozzle is in it.

##### `type` Carries Two Vocabularies by Generation
The `"type"` key (bambino's `NozzleInfo::nozzle_type`) reports the nozzle **material** on legacy printers (e.g. `"hardened_steel"`) but a **packed tool code** on H2-generation printers. Do not assume one and parse the other.

BambuStudio's `s_parse_nozzle_type` (`DevNozzleSystem.cpp`) reads the packed code as `[tool][flow][material]`, optionally followed by `-<diameter>`:

| Position | Values |
|---|---|
| 1st character: tool | `H` hotend; `C` cutter; `L` laser; `F` fan. Only `H` carries the fields below. |
| 2nd character: flow (`_str2_nozzle_flow_type`) | `S`, `A`, `X` standard; `H`, `E` high flow; `U` TPU high flow; `T` TPU 2.85 (`TPU285`); `B` E3D high flow |
| 3rd–4th characters: material (`_str2_nozzle_type`) | `00` stainless steel; `01` hardened steel; `05` tungsten carbide |
| After `-` | Diameter, e.g. `HS01-0.4` |

So `HH01` is a high-flow, hardened-steel hotend. An earlier version of this section called the two digits a "hardware variant"; they are the material. The exact string `"N/A"` means an unknown nozzle. Since commit `2639c2089`, BambuStudio also accepts `nozzle.info[].diameter` as either a number or a string, and treats a missing one as `0` (`DevNozzleSystemParser::ParseV2_0`). This is the same flow-code vocabulary as a K-profile entry's `nozzle_id` — see §7.2 of `reference/07_diagnostics_hms.md` for its encoding and comparison rule.

#### Fan Speed Telemetry Key Mapping [REF-CLIM-FANS]
On-board cooling fan speeds are represented in telemetry via the following JSON keys:
*   `cooling_fan_speed`: Part cooling fan speed.
*   `big_fan1_speed`: Auxiliary cooling fan speed (the port-2 auxiliary fan, `FAN_REMOTE_COOLING_0_IDX`). Which side of the printer it sits on is model-dependent; see the table below.
*   `big_fan2_speed`: Chamber exhaust or filtration fan speed.
*   `heatbreak_fan_speed`: Toolhead heatbreak/hotend fan speed.
*   `device.airduct.parts`: On models with a second auxiliary fan (`X2D`, `P2S`, `H3C`, `P3C`), its speed is nested inside this array within the object matching `"id": 160`. The `"state"` parameter of this object holds the speed value directly as an integer percentage (`0` to `100`) and does not require the 0–15 step conversion used by the other fan telemetry keys. BambuStudio's `DevFan.h` names this fan (port 10) `FAN_REMOTE_COOLING_1_IDX`, distinct from the port-2 `FAN_REMOTE_COOLING_0_IDX` mirrored into `big_fan1_speed`.

**On a printer that lists airduct modes, read every fan from `device.airduct.parts`.** A part id is the fan port shifted left 4: part cooling `16`, auxiliary `32`, chamber exhaust `48`, second auxiliary `160`. When `modeList` is non-empty, BambuStudio's `FanControlPopupNew::update_fan_data` (`Widgets/FanControl.cpp`) shows each part's `state` low byte (`DevFan::ParseV3_0`) and ignores the step strings. ha-bambulab switched to the parts too (its PR #2555). The strings are coarser: ha-bambulab's `MOCK-X2D.json` has steps `10`/`1`/`11` (67/7/73%) beside parts at 80/10/70, and `MOCK-P2S.json` step `10` beside 90. Its A2L capture has a part `16` but no modes, so the strings apply there; P1, A1 and X1 captures have no parts. bambino's `fan_percent` and `fan_speed` follow this, and fall back to the string when a part is missing or negative.

**The two auxiliary fans sit on different sides on different models.** An earlier version of this section called port 10 "a second left-side auxiliary fan" on X2D and P2S, citing bambuddy test titles; bambuddy has since corrected those titles, and BambuStudio's per-model `resources/printers/<model_id>.json` (`fan` block, cooling mode) gives:

| Model | Port 2 | Port 10 |
|---|---|---|
| X2D (`N6`) | Left (Aux) | Right (Aux; Filter in some modes) |
| P2S (`N7`) | Right (Aux; Filter in heating mode) | Left (Aux) |
| H3C (`N10`) | Right (Aux; Heating in heating mode) | Left (Aux) |
| P3C (`N11`) | Right (Aux) | Left (Aux; optional purchase) |

The H3C file also names port 15 "Chamber". The P3C file has no port-15 fan but, unlike the H3C's, lists port 3: "Exhaust" in mode 0 and "Filter" in mode 1. **The H3C has the port-3 exhaust fan too, although its file doesn't name it:** Bambu Lab's H3C spec sheet lists an exhaust fan, and ha-bambulab's `MOCK-H3C.json` reports part `48`, listed in `ctrl` for mode 0 but not mode 1. BambuStudio's own default name for port 3 is "Exhaust" (`FanControlPopupNew::get_fan_func_name`, `Widgets/FanControl.cpp`). The wire values are the same on every model; only the side differs. *(Verification sources: BambuStudio `resources/printers/N6.json`, `N7.json`, `N10.json`, `N11.json`; bambuddy commit `2e1868922`; the P3C's optional left fan: Bambu Lab wiki, *P3C FAQ*, updated 2026-12-24, which also calls the P2S's left fan optional.)*

#### The Settings Bitmask (`cfg`)

`print.cfg` is a **hex string** carrying user-facing printer settings, distinct from the `fun`/`fun2` capability bitfields (which describe what the hardware *can* do rather than what the user has turned on). Decode with `int(cfg, 16)` before testing a bit; BambuStudio's `get_flag_bits(cfg, n)` does the same.

Bit positions confirmed against BambuStudio's `/*cfg*/` block (`src/slic3r/GUI/DeviceManager.cpp`) and `DevPrintOptions.cpp`:

| Bit | Meaning |
| --- | --- |
| 0 | AMS detect-on-insert |
| 1 | AMS detect-on-powerup |
| 3 | Camera recording while printing |
| 4 | Camera resolution (`0` = 720p, `1` = 1080p) |
| 5 | Camera timelapse |
| 6 | TUTK disabled |
| 7 | Chamber light on |
| 8-10 | Print speed level |
| 12 | First-layer inspection |
| 13-14 | AI monitoring sensitivity (`0` never-halt, `1` low, `2` medium, `3` high) |
| 15 | AI monitoring |
| 16 | Auto-recovery from step loss |
| 17 | AMS remaining-filament detection |
| 18 | **AMS Filament Backup** (auto-refill) |
| 19 | Save remote print file to storage |
| 20-21 | Door-open check state |
| 22 | Prompt sound allowed |
| 23 | Filament tangle detection |
| 24 | Nozzle blob detection (v1) |
| 25 | Upgrade kit installed |
| 32-33 | Idle heating protection |
| 36-37 | Air purification at print end (`0` disabled, `1` inside, `2` outside) |
| 38-39 | Snapshot control (read-only here; set by `ipcam_cap_pic_set`; `0` and `3` mean unsupported) |
| 41 | Air-printing detection, non-visual (the second switch; see "Printer Settings" below) |
| 42 | Liveview preview supported |
| 43-44 | Smart nozzle blob detection (v2) mode (`0` off, `1` on, `2` auto) |
| 54 | AMS "filament tab auto read RFID" option's current value (`SetFilamentTabAutoReadRfidEnabled`, `MachineObject::parse_new_info`). The value, not support: support is per AMS unit, `info` bit 32 (`reference/05_materials_ams.md`). Single-source; set with `ams_user_setting` |

Bit 18's "AMS Filament Backup" name is the feature's user-facing label: BambuStudio stores the bit as `SetAutoRefillEnabled(...)` and `DevFilaSystem::CanShowFilamentBackup()` gates the "Filament Backup" UI on that same `IsAutoRefillEnabled()`. bambuddy reads the identical position in `parse_ams_filament_backup_from_cfg` (`backend/app/services/bambu_mqtt.py`), citing `get_flag_bits(cfg, 18)`.

**P1P, P1S, A1 and A1 Mini omit `cfg` entirely**, so an absent `cfg` is "unknown", never "every setting off". bambino's own full P1S dump (`tests/mocks/P1S.json`, 63 `print` keys) has no `cfg`. The only `cfg` a P1S capture shows is a `project_file` ack echoing the request's own `"cfg": "0"` back, which is not printer state.

On those families Filament Backup is read from **`home_flag` bit 10** instead. BambuStudio's `parse_home_flag` sets `SetAutoRefillEnabled((flag >> 10) & 0x1)` for every family (`DeviceManager.cpp`), and bambuddy's `parse_ams_filament_backup_from_home_flag` reads the same bit, recording that on printers sending both, the two bits agreed in every captured snapshot (bambuddy #3259). Two caveats from bambuddy: read it only from a full status report, since H2D also sends small heartbeat frames with a partial `home_flag`; and on a printer that sends `cfg`, keep reading `cfg` alone.

#### Developer LAN Mode Bitmask Evaluation
Developer LAN Mode is evaluated via the `fun` telemetry field bit `0x20000000` (which represents the `MQTT_SIGNATURE_REQUIRED` flag). The boolean evaluation is inverted:
*   **`True` (1)**: MQTT Signature/Encryption is **Required** (LAN Developer Mode is **OFF / disabled**).
*   **`False` (0)**: MQTT Signature/Encryption is **Not Required** (LAN Developer Mode is **ON / enabled**).

Depending on the active firmware track and message type, the `"fun"` key drifts within the JSON telemetry payload. On certain firmware versions, it is provided directly at the root level (`payload["fun"]`), whereas on others it is nested within the `"print"` object (`payload["print"]["fun"]`). Evaluating systems must sequentially inspect both JSON paths to retrieve the field.

#### Weight-Edit Support Flags (`support_filament_remain_edit`, `support_filament_remain_edit_rfid`)
Two plain booleans, **which come from BambuStudio's printer profile, not from the printer, as far as any source shows.** `DevConfig::ParsePrintOptionsConfig` (`DeviceCore/DevConfig.cpp`) reads them from the `print` object, but that object is the message merged onto `resources/printers/<type>.json` (`MachineObject::parse_json` calls `json_diff::load_compatible_settings`, `Utils/json_diff.cpp`). Only `N10.json` (H3C) and `N11.json` (P3C) declare them, both `true`; elsewhere they stay `false`. bambuddy keeps the same list as a model table (`FILAMENT_REMAIN_EDIT_MODELS`, `FILAMENT_REMAIN_EDIT_RFID_MODELS`, `printer_models.py`). Neither key appears in ha-bambulab's H3C and P3C captures. A message that carried a key would override the profile. BambuStudio's getter accepts a JSON boolean only; bambino also reads an integer or numeric string as a boolean and degrades any other shape to "not reported" instead of failing the frame. `support_filament_remain_edit` shows BambuStudio's weight fields and is needed to edit any tray's weight; `support_filament_remain_edit_rfid` is also needed for a tray holding a Bambu RFID spool (`AMSMaterialsSetting::can_edit_filament_weight`). They gate `set_filament_weight` (`reference/05_materials_ams.md`). bambino: `ModelQuirks::supports_filament_weight_edit`, overridden by `PrinterTelemetry::{support_filament_remain_edit, support_filament_remain_edit_rfid}` if a printer ever sends them; `Telemetry::filament_weight_edit_support` combines the two.

**`support_flow_calibration` has the same origin**: every BambuStudio profile declares it (`false` for the P1P and P1S, `true` for the rest), and no capture shows a printer sending it. BambuStudio reads it before `home_flag` bit 16 and `fun` bit 7, which overwrite it whenever they are reported, so the profile value has no lasting effect and bambino doesn't use it as a model rule.

#### The Second Capability Bitfield (`fun2`)

`print.fun2` is a separate hex capability string, distinct from `fun`. BambuStudio reads both in the same update block (`DeviceManager.cpp`) and notes that `fun2` "may have infinite length", reading it with a no-border bit extractor — so it must not be parsed into a fixed-width integer the way `fun` is. Bit `5` is `is_support_remote_dry`, the printer's own answer to whether it honors `ams_filament_drying` (see `05_materials_ams.md` §5.4). Other bits BambuStudio reads: `0` print with eMMC, `3` PA mode (`is_support_pa_mode`: shows the per-job PA profile switch sent as `extrude_cali_manual_mode`, see "PA Profile Switch" below; read via `ModelQuirks::pa_mode_support`), `6` update-remain hide display, `7` print TPU from left extruder, `8` active arc fitting, `17` model internal storage (`is_support_model_internal_storage`; see the port-6000 note below), `19` check track-switch matches sliced printer, `21`–`22` AMS preload version, `23` filament manual multi-color (`Capabilities::manual_multi_color_support`; `ams_filament_setting` then needs `cols`/`ctype`, see "Set Tray Filament Attributes" below), `25` auto-refill uses the `RefillInfo` protocol (`Capabilities::refill_info_support`), `26` auto-refill supports manual editing (with bit 25, `Capabilities::refill_manual_edit_support`, which gates the `refill` command; see `05_materials_ams.md` §5.5), `27` door-open check supports the slow-down mode (`config: 3`, see `set_door_stat` below), `32` non-visual air-printing detection supported (`cfg` bit 41), `36` timelapse memory (also `flag3` bit 20, which `fun2` overrides when both are sent; `Capabilities::timelapse_memory_support`; see "Timelapse Storage and Default" below), `41` `support_big_flush` (when clear and a flush exceeds 1000 mm³, `DevSliceContext::ExceedsFlushVolumeLimit`, `SelectMachineDialog::CheckWarningBigFlush` warns before printing; machine profiles opt out with `support_big_flush_check: false`). Bits 25–27, 32, 36 and 41 are read in `MachineObject::parse_new_info` and `DevPrintOptions.cpp`.

**Bit 17 also predicts whether port 6000 will serve internal-storage model files.** open-bamboo-networking found that every printer it tested lists `/userdata/model/…` with `LIST_INFO`, but only one with `fun2` bit 17 set (X2D) lets a client read them. The P2S, H2C and H2D answer `result 2` to `SUB_FILE` and `FILE_DOWNLOAD` of those paths whether the file exists or not, and the `REQUEST_MEDIA_ABILITY` key `allow_internal_model_download` follows the bit. BambuStudio's `MediaFilePanel::UpdateByObj` shows its Internal tab only when the bit is set, and ha-bambulab's model mocks agree on which models set it. The H3C and P3C mocks set it too, and owners report both serving internal models (`FILE_DOWNLOAD` on the H3C, `SUB_FILE` on the P3C; bambuddy #3555). The link between the bit and the refusal is open-bamboo-networking's alone. See `08_file_service.md` §8.4.

**Single-source, except bit 23.** bambuddy also reads bit 23, with the same meaning (`manual_multi_color`, `bambu_mqtt.py`). For the other bits this document rests on BambuStudio, which does not meet this project's two-upstream confirmation bar, so treat their meanings above as BambuStudio's account rather than as settled.

##### Capability Bitfields Are Absent on P1 and A1

**Neither `fun` nor `fun2` appears in P1/A1 telemetry at all** — the same omission the probing protocol below was built for, and it applies to every capability bit, not just Developer LAN Mode. Confirmed against `tests/mocks/P1S.json`, a `push_status` fixture with 63 `print` keys (a full state dump, not an incremental frame) carrying neither field, and against `tests/mocks/P1S_print_sequence.ndjson` (342 frames, same result). bambuddy documents the same family trait independently (`bambu_mqtt.py`, "when the `fun` field is absent (A1/P1 printers)").

Consequence for any capability gate: on these families a consumer gets no reported answer and must fall back to a per-model default. A design that prefers the reported bit is correct but **inert** on P1/A1 — it cannot change the outcome there until firmware begins emitting the field. Do not describe such a gate as self-correcting on P1/A1 hardware without a capture showing the field present.

`home_flag` is the capability-shaped field these families *do* send, and it carries some overlapping bits (see §3.2.1) — but see the caution there about bits the vendor's own client distrusts.

##### Mains Voltage Is Reported Twice, and the Two Agree

The 220V mains indicator appears in both fields: `home_flag` bit 3 and `fun` bit 2. BambuStudio reads both, `home_flag` bit 3 in `parse_home_flag` (`DeviceManager.cpp`) and `fun` bit 2 later in the same update (`:4437`), so on a disagreement the `fun` value would win.

**No disagreement has been observed.** Checked against ha-bambulab's full-dump `push_status` fixtures — `tests/pybambu/H2D.json` (H2D, firmware 01.01.02.07) reads `1` in both, and `tests/pybambu/2AMS1-1AMS2-1AMSHT.json` (X1-Carbon, 01.09.00.01) reads `0` in both, covering both directions rather than only the all-zero case. ha-bambulab itself reads **only** `home_flag` bit 3 (`pybambu/models.py`, `Home_Flag_Values.VOLTAGE220 = 0x00000008`) and never consults `fun` bit 2; bambuddy derives mains voltage from neither.

This crate reads `home_flag` bit 3, matching ha-bambulab. That single source is sufficient on current evidence. If a capture ever shows the two bits disagreeing, prefer `fun` bit 2 to match BambuStudio's write order — and note that `fun` is absent on P1/A1 entirely, so those families can only ever answer from `home_flag`.

#### A1 and P1 Series Hardware Probing Protocol
On ESP32-based RTOS hardware lines (P1 and A1 series) where the `fun` field is omitted from telemetry, LAN Developer Mode is verified by attempting a non-destructive publish transaction.

##### Probe Execution Mechanics
The client publishes a command to update the configuration of the virtual external spool slot (re-sending its current configuration parameters, or sending a harmless reset command if empty):
```json
{
  "print": {
    "command": "ams_filament_setting",
    "ams_id": 255,
    "tray_id": 254,
    "tray_info_idx": "GFL99",
    "tray_type": "PLA",
    "tray_color": "00000000",
    "sequence_id": "20000"
  }
}
```
The client then monitors the report topic for the response payload bearing the corresponding `sequence_id` and evaluates the transaction result:
*   **Success** (`result: "success"`): The command channel is active, and LAN Developer Mode is **ON (enabled)**.
*   **Fail** (`result: "failed"` and `reason: "mqtt message verify failed"`): The command is rejected because cryptographic signatures are required, indicating LAN Developer Mode is **OFF (disabled)**.
*   **No `result`**: Look at `err_code`. `84033543` means **OFF**; a bare `{command, sequence_id}` proves nothing. bambuddy #2732 records a P1S on `01.10.00.00` refusing commands with the bare form; the same firmware sent `err_code` in the runs below.

##### Unsigned Commands with Developer Mode Off
Measured on one P1S (firmware `01.10.00.00`) with `ack-probe` (#907). The table is from runs with LAN-only mode on. With LAN-only mode off as well, every command retested gave the same result as in the "off" column; `ams_filament_setting` was not retested.

| Command | Wrapper | Developer Mode off | Developer Mode on |
| :--- | :--- | :--- | :--- |
| `ams_control`, `skip_objects`, `set_airduct`, `ams_filament_setting` | `print` | refused | `result: "success"` |
| `buzzer_ctrl` | `print` | refused, with `reason: ""` | `result: "success"` |
| `extrusion_cali_get` | `print` | refused | `result: "fail"`, `reason: ""`, no `err_code` (no profiles stored) |
| `get_access_code`, `ledctrl` | `system` | works | works |
| `get_version` | `info` | works | works |

*   **A refusal is `err_code` `84033543` with no `result`.** `reason` is absent, except where the table shows it empty. Telemetry, SSDP discovery and the camera also work with Developer Mode off, with LAN-only mode on or off.
*   Turning LAN-only mode off changed the printer's access code, and the owner had to bind the printer to a Bambu account to see the new one. LAN MQTT and the camera then worked with that code.
*   HMS `0500_0500_0001_0007` does not follow the mode; see `07_diagnostics_hms.md`.

**What bambino does** (`src/client/access.rs`). `fun` bit 29 decides where it is sent. Otherwise the latest reply to one of its own commands does: a refusal as above means off, and an accepted `print` command means on. When it connects explicitly to a P1 or A1 it sends `extrusion_cali_get` to get such a reply, because the query changes nothing on the printer. It does not send the `ams_filament_setting` probe above.

---

### 3.3 Over-the-Wire Control Command Schema (The Write Stream) [REF-MQTT-LIFECYCLE]

All outbound control payloads are written to `device/{serial_number}/request`. Commands must follow the standardized schemas below.

#### Status Push Initialization
Triggers the printer to emit a complete `"pushall"` state dump on the report topic.
```json
{
  "pushing": {
    "command": "pushall",
    "sequence_id": "20001"
  }
}
```

##### P1/A1 Series Rate Limit (single weak source — unverified against hardware)

**Recommendation (unchanged):** on ESP32-based RTOS hardware lines (P1P, P1S, A1, A1 Mini), do not issue `pushall` more often than once every 5 minutes. Send it once at connection establishment and rely on the incremental partial-update stream for ongoing state tracking. That design is right for delta-based telemetry on its own merits, whatever the status of the 5-minute figure below.

**Source, in full:** OpenBambuAPI, `mqtt.md` — "As a rule of thumb, refrain from executing this command at intervals less than 5 minutes on the P1P, as it may cause lag due to its hardware limitations." That is the *sole* basis, it is self-hedged ("rule of thumb", "may cause lag"), OpenBambuAPI is a community protocol doc rather than one of the three tracked upstreams, and **no hardware measurement in this repo has verified it**. Treat the number as folklore-grade until a capture says otherwise; do not restate it as an established hardware characteristic.

**Do not cite `TIMEOUT_FOR_KEEPALIVE` as corroboration.** BambuStudio has a 5-minute pushall constant (`src/slic3r/GUI/DeviceManager.hpp`), but `DeviceManager::keep_alive()` (`DeviceCore/DevManager.cpp`) uses it as a **minimum-refresh** timer — neither of its branches ever suppresses a pushall, both send one — which is the opposite direction from a maximum-frequency limit. Same number, opposite meaning; it has already caused two wrong turns in this repo (see issue #254's design discussion). The vendor's sustained cadence never running faster than 5 minutes is *compatible* with the caution, not evidence for it.

**Model coverage is an extrapolation.** OpenBambuAPI says P1P only. Extending to P1S/A1/A1 Mini is a same-processor-class inference: per `MODEL_MATRIX.csv`, the P1P and P1S carry the same ESP32-WROOM-32 and the A1/A1 Mini an ESP32-S3. It is conservative rather than contested — BambuStudio applies its own constants with no model branch at all, and `check_pushing()` (`DevManager.cpp`) calls `keep_alive()` unconditionally. (The `!obj->is_support_mqtt_alive` gate a few lines below governs `command_pushing("start")`, a different command — not the pushall keepalive.) **Do not extend this to the A2L on family-name grounds:** `MODEL_MATRIX.csv` records it as a single-core Cortex-M7, the same processor as the H2S, not an ESP32.

**Deployment evidence points the other way.** Neither bambuddy nor ha-bambulab throttles `pushall` at all — bambuddy's `_request_push_all` (`backend/app/services/bambu_mqtt.py`) is a bare publish with no time or model check, and it deliberately issues two within seconds at print start when the first frame carries no `total_layer_num`. Both are widely deployed in LAN mode with large P1/A1 user bases, and bambuddy's MQTT service is densely annotated with issue-numbered firmware workarounds — none of them about `pushall` lag. Absence of a workaround in code that would have hit the problem is meaningful negative evidence, though not proof.

##### The Vendor's Two Complementary Constants

BambuStudio governs `pushall` with two constants, adjacent at `src/slic3r/GUI/DeviceManager.hpp`. They are complementary, not alternatives, and conflating them is the specific mistake to avoid:

*   `TIMEOUT_FOR_KEEPALIVE` (**5 minutes**) — the *sustained cadence*. `keep_alive()` issues a routine pushall once this elapses. A minimum-refresh timer; it never declines.
*   `REQUEST_PUSH_MIN_TIME` (**3 seconds**) — an *anti-burst floor* on event-driven requests between keepalives. `MachineObject::command_request_push_all(bool request_now = false)` (`DeviceManager.cpp`) returns `-1` without publishing when this has not elapsed. This is the only BambuStudio constant that actually suppresses a pushall.

**Connection establishment bypasses the floor.** `request_now == true` overrides `REQUEST_PUSH_MIN_TIME`, and the vendor uses it exactly where freshness is mandatory:

| Site | `request_now` | Context |
| --- | --- | --- |
| `GUI_App.cpp`, `GUI_App::init_networking_callbacks` (the subscribe callback and `set_on_local_connect_fn`) | `true` | connection / login established |
| `DeviceWeb/ViewModels/FilamentManager/FilamentManagerVM.cpp`, `FilamentManagerVM::HandleMachine` | `true` | explicit user action |
| `DeviceCore/DevManager.cpp`, `DeviceManager::keep_alive` | default | periodic, and while no report has arrived |
| `DeviceManager.cpp`, `MachineObject::parse_json` | default | diff-merge recovery |
| `SelectMachine.cpp`, `SendToPrinter.cpp`, each dialog's `on_selection_changed` | default | dialog selection changed |

So connect is not merely *when* a client should pushall — it is an operation the vendor considers important enough to exempt from its own rate limiting. ha-bambulab (`pybambu/bambu_client.py`) and bambuddy (`services/bambu_mqtt.py`, its `on_connect` handler) both pushall on connect too; neither models a floor.

##### Refreshing Full State During a Session

What each upstream does after connect to re-request a full report (checked 2026-12-12). Only BambuStudio refreshes on a timer:

- **BambuStudio.** `DeviceManagerRefresher::on_timer` (`DeviceCore/DevManager.cpp`) calls `DeviceManager::check_pushing`, which calls `DeviceManager::keep_alive` on every tick. `keep_alive` acts on the selected printer only. It sends a pushall when more than `TIMEOUT_FOR_KEEPALIVE` (5 minutes) has passed since the last one it sent, and on every tick while the printer's `m_push_count` is still 0 (no report yet). Both go through `command_request_push_all()` without `request_now`, so the 3-second `REQUEST_PUSH_MIN_TIME` floor applies. Event-driven requests come from `MachineObject::parse_json` when a `msg: 1` delta can't be merged and `is_need_request()` holds, and from the send dialogs' `on_selection_changed`.
- **bambuddy.** No timer. `BambuMQTTClient._request_push_all` (`backend/app/services/bambu_mqtt.py`) is called from `_on_connect`, and from `_update_state` at print start when the frame carries no `total_layer_num`, then once more at the first layer change if the total is still missing (one-shot, issue #2702 in that repo). `request_status_update` is the user's Force Refresh (`refresh_printer_status`, `api/routes/printers.py`), and the AMS slot routes (`configure_ams_slot`, `reset_ams_slot`, `assign_spool`, `link_spool`, `apply_spoolman_spool_to_slot`) also call it after their command. `execute_hms_action` publishes a pushall after each HMS command.
- **ha-bambulab.** No timer. `BambuClient.subscribe_and_request_info` (`pybambu/bambu_client.py`) sends it on connect, and `BambuClient.refresh` sends it from the Force Refresh button (`button.py`). The 60-second watchdog (`WatchdogThread.run`, `_on_watchdog_fired`) publishes `pushing` `start`, not `pushall`.

So a client that refreshes on a timer at the 5-minute cadence does what BambuStudio does for its selected printer. The P1/A1 caution above is no faster than that cadence.

##### Telemetry Update Granularity
The behavior of the report topic stream differs by hardware family:
*   **X1 Series (X1, X1C, X1E, X2D)**: Each automatic report broadcast contains the complete printer state. Clients may treat every incoming message as a full snapshot.
*   **P1/A1 Series (P1P, P1S, A1, A1 Mini)**: Automatic report broadcasts contain only fields that have changed since the previous transmission. Clients must accumulate state across messages to maintain a complete picture, merging each partial update into a persistent state map.

#### Module Version Request
Requests the system partition and hardware expansion bus module firmware versions.
```json
{
  "info": {
    "command": "get_version",
    "sequence_id": "20002"
  }
}
```

#### Print Job Status Control
Controls the state of the active print queue on the physical machine.

##### Pause Print Job
```json
{
  "print": {
    "command": "pause",
    "sequence_id": "20003"
  }
}
```

##### Resume Print Job
```json
{
  "print": {
    "command": "resume",
    "sequence_id": "20004"
  }
}
```

##### Stop/Abort Print Job
```json
{
  "print": {
    "command": "stop",
    "sequence_id": "20005"
  }
}
```

##### Skip Objects During Print
Instructs the printer to bypass the physical execution of specific printed objects (identified by their sliced metadata indices) during an active print job.
```json
{
  "print": {
    "command": "skip_objects",
    "obj_list": [1, 2],
    "sequence_id": "20006"
  }
}
```

##### G-Code Command Queue Wrapper (`gcode_line`) [REF-MOTO-GCODE]
Queues a raw G-code string directly to the printer's motion-controller execution buffer.
```json
{
  "print": {
    "command": "gcode_line",
    "param": "<RAW_GCODE_STRING>\n",
    "sequence_id": "20007"
  }
}
```

##### Submit Print Job (project_file)
Initiates print execution of a sliced `.3mf` file currently residing on the MicroSD card.

**`param` must name a plate the archive actually contains.** A single-plate export cut out of a larger project keeps its *original* plate number, so a client that defaults to `Metadata/plate_1.gcode` can name a plate that isn't there. The printer acks that command, can't find the G-code, and wedges. Read the plate number from the archive's own `Metadata/plate_<N>.gcode` members. *(Verification source: bambuddy `threemf_tools.default_plate_number`, issue #2947; single source. bambino has no default here — `PrintJobConfig::plate_gcode_path` is caller-supplied.)*

**Which fields a P1S needs (#770).** There is no start command that names only the file. Every upstream that starts a card file sends `param` and the AMS fields: BambuStudio (only for a file it read through the port-6000 tunnel, `MediaFilePanel::doAction` → `PrinterFileSystem::FetchModel`), open-bamboo-networking (`Agent::run_sdcard_print_job`, a full `project_file` with `url` `file:///<dst_file>`), ha-bambulab (`build_print_project_file_command`, caller-supplied plate, `use_ams` false by default), bambu-printer-manager (`get_project_info` downloads the whole file over FTPS), bambuddy (never starts a file it didn't upload). XTouch has no print start. The BIQU Panda Touch is closed source; its documentation accepts only "models … sliced in Build Plate #1". BambuStudio offers no card print on a LAN P1 at all, because its file browser needs `ipcam.file.local`, which P1 firmware never sends (`reference/08_file_service.md` §8.5). The other start command, `gcode_file`, runs a plain G-code path (`MachineObject::command_start_calibration` sends `/usr/etc/print/auto_cali_for_user.gcode`) and takes no plate of a `.3mf`. Removing fields from bambino's own request, on a P1S (`01.10.00.00`, `esp32-hw-probe`, 2026-12-10), with each start stopped while heating:

| Removed | Result |
|---|---|
| `use_ams`, `ams_mapping`, `ams_mapping2` | Acked `success`, RUNNING, then HMS `07FF_2000_0002_0002` ("External filament is missing") and `print_error` `0x07FFC006` ("feed filament into the PTFE tube") at the filament load; `tray_now` stayed `255`. The printer feeds from the external spool; it does not take trays from the file. |
| `bed_type` | Started normally. |
| `param` | Started, on the **previous job's plate**. A four-plate file ran plate 3 (`mc_remaining_time` 134 min, that plate's prediction) after jobs that named plate 3, and plate 2 (45 min) right after a job that named plate 2. The file plays no part, so a missing `param` can run the wrong plate or one the file doesn't have (the wedge above). |

So `param` and the AMS fields are required, and the firmware does not read either from the file. The echo repeats the request as sent, with nothing filled in.

**BUG-119**: `flow_cali`/`profile_id`/`project_id`/`task_id` below were previously missing from bambino's payload entirely — bambuddy cites a real production incident (#1478) where a consumer relying on the wrong one of `flow_cali`/`extrude_cali_flag` silently skipped calibration, and a task-continuation firmware bug (#1042/#1011) requiring a fresh `project_id`/`task_id` per submission (not hardcoded `"0"`). `subtask_id`/`project_id`/`task_id` share one value, minted fresh per submission.
```json
{
  "print": {
    "command": "project_file",
    "sequence_id": "20008",
    "param": "Metadata/plate_1.gcode",
    "subtask_name": "My Print Job",
    "subtask_id": "14852932",
    "flow_cali": true,
    "profile_id": "0",
    "project_id": "14852932",
    "task_id": "14852932",
    "file": "job.3mf",
    "url": "ftp://job.3mf",
    "timelapse": true,
    "bed_type": "auto",
    "bed_leveling": true,
    "auto_bed_leveling": 1,
    "extrude_cali_flag": 1,
    "nozzle_offset_cali": 0,
    "vibration_cali": true,
    "layer_inspect": true,
    "use_ams": true,
    "ams_mapping": [-1, 0, 1]
  }
}
```

###### Defaults for a file already on the printer
`PrintJobConfig::new(job_filename, plate_gcode_path)` fills the three values a caller has no natural source for, each from what BambuStudio sends for a file chosen on the printer:

*   **`subtask_name`**: `job_filename` without a trailing `.gcode.3mf`, else without a trailing `.3mf`, else unchanged. BambuStudio `SelectMachineDialog::on_send_print` (`SelectMachine.cpp`), `FROM_SDCARD_VIEW` branch: `split_str(m_required_data_file_name, ".gcode.3mf")`, falling back to `".3mf"`, passed to `set_project_name`, which becomes `params.task_name` in `PrintJob::process` (`PrintJob.cpp`). bambuddy's `start_print` (`bambu_mqtt.py`) strips more: `filename.replace(".3mf","").replace(".gcode","")`. `PrintJobConfig::subtask_name` overrides it.
*   **`subtask_id`** (shared with `project_id` and `task_id`): the `project_file` request's own sequence id. It is fresh per submission, and the client seeds its sequence counter from the clock per connection (`reseed_sequence_counter`), so it also differs across restarts. bambuddy mints one fresh id per start and reuses it for all three (#1042/#1011, above). `PrintJobConfig::subtask_id` overrides it; the value is clamped to the 32-bit signed range when the request is built (`.claude/rules/task-id-clamping.md`). **A print restarted from the printer's own print history reports `subtask_id: ""` for its whole run** (H2D `01.03.00.00`, bambuddy #3957), so an empty id is not a sign that the id is still to come.
*   **`bed_type`**: `"auto"` (`BedType::Auto`). For a file already on the printer BambuStudio sends the bed type of the plate open in its *own* project (`PrintJob::process`: `curr_plate->get_bed_type(true)` when `plate_data.is_valid` is false), not the file's, so there is no value to copy. bambuddy's `start_print` and ha-bambulab's `PRINT_PROJECT_FILE` (`pybambu/commands.py`) both send `"auto"` to every model. The other wire strings are BambuStudio's `bed_type_to_gcode_string` (`libslic3r/PrintConfig.hpp`): `cool_plate`, `eng_plate`, `hot_plate` (smooth PEI), `textured_plate`, `supertack_plate`, `3d_effect_plate`. A caller that wants the file's own plate type reads it with `ProjectRead::bed_type(plate)` (`PrinterClient::read_project` with `ProjectReadOptions::bed_types()`, or `read_print_dialog`; a plate the file says nothing known about is `None`, never a default; `reference/02_ftps.md`, "Bed type members"). The file records it as follows: `Metadata/model_settings.config` records it per plate (`bed_type`, only when the plate overrides the project's) and `Metadata/project_settings.config` records the project's as `curr_bed_type` (BambuStudio `_add_model_config_file_to_archive`, `bbs_3mf.cpp`), spelled as BambuStudio's `s_keys_map_BedType` (`PrintConfig.cpp`): `Cool Plate`, `Engineering Plate`, `High Temp Plate`, `Textured PEI Plate`, `Supertack Plate`, `3D Effect Plate`; `BedType::from_slicer_name` parses them, and `Default Plate` is not a bed type. **What the firmware does with each value, `auto` included, has not been verified on hardware.** A P1S starts with the key left out entirely ("Which fields a P1S needs", above).

###### Calibration and Leveling Fields
Standard printer configuration toggles (`timelapse`, `bed_leveling`, `vibration_cali`, and `layer_inspect`) are evaluated as raw **JSON booleans** (`true` or `false`) for every model family. Real-world captures indicate that serializing these fields as integers (e.g., `1` or `0`) can disrupt the firmware's local calibration loops, causing certain architectures (such as the single-nozzle `H2S`) to bypass flow calibration entirely. `bed_leveling` in particular has no tri-state — it is exactly "on"/"off", nothing else.

###### Timelapse Storage and Default
**bambino never turns `timelapse` on by default, on any model, regardless of what BambuStudio does.** It is opt-in through `PrintJobConfig::timelapse(true)` (owner decision, #806).

BambuStudio's send dialog restores the user's saved choice, or On if there is none. It forces Off on bed-slingers (`printer_arch` `i3`: A1, A1 mini, A2L) unless the printer reports timelapse memory (`SelectMachineDialog::update_select_layout`, `load_option_vals`, `SelectMachine.cpp`). open-bamboo-networking saw that bit set on an X2D at `01.03.00.00` and clear at `01.02.00.00`.

`device.cam` carries the space left for timelapses, in KB: `tl_internal_free_kb`, `tl_internal_total_kb`, `tl_external_free_kb`, `tl_external_total_kb` (`DevStorage::ParseV1_0`, `DeviceCore/DevStorage.cpp`; present in ha-bambulab's X2D, H3C and P3C captures). BambuStudio warns when the chosen storage has under 20480 KB free (`DevStorage::is_timelapse_storage_low`; its message says 10 MB). A capture showing `0` free of `0` total also counts as low. bambino: `CamTelemetry`.

###### Bed Leveling Auto Companion Field (`auto_bed_leveling`)
BambuStudio pairs the strict-boolean `bed_leveling` field above with a separate integer field, `auto_bed_leveling`, that carries the tri-state intent — confirmed against BambuStudio source (`bambu_networking.hpp`'s `PrintParams::auto_bed_leveling` member and `PrintJob.cpp`'s `params.auto_bed_leveling = this->auto_bed_leveling;`) and a bambuddy wire capture (`bambu_mqtt.py`'s `start_print()`, which sends `"bed_leveling": bed_levelling == "on"` alongside `"auto_bed_leveling": bed_level_int`):
*   `0`: Skip bed leveling (`bed_leveling` is also `false`).
*   `1`: Force bed leveling every print (`bed_leveling` is also `true`).
*   `2`: Auto — firmware runs it only if the bed wasn't leveled recently (`bed_leveling` stays `false`; only this field carries Auto).

This two-field shape is why bed_leveling itself must never become tri-state: the earlier ask to encode Auto directly into `bed_leveling` as an integer would collide with the strict-boolean requirement documented above and the H2S flow-calibration regression it was fixed for.

###### Calibration Execution Flag (`extrude_cali_flag`)
The `extrude_cali_flag` parameter governs dynamic flow calibration and must be serialized as an integer:
*   `1`: Execute/run calibration.
*   `0`: Skip calibration.
*   `2`: Auto — firmware runs it only if flow wasn't calibrated recently (confirmed against BambuStudio's `SelectMachine.cpp` `getValueInt()` tri-state encoding and bambuddy's `_tristate_wire = {"off": 0, "on": 1, "auto": 2}` map).

**Which printers offer which values.** BambuStudio shows the control only where `is_support_pa_calibration` holds (`print.support_flow_calibration`, `fun` bit 7 or `home_flag` bit 16, forced false on P1P/P1S; see the `home_flag` table), and offers Auto only where the printer profile sets `support_auto_flow_calibration` (`resources/printers/*.json`: H2S, H2D, H2D Pro, H2C, P2S, X2D, A2L). The Bambu Lab wiki ([*Flow Dynamics Calibration*](https://wiki.bambulab.com/en/software/bambu-studio/calibration_pa)) agrees: H2D/H2S/P2S/X2D/H2C offer Auto/On/Off, X1 and A1 On/Off, and "P1 series printers do not have this option". bambino answers these with `ModelQuirks::pa_calibration_support` and `pa_calibration_auto_support`, and `start_print` refuses Auto where the second denies. It still sends On/Off to any printer, as before.

**Off is what makes per-slot K-values count.** The wiki: a slot's PA profile K "will still be displayed, but will only be effective in the 'Off' position"; with On or Auto the calibrated value is used, and a slot with no profile uses the printer's default compensation. Which profiles apply with Off is the PA Profile Switch below.

###### Nozzle Offset Calibration Flag (`nozzle_offset_cali`)
The `nozzle_offset_cali` parameter governs pre-print physical nozzle alignment and is exposed on models with more than one nozzle (`H2D`, `H2D Pro`, `H2C`, `X2D`, `H3C` and `P3C`; BambuStudio's `N10.json`/`N11.json` printer profiles set `support_nozzle_offset_calibration` for the last two). It must be serialized as an integer:
*   `1`: Execute/run nozzle offset calibration.
*   `0`: Skip calibration.
*   `2`: Auto — firmware runs it only if nozzle offsets weren't calibrated recently (same tri-state encoding as `extrude_cali_flag`; see `CalibUtils.cpp`'s `nozzle_offset_cali = ... ? 2 : 0` default).

On single-nozzle architectures, this field resolves to `0` to prevent the firmware from initiating sensor checks for non-existent secondary hardware carriages.

**Default.** BambuStudio's send dialog restores the choice the user last saved for that printer type, or Auto if there is none. On a multi-extruder printer it then overrides that: Auto when the plate uses two or more nozzles; with one nozzle used, Auto when a filament track switch is installed and Off otherwise (`SelectMachineDialog`, `load_option_vals`, `SelectMachine.cpp`). It also picks Off for by-object printing unless an object uses several nozzles (`update_show_status`), and on a printer with a nozzle rack it warns the user who turns the option off (`on_nozzle_offset_option_changed`). bambino sends Auto for every job on these models when the caller sets nothing, because it doesn't know how many nozzles the plate uses, and Auto lets the printer skip a recent calibration.

**How a refusal shows.** An H3C sent `nozzle_offset_cali: 0` with a job using several hotends refused it with HMS `0502-4014`. The job is not refused in the ack: `gcode_state` goes `PREPARE` → `FAILED` a few seconds after the start, which can fall between two polls. Don't read `PREPARE` as "the print started". *(Verification source: bambuddy #3886, on a real H3C; single source.)*

###### Network Path Rule (`url`)
When submitting direct local network print jobs, the `"url"` parameter utilizes the `ftp://` or `ftp:///` scheme across all current hardware series for a file uploaded over FTPS (e.g., `"ftp://job.3mf"`). The printer's onboard print processor automatically resolves this scheme over its local FTP server loop. A file uploaded through the port-6000 file tunnel to internal storage is started with `"brtc://emmc/<name>"` instead: Bambu's own plugin sends that after such an upload (open-bamboo-networking capture on a P2S), and bambuddy records it as the dispatch URL of H2, P2S and X2D jobs sent to internal storage (`print_storage.py`) [REF-FILESVC]. bambino sends it only for `PrintJobConfig::from_internal_storage()`. A file already on the printer and listed through the file tunnel (`/media/usb0/...` on the card, `/userdata/model/...` on internal storage) is started with `"file://"` + its absolute listed path, e.g. `"file:///media/usb0/cache/<name>"`, and `file` stays the base name: BambuStudio's "Print" on a model in the device file system passes the listed path (leading `/` stripped) as `PrintParams::dst_file`, and the network plugin rebuilds the url (open-bamboo-networking `print_job_naming.cpp` `build_file_url`, `research/08.08-print-abi.md` "URL schemes for model location": captured on a secured X2D, "open exactly that file"; bambuddy `bambu_mqtt.py` `_capture_report_project_file` saw an H2S screen start echo `file:///userdata/model/history/<name>.gcode.3mf`). bambino sends it for `PrintJobConfig::for_file` on a tunnel-listed file; **unverified on bambino's own hardware** (no printer with the tunnel was available), and a secured firmware may also want a signed `url_enc`, which bambino doesn't send. A file listed over FTPS is started with `"file://"` + the card's mount point + its card path: `ftp://` reaches only the card root, so `ftp://cache/x.3mf` fails on a P1S while `file:///sdcard/cache/x.3mf` starts it (measured on a P1S `01.10.00.00`, #765; `reference/02_ftps.md` [REF-FTPS-OPS] has the runs). The `ftp://` folder failure is measured on a P1S only; ha-bambulab's `build_print_project_file_command` (`pybambu/utils.py`) sends `ftp:///<path>` to every model outside its `LEGACY_SDCARD_PRINTERS` (X1, X1C, X1E, P1P, P1S, A1, A1 mini). `for_file` derives the mount from `ModelQuirks::card_mount_path`; where the mount isn't known it sends `ftp://<name>` for a root file and `start_print` refuses a file in a folder. It also refuses a folder path on a `PrintJobConfig::new` config, which sends `ftp://<path>` on every model. Cloud-brokered formats such as `/mnt/sdcard/` or `file:///mnt/sdcard/` are exclusively evaluated during remote cloud execution and are rejected by the local command parser when dispatching via the local broker.

###### A Job Sent During a Print

**A second `project_file` can cancel the running print.** The printer answers with print error `0500_4004` ("Device is busy and cannot start new task. Please wait for current task to complete before sending new task."). On an A1 Mini the running print was cancelled too (bambuddy issue #2598, from one reporter's debug logs; whether other models cancel is unknown). bambuddy's `start_print` (`bambu_mqtt.py`) therefore refuses while `gcode_state` is `PREPARE`, `SLICING`, `RUNNING` or `PAUSE`, the same four states in which BambuStudio disables Send (`MachineObject::is_in_printing`, `SelectMachineDialog::update_show_status`). `PrinterClient::start_print` refuses in them when the current connection reported the state.

**`FINISH` doesn't prove the printer is free.** It can still be reported for tens of seconds after the printer accepted a new job (same issue), so a client that sends jobs from a queue must not send another until it has seen the first one start.

**A filament change or cold pull also blocks a job** while `gcode_state` stays idle: see `reference/05_materials_ams.md`, "Combined AMS Status Bitmask".

###### Sliced-for-model guard (`printer_model_id`)
A `.gcode.3mf` carries the printer type id it was sliced for in each plate's `Metadata/slice_info.config`: `<metadata key="printer_model_id" value="N2S"/>` (BambuStudio `PRINTER_MODEL_ID_ATTR`, `bbs_3mf.cpp`), the `model_id` of `resources/printers/<id>.json` (P1S `C12`, A1 `N2S`, X1 Carbon `BL-P001`). The file's start G-code is written for that model, and **the printer doesn't check it**: the firmware acks `project_file` and runs whatever G-code is inside. Firmware doesn't enforce travel limits on G-code either (`move_relative`'s doc, bambuddy #2579).

**Incident (#657, 2026-10-31).** An A1-sliced file (`printer_model_id` `N2S`, `; printer_model = Bambu Lab A1` in its G-code header) was uploaded to a P1S and started with `bambino-cli files … map --print`. The printer made loud grinding noises until the owner stopped it. The job's `Metadata/plate_1.gcode`, from its start routine to the first layer change (absolute positions tracked through `G90`/`G91`), against the P1S's own start G-code (BambuStudio's `Bambu Lab P1S 0.4 nozzle template machine_start_gcode.json`):

| Axis | A1 file | P1S's own start G-code |
| :--- | :--- | :--- |
| X | **-48.2** ... 158 | 18 ... 240 |
| Y | -0.5 ... 262.5 | -3 ... 265 |
| Z | -1.01 ... 11.3 | -1.5 ... 10 |

The A1 routine turns the soft endstops off (`M211 X0 Y0 Z0`), then moves to the A1's purge chute at `X-48.2` and wipes and shakes between `X-28.5` and `X-48.2` about a dozen times at up to `F30000`: about 66 mm past anything the P1S's start G-code commands, with nothing left to stop the carriage. X is the only out-of-range axis. **Not confirmed by observation of the head's position**; the mechanism is inferred from the G-code and the owner's report of the noise.

**BambuStudio blocks the send.** `SelectMachineDialog::is_blocking_printing` (`SelectMachine.cpp`) runs before every send and sets `PrintStatusUnsupportedPrinter` when the file's model differs from the printer's and is not in the printer's compatible list (`MachineObject::get_compatible_machine` in `DeviceManager.cpp`, which is `DevPrinterConfigUtil::get_compatible_machine`, the `compatible_machine` key of `resources/printers/<id>.json`, in `DeviceCore/DevConfigUtil.h`). It does so for a fresh slice (`FROM_NORMAL`, the preset's type) and for a file already on the printer (`FROM_SDCARD_VIEW`, the plate's `printer_model_id`, which Studio fetches from the printer through the file tunnel). An empty id fails the comparison too, so a file with no id is blocked. `SyncAmsInfoDialog::is_blocking_printing` (`SyncAmsInfoDialog.cpp`) is the same check. `is_same_printer_model` is a separate exact-match warning.

**bambino's guard** (`ModelQuirks::accepts_sliced_for`): a model accepts its own type ids plus the `compatible_machine` list under `00.00.00.00` in BambuStudio's `resources/printers/<id>.json`. X1 Carbon `BL-P001`, X1 `BL-P002`, P1P `C11`, P1S `C12` and X1E `C13` each list the other four; H2C `O1C` and `O1C2` list each other; H2D `O1D` and H2D Pro `O1E` list each other; every other model lists none. A file with another id, or with none, is refused with `Error::ModelMismatch` by `PrinterClient::upload_file` (before any transfer; `ModelCheck::Skip` overrides), by `PrinterClient::start_print` when the config carries `PrintJobConfig::sliced_for` (`model_unchecked()` overrides), and by `bambino-cli files … map --print` (`--allow-other-model`). A `start_print` config that never says what the file was sliced for (`SlicedFor::NotSupplied`, the default) is looked up the way Studio does it for a file on the printer: through the port-6000 file tunnel ([REF-FILESVC], `reference/08_file_service.md`). bambino lists `type: model` files on the file's storage (no `storage` for the card, as Studio's External tab; `emmc` for `from_internal_storage()`), finds `job_filename` by `name`, and sends `SUB_FILE` for `<path>#Metadata/slice_info.config` (the `path` `LIST_INFO` gave, addressed as `<path>#<member>`), then reads `printer_model_id` from it. It sends no `zip`, so the reply is the raw member. A printer that doesn't serve the tunnel (P1, A1) reads the card file over FTPS instead (owner decision 2026-12-06, #717), from `/` + `job_filename`, the file the start command names. `start_print` streams it from the front and parses ZIP local headers as they pass. A supported model named in `project_settings.config`, ahead of the G-code, answers there (#770). Otherwise, since FTPS has no `REST` and the slicers write `slice_info.config` after the G-code, the stream goes on to that member, keeps only it and stops the transfer once it is complete (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]). That costs about a full download of the file, so a caller that knows the id should supply it. Any failure of the lookup (no tunnel connection, file not listed or listed twice, member missing, unreadable, FTPS failing, or internal storage on a printer without the tunnel) is refused, unless `model_unchecked()` or the caller supplies the id from `PrinterFile::sliced_for` or `ftps::project::read_project` with `ProjectReadOptions::sliced_for` on a local copy. **The tunnel lookup is not verified on hardware (#637), nor is the FTPS read's timing on a printer (#717).**

###### Inbound `project_file` Response (Screen-Started Prints)
The schemes above are the **outbound** rule. There is also an **inbound** `project_file` response, published unsolicited by the printer on the *report* topic roughly two seconds before `gcode_state` reaches `PREPARE`, carrying `url` and `result`. It fires for prints started from the printer's own touchscreen — which publish nothing on the request topic — as well as for dispatch echoes. It is the only announcement a LAN client gets that a screen-started print is about to begin, and where its file lives.

Gate on `result == "SUCCESS"` **and** a non-empty `url`. Two internal-storage URL shapes appear here and mean different things:

*   `file:///userdata/model/history/<name>.gcode.3mf` — a print of a file that was **already on the printer**: a touchscreen re-print, a Handy start, or a Studio send-to-storage printed later. Port 990 does **not** serve `/userdata/`, so this file is unreachable over FTPS. Note the exclusion is the *root*, not the scheme — a `file://` URL under another root is reachable, e.g. `file:///media/usb0/<name>.gcode.3mf` was measured listable and downloadable over FTPS on an H2D.
*   `brtc://emmc/<name>` — a *dispatch* that chose internal storage. Distinct from the above in cause rather than verdict: a slicer sent the file and the printer filed it where port 990 cannot serve it, which an operator can change by sending it elsewhere. There is no such choice behind a `/userdata/` re-print.

On a **screen start this frame is the only place `ams_mapping` appears** — no slicer ever sent one — so a consumer tracking filament mapping must read it here or not at all. Treat it as a gap-fill: when the request topic already carried this print's mapping, that copy is the slicer's own, and the report-topic echo can arrive without the field.

Related caveat from the same source: an H2S reports `sdcard: true` for its internal eMMC, so **the `sdcard` flag is not a proxy for FTPS reachability**. A consumer deciding whether to sweep FTPS for a 3MF needs both facts.

*(Verification source: bambuddy issue #1820.)*

###### Polymorphic Schema Rule (`ams_mapping`)
The `"ams_mapping"` field varies conditionally based on the operating mode:
*   **AMS Inactive / External Spool Mode (`"use_ams"`: false)**: Must be configured strictly as an empty string (`"ams_mapping"`: "").
*   **AMS Active Mode (`"use_ams"`: true)**: Must be formatted strictly as a **raw JSON array of integers** (e.g., `"ams_mapping"`: [-1, 0, 1]), containing 1-to-1 mappings of the sliced project filaments.
        *   *Array Type Requirement*: Flat mapping must use -1 for unmapped or external/virtual spools; the firmware does not accept raw virtual tray IDs like 254/255 in the flat array, which would cause the print initialization to fail with `0700_8012` "Failed to get AMS mapping table".
        *   *Sub-mapping Detail (`ams_mapping2`)*: For detailed nozzle and material routing, the printer relies on structural extensions which map physical AMS slots or external feeders to corresponding extruder positions.

###### Tool-Changer Nozzle Routing (`nozzle_mapping`, H2C only)
On a nozzle-rack model the `project_file` payload carries a `nozzle_mapping` array selecting which physical nozzle prints each filament slot. Without it, firmware picks the nozzle itself, which is the bug class this field exists to prevent: printing from a carriage that was not the one levelled.

**Two overlapping namespaces — this is the whole hazard.** Extruder indices and physical nozzle IDs are different numbering schemes that collide at low values:

| Carriage | Extruder index | Physical nozzle ID |
| :--- | :--- | :--- |
| Fixed hotend | `1` | `1` |
| Rack position *n* (1-based) | `0` | `15 + n`, i.e. `16`–`21` |

Passing an extruder index where a physical ID belongs is silently wrong rather than obviously wrong. Observed consequences upstream: the printer levels with one nozzle and prints with another millimetres off the bed, or rejects the job outright as a hotend mismatch (HMS `0500-4047`).

*   **The array is a fixed 32 entries**, padded with `-1` for slots the plate does not print — *not* the plate's filament count.
*   **Omission is the correct failure mode.** BambuStudio omits `nozzle_mapping` entirely for a plate sliced for the fixed hotend only, and any client that cannot resolve the routing with confidence should do the same rather than guess. Firmware auto-pick is suboptimal; a wrong physical ID is destructive.
*   **Not for a rack with no fixed hotend (H3C, P3C).** There each hotend feeds its own AMS slot and external input, so the H2C model of one rack carriage picking one nozzle does not apply. BambuStudio sends those printers only the mapping their firmware returns for `get_auto_nozzle_mapping` (`DevNozzleMappingCtrl::CtrlGetAutoNozzleMappingV0`/`V1`, `ParseAutoNozzleMapping`, `DeviceCore/DevMappingNozzle.cpp`), and no `nozzle_mapping` when that result is empty (`SelectMachineDialog::on_send_print`, `SelectMachine.cpp`). `PrintJobConfig::with_nozzle_rack` refuses these models (#699); the caller asks the printer with `PrinterClient::get_auto_nozzle_mapping` and passes the reply to `PrintJobConfig::with_nozzle_mapping` (see "Automatic Nozzle Mapping" below). A job that carries no mapping leaves the choice to the firmware.

**Two prior claims here were wrong and are corrected above — re-read this table rather than trusting older notes.** Upstream initially had the extruder polarity inverted (fixed = `0`, rack = `1`), which dispatched a plate to the carriage that had not been levelled and printed its first layer in mid-air; it was corrected to fixed = `1`, rack = `0` (bambuddy `45dc139c`, 2026-08-14). Upstream also briefly derived the array length from the plate's filament count on the strength of a single 3-entry capture, then reverted to a fixed 32 after observing a real 3-filament project dispatch as 32 entries (`[16, 1, 18, -1 ×29]`, captured 2026-08-13); the 3-entry capture had been a calibration job, so its length tracked what Studio was doing rather than the filament count.

**Verification source:** bambuddy's hardware-measured constants (`3954d3a7`, `45dc139c`, `dfeac792`, `ec26cba9`), cross-checked against their `ams_extruder_map` telemetry and native BambuStudio dispatch captures on the maintainer's H2C. **Not verified here — no H2C is available.** bambino implements this in `resolve_rack_nozzle_mapping`, gated by `ModelQuirks::has_nozzle_rack()`.

###### Automatic Nozzle Mapping (`get_auto_nozzle_mapping`)
**Single-source (BambuStudio, checked against `23a33758`) and unverified on hardware: no reply has been captured.** open-bamboo-networking's `research/12.14-nozzle-rack.md` documents the same request, also derived from BambuStudio's source. It is not in `ACK_CORRELATED_COMMANDS`: the reply is the answer, matched by `sequence_id` (`PrinterClient::get_auto_nozzle_mapping`).

**When BambuStudio asks.** `SelectMachineDialog::CheckErrorSyncNozzleMappingResultV1`/`V0` (`SelectMachine.cpp`) run only when the nozzle rack is supported (H2C, H3C, P3C; bambino's `has_nozzle_rack()`), and not for a file already on the printer (`FROM_SDCARD_VIEW`).

*   **Version 1** when the slice context's `support_dynamic_nozzle_map` is set. For a file that is the plate's `<metadata key="enable_filament_dynamic_map" value="true"/>` in `slice_info.config` (`ENABLE_FILAMENT_DYNAMIC_MAP_ATTR`, `bbs_3mf.cpp`).
*   **Version 0** otherwise, and only if some slice nozzle is on the right extruder: no `<nozzle>` with `extruder_id="2"` means nothing is sent. Nothing is sent either for an empty AMS mapping.
*   Until a reply arrives BambuStudio keeps Send disabled, and a reply with `result` `"fail"` or `"failed"` blocks it too. An empty `mapping` sends the job without one (`SelectMachineDialog::on_send_print` copies `mapping`, capped at 32 entries, into `task_nozzle_mapping`).

**Version 1 request** (`DevNozzleMappingCtrl::CtrlGetAutoNozzleMappingV1`, `DeviceCore/DevMappingNozzle.cpp`):

```json
{"print": {"command": "get_auto_nozzle_mapping", "sequence_id": "<seq>", "version": 1,
  "group_info": [{"id": 0, "ext": 1, "dia": 0.4, "vol": "Standard"}]}}
```

*   One `group_info` entry per distinct `<nozzle id>` (group id) of the plate, in file order. `ext` is the file's 1-based `extruder_id`, `dia` a JSON number.
*   A nozzle with an empty `nozzle_diameter` is skipped. `vol` is `"High Flow"`, `"Standard"`, `"TPU Flow"` (BambuStudio's spelling for TPU high flow, not the `"TPU High Flow"` the file uses) or `"E3D High Flow"`. Any other volume type (`TPU285`, `Hybrid`) skips the entry; BambuStudio asserts on it. A group is decided by its first nozzle.
*   Nothing is sent when the plate has no `<nozzle>`.

**Version 0 request** (`CtrlGetAutoNozzleMappingV0`); it has no `version` field:

| Field | Value |
| :--- | :--- |
| `calibration` | The job's flow calibration, `0` off, `1` on, `2` auto (`extrude_cali_flag`'s encoding). |
| `extrude_cali_manual_mode` | The value `project_file` sends. Omitted by bambino when the job sets none. |
| `filament_seq` | From `Metadata/filament_sequence.json`, key `plate_N` then `filament_sequence`, falling back to `sequence`, a list of 1-based ids (`_BBS_3MF_Importer`, `bbs_3mf.cpp`). Index `id` holds the position the filament first appears at; every other index up to the highest id is `-1`; ids outside `1..=32` are skipped. No sequence is `[-1]`. |
| `ams_mapping` | 33 ints, all `65535` by default. Index `id` (1-based) holds `(ams_id << 8) \| slot_id` of the matched tray, or `-1` for a filament that matched none. |
| `fila_info` | For each AMS-mapping entry and each slice nozzle in that filament's `group_id` list: `id` (1-based), `direction` (`1` for a nozzle on the left extruder, `extruder_id` 1 in the file, else `2`), `group`, `nozzle_d` (`"%.2f"`), `nozzle_v` (the file's volume type; empty for `Hybrid`), `cate` and `color`. A filament with no slice nozzle contributes none. |
| `nozzle_info` | The carriage's hotends, then the rack's, each only if `DevNozzle::IsNormal` (`DevNozzleSystem.cpp`): it exists (its `id` is a set bit of `nozzle.exist`) and `(stat >> 1) & 0x3 == 0`. `pos` is `id & 0xF`, plus `0x10` for a rack hotend, and `nozzle.tar_id` replaces a `pos` of `0` while it is present. `nozzle_d` (`"%.2f"`), `nozzle_v` (`ToNozzleFlowString`, empty for no flow), `wear`, `cate` (the hotend's `fila_id`) and `color` (`color_m`). |

`cate` and `color` in `fila_info` come from the AMS-mapping result, which `_assign_mapping_result_from_tray` (`DevMapping.cpp`) fills with the matched tray's `tray_info_idx` and colour. A filament that matched no tray keeps its own `tray_info_idx` and an empty colour.

**Reply** (`ParseAutoNozzleMapping`): a `print` message with `command` `get_auto_nozzle_mapping` and the request's `sequence_id`. Fields: `result`, `reason`, `errno`, `detail`, `type`, `version`, and `mapping`, an int array from filament index to nozzle position. bambino reads all but `detail`. A reply with no `mapping`, or an empty one, sends the job without a `nozzle_mapping`.

###### Deliberately Omitted Fields (`md5`, `cfg`)
Upstream bambuddy has sent two fields in `project_file` that bambino does not, both as fixed defaults: `"md5": ""` and `"cfg": "0"` (bambuddy has since dropped `cfg`). **The omission is deliberate, not an oversight — do not "fix" it without new evidence.**

*   Prints submitted by bambino succeed on a P1S without them, which is the only direct evidence available about whether firmware requires them. It does not.
*   Both are constants in upstream, never varying with job configuration. Nothing computes an actual MD5; the field is sent empty.
*   BambuStudio's own payload cannot be consulted. `project_file` is assembled inside the closed-source `bambu_networking` library — the open tree only marshals values into `BBL::PrintParams` (`slic3r/Utils/bambu_networking.hpp`, `GUI/Jobs/PrintJob.cpp`) and hands them over. Reading BambuStudio's source cannot answer which fields it puts on the wire.
*   Observing BambuStudio's traffic was investigated and ruled out as disproportionate: the `request` topic is not subscribable (see "Topic Access Control" below), BambuStudio's own logs are encrypted (`*_enc.log`), and it verifies the printer's TLS certificate — so a capture requires installing a custom CA into the slicer's trust store plus a TLS-terminating relay. That is a reasonable thing to build for general protocol capture, but not to confirm inert constants.

If a capture ever *does* become available, check these two and `extrude_cali_manual_mode` first and update this note.

###### PA Profile Switch (`extrude_cali_manual_mode`)
Sent only when the caller sets `PrintJobConfig::pa_profile_sharing`, and refused by `start_print` unless the printer reports `fun2` bit 3. This was a deliberately omitted field until #620; a job that doesn't set it still omits it.

*   **Meaning, from the Bambu Lab wiki** (*Flow Dynamics Calibration*, the H2C section, "Whether PA parameters apply to the same type of filament and nozzle"). It decides which manually set K-values (PA profiles) apply while flow dynamics calibration is Off. On, the default: a slot's K-value applies when the slot's filament type and the bound nozzle type match its PA profile. Off: only when the filament and nozzle are exactly the ones recorded in the profile. The wiki introduces it for the H2C's nozzle rack, where the nozzle a slot will print with isn't known when its profile is chosen.
*   **Encoding, from BambuStudio's Send dialog.** The switch is labelled "Nozzles and filaments of the same type share the same PA profile"; on sends `0`, off sends `1` (`SelectMachineDialog`, `m_pa_value_switch`, passed to `PrintJob::set_print_config` as `extruder_cali_manual_mode`, default `-1`). The dialog shows it only when the printer reports `fun2` bit 3 and flow dynamics calibration is off.
*   **Wire name, from two sources.** BambuStudio sends `print.extrude_cali_manual_mode` in its nozzle-mapping request (`DevNozzleMappingCtrl::CtrlGetAutoNozzleMappingV0`), and bambuddy sends the same key as a constant `0` in every `project_file` (`bambu_mqtt.py`). BambuStudio's own `project_file` is built by the closed-source plugin, so the name there is inferred, not observed.
*   **Not hardware-verified.** The only printer available here (P1S) reports no `fun2`, so `start_print` refuses the field on it.

###### Default (`vibration_cali`)
`vibration_cali` defaults to `false` on every model. A caller may still opt in; no model forces it off.

*   **BambuStudio sends `false` for every print job, for every model.** `SelectMachine.cpp` passes a literal `false` into the `vabration_cali` parameter of `PrintJob::set_print_config` (`Jobs/PrintJob.hpp`), which becomes `params.task_vibration_cali` (`PrintJob.cpp`); `SendMultiMachinePage.cpp` sets `params.task_vibration_cali = false` directly. No checkbox feeds it and no model is exempt. OrcaSlicer does the same. ha-bambulab's `print_project_file` service also defaults it to `false` (`coordinator.py`).
*   bambuddy defaults it to `true` and forces `false` on P2S only (`bambu_mqtt.py`, from commit `be18ebb3`, "Fix P2S printer support - disable vibration_cali and fix FTP SSL"). That commit fixed an FTPS failure in the same change and has no capture isolating `vibration_cali`; the reported error `0300_400C` is the generic "task was canceled".
*   Per this repo's evidence rule, BambuStudio is authoritative where the two disagree, so the crate follows it. The earlier P2S-only quirk (issue #133) was removed (issue #375).
*   Caveat: BambuStudio hands `task_vibration_cali` to the closed-source `bambu_networking` plugin (see the note above), so the exact wire value is inferred from the parameter, not observed.
*   Standalone `calibration` (bit 2 of `option`) is unaffected: both upstreams send it for any model (see "Calibration" below).

###### Polymorphic Typing Rule (`use_ams`)
The `"use_ams"` parameter must strictly be serialized as a JSON boolean (`true` or `false`). On dual-nozzle IDEX printers (such as the H2D and H2D Pro), the printer's onboard JSON parser processes this field polymorphically. If the `use_ams` field is serialized on the wire as an integer (`1` or `0`) instead of a boolean, the parser interprets the value as the physical nozzle carriage index (`1` = Left/Deputy nozzle) rather than a boolean material routing flag.

#### Enclosure LED Lighting Control (`ledctrl`)
Controls the activation mode and flashing cycles of the internal LEDs.
```json
{
  "system": {
    "sequence_id": "30008",
    "command": "ledctrl",
    "led_node": "chamber_light",
    "led_mode": "on",
    "led_on_time": 500,
    "led_off_time": 500,
    "loop_times": 0,
    "interval_time": 0
  }
}
```
*   `led_node`: Targets specific hardware strips. Can be `"chamber_light"` (Left Side / Primary), `"chamber_light2"` (Right Side / Secondary), or `"work_light"` (toolhead LED, X1 only).
*   `led_mode`: Set to `"on"`, `"off"`, or `"flashing"`.
*   `loop_times` and `interval_time`: Must be configured strictly as `0` if `led_mode` is `"on"` or `"off"`.

#### Scheduled Pause List (`print.p_list`)
While a job with scheduled pauses is loaded (typically filament swaps), `push_status` carries a `p_list` object describing them. It lets a consumer show upcoming pauses before they happen.

```json
"p_list": {
  "total": 2,
  "list": [
    { "p": 45, "t": 3600, "i": 0, "l": 120 }
  ]
}
```

*   `total` — number of pauses scheduled for the job.
*   `list[]` — the pauses themselves, with single-letter keys: `p` = percent complete at the pause, `t` = remaining print time at that point (seconds), `i` = pause index within the schedule, `l` = layer number.
*   The array is **not ordered by `i`**. Resolve "next pause" by minimum `i`, not by array position.
*   Absent whenever no job with pauses is loaded, which is not an error.

BambuStudio's parser requires all four keys on every point and discards the entire schedule if any is missing. bambino is deliberately more tolerant — it keeps whatever parsed and treats a point with no `i` as unorderable rather than as index 0 — so a single malformed entry cannot blank the list.

**Verification source:** BambuStudio `DevPrintTaskInfo.cpp::parsePauseList` (commit `7cbd2e27`), read directly. **Not confirmed against a capture taken here** — the abbreviated key meanings in particular are upstream's naming, not an observed wire sample. See issue #139.

#### Topic Access Control (`request` is not observable)
Each printer exposes two MQTT topics: `device/<serial>/report`, which the printer publishes telemetry to, and `device/<serial>/request`, which clients publish commands to. A natural way to capture what another client (e.g. BambuStudio) sends would be to authenticate as a second client and subscribe to `request`. **This does not work on a P1S.**

Observed behaviour: the broker accepts the CONNECT normally (CONNACK return code `0`), the client writes its SUBSCRIBE for `device/<serial>/request`, and the broker then **resets the TCP connection** while the client awaits SUBACK. It does *not* return the `0x80` failure SUBACK that MQTT 3.1.1 §3.9.3 defines for a refused subscription.

*   Authentication is not the issue — the same credentials connect fine and the CONNACK succeeds. Only the subscription is refused.
*   A client must therefore treat **both** a failure SUBACK and a mid-handshake connection reset as "subscription refused". Handling only the spec-defined rejection misses the case that actually occurs.
*   Consequence: bambino cannot observe another client's requests from the side. Capturing them requires a proxy between that client and the printer, or standing up an endpoint the client connects to instead.

Only P1S has been tested. Whether other models refuse the same way, refuse cleanly, or permit the subscription is unknown.

**Do not re-attempt this approach without new evidence.** A `bambino-cli sniff` subcommand was written to do exactly this and removed once the P1S refused it — the finding is the artifact worth keeping, not the code. If a future model is found to permit the subscription, the implementation is recoverable from git history (search the log for `sniff`).

**Verification source:** direct observation against a P1S (issue #134) — CONNACK return code `0`, SUBSCRIBE written, TCP reset while awaiting SUBACK.

#### Access Code Readback (`get_access_code`)
Asks the printer to report its own current LAN access code over an already-authenticated session. This is distinct from the access code a client supplies to connect: it lets a connected client re-read the value, which is how it notices that a rotated code has invalidated its cached credential.

Request:
```json
{
  "system": {
    "sequence_id": "30009",
    "command": "get_access_code"
  }
}
```

Response:
```json
{
  "system": {
    "command": "get_access_code",
    "access_code": "<code>",
    "result": "success",
    "reason": "success",
    "sequence_id": "30009"
  }
}
```

*   The reply is `system`-wrapped and echoes the request's `sequence_id`, so it is correlatable; `get_access_code` is on `ACK_CORRELATED_COMMANDS` on that basis.
*   `result` and `reason` are present on the wire even though BambuStudio's own client does not read them — do not assume a reply consisting of `access_code` alone.
*   **Handle the returned value as a credential.** It must never be logged or written to a file in this repository; `bambino-cli ack-probe` masks it before writing its report for exactly this reason.

**Verification source:** observed directly on a P1S via `bambino-cli ack-probe -t get_access_code` (issue #140) — `verdict: ack_correlated`, 14 ms round trip, `result: "success"`. The command's existence was first identified in BambuStudio commit `1678b5ac` (`MachineObject::request_access_code`, refined by `5cc7ed4f`); the `result`/`reason` fields above come from the local capture, not from upstream. Not yet re-verified on any other model.

#### Airduct AC Mode Selection (`set_airduct`)
Controls the target routing of the internal air circulation flaps.
```json
{
  "print": {
    "command": "set_airduct",
    "modeId": 0,
    "submode": -1,
    "sequence_id": "30007"
  }
}
```
*   `modeId`: `0` = Cooling, `1` = Heating, `2` = Exhaust, `3` = Full Cooling, per BambuStudio's `AIR_DUCT` enum (`DeviceCore/DevFan.h`). BambuStudio describes Cooling as "suitable for printing PLA/PETG/TPU materials and filters the chamber air", Heating as "suitable for printing ABS/ASA/PC/PA materials and circulates filters the chamber air", and Full Cooling as "Strong cooling mode is suitable for printing PLA/TPU materials. In this mode, the printouts will be fully cooled." (`Widgets/FanControl.cpp`). It names Exhaust without a description.
*   **Mode `2` is probably the airflow for laser work, selected by the firmware (inferred).** Bambu documents a laser air mode on the H2 series, but no Bambu source ties it to `modeId` `2`, and no BambuStudio printer definition names a laser airduct mode. The evidence:
    *   In ha-bambulab's captures, only the `H2S`, `H2D`, `H2D Pro`, `H2C` and the R1 laser list mode `2` in `modeList` (`pybambu/mock_data/`, `tests/pybambu/R1.json`). `P2S`, `X2D`, `H3C` and `P3C` list only `0` and `1`.
    *   Its entry is `{"modeId": 2, "ctrl": [48], "off": []}`: the chamber exhaust is the only fan the user controls, not part cooling (`16`) or the auxiliary fan (`32`).
    *   ha-bambulab names it `"laser"` (`AIRDUCT_MODES`, `pybambu/const.py`), and its PR #1925 says the firmware sets it automatically.
    *   Bambu's wiki says "The H2 series air system has three modes": cooling, heating and laser (`h2/manual/cooling-fan-system`, read 2026-12-26). The H2 series also reports exactly three `modeList` entries, and `0` and `1` are cooling and heating, which leaves `2` for laser. The wiki names no exhaust mode.
    *   In laser mode "the Active Chamber Exhaust Grille is open and the Filter Switch Flap is positioned downward", so chamber air is vented rather than recirculated through the filter. In cooling mode the grille opens only while the chamber exhaust fan runs; in heating mode it stays closed.
    *   The HMS codes for a failed mode switch run in the same order: `0300-C100-0001-0001` cooling, `-0002` "chamber temperature maintenance", `-0003` "laser/cutting" (`h2/troubleshooting/hmscode/0300_C100_0001_0001`).
*   **Don't offer mode `2` as a choice, but show it when `modeCur` reports it.** BambuStudio skips it when building its mode list (`DevFan::ParseV3_0`, "Filter the AIR_DUCT_EXHAUST mode in Studio", STUDIO-12796, no reason given) and separately keeps only the first two modes on the H2 series; OrcaSlicer has the same filter. ha-bambulab shows it but leaves it out of its select entity, which is unavailable while the mode is active. What a printer does when sent `modeId` `2` is untested.

#### Sound & Alerting Commands

##### Printer Settings (`print_option`)
One command sets nine persistent printer settings. Each request carries `command`, `sequence_id` and exactly one setting field:
```json
{
  "print": {
    "command": "print_option",
    "sound_enable": true,
    "sequence_id": "30014"
  }
}
```

| Setting | Field and value | BambuStudio sender | Evidence |
| --- | --- | --- | --- |
| Prompt sound | `sound_enable`: bool | `DevPrintOptions::command_set_prompt_sound` | BambuStudio only |
| Step-loss auto-recovery | `option`: int **and** `auto_recovery`: bool | `MachineObject::command_set_printing_option` | BambuStudio and bambuddy |
| AMS Filament Backup | `auto_switch_filament`: bool | `MachineObject::command_ams_switch_filament` | BambuStudio and bambuddy |
| Filament tangle detection | `filament_tangle_detect`: bool | `DevPrintOptions::command_set_filament_tangle_detect` | BambuStudio only |
| Nozzle blob detection (v1) | `nozzle_blob_detect`: bool | `DevPrintOptions::command_nozzle_blob_detect` | BambuStudio only |
| Smart nozzle blob detection (v2) | `nozzle_blob_detect_v2`: int, `0` off, `1` on, `2` auto | `DevPrintOptions::command_smart_nozzle_blob_detect_mode` | BambuStudio only |
| Non-visual air-printing detection | `air_print_detect`: bool | `MachineObject::command_ams_air_print_detect` | BambuStudio only |
| Air-printing detection, non-visual (the second switch) | `air_printing_detection`: bool | `DevPrintOptions::command_non_visual_airprinting_detection` | BambuStudio only |
| Air purification at print end | `air_purification`: int, `0` disabled, `1` inside, `2` outside | `DevPrintOptions::command_set_purify_air_at_print_end` | BambuStudio only |

"BambuStudio only" is single-source, but BambuStudio is the vendor's client and the sender itself, so the wire shape is not in doubt. bambuddy's `_set_print_option` (`backend/app/services/bambu_mqtt.py`) sends only `auto_recovery` and `auto_switch_filament`.

**`auto_recovery` sends two fields.** BambuStudio sends `"option": (int)auto_recovery << PRINT_OP_AUTO_RECOVERY` (`PRINT_OP_AUTO_RECOVERY = 0`, `DeviceManager.hpp`) alongside `"auto_recovery": bool`; bambuddy sends only `auto_recovery`. bambino follows BambuStudio.

**Air purification here is unrelated to `close_air_filt`**, the error dialog's one-shot "stop purifying now".

**The reply echoes the setting.** P1S `ack-probe` captures (2026-10-07) show the `print_option` reply carrying exactly the field it was sent, for every setting but `air_printing_detection`, which was not probed, e.g. `{"print": {"command": "print_option", "reason": "success", "result": "success", "sequence_id": "…", "sound_enable": true}}`. `auto_recovery` comes back with both `auto_recovery: true` and `option: 1`; `nozzle_blob_detect_v2` and `air_purification` come back as integers. Every reply arrived in 18–62 ms with `result: success`. BambuStudio and OrcaSlicer read `option`/`auto_recovery` from that reply. bambino takes an accepted reply's value into its getters at once, but only for a setting the printer supports: the P1S replied `success` for prompt sound, tangle detection, both nozzle blob modes, air-printing detection and air purification, none of which it has. The next status frame carrying `cfg` or a trusted `home_flag` (see below) replaces the value.

**Reading a setting back.** The ack reports success even on a model without the feature (see the ack table), so only telemetry confirms a change. Each setting's value is in a `cfg` bit (table above) and/or a `home_flag` bit: prompt sound `cfg` 22 / `home_flag` 17, auto-recovery 16 / 4, Filament Backup 18 / 10, tangle detection 23 / 20, nozzle blob v1 24 / 24, nozzle blob v2 `cfg` 43-44 only, air purification `cfg` 36-37 only, air-printing detection `home_flag` 28 only, its second switch (`air_printing_detection`) `cfg` 41 only. Once a printer has sent any `cfg`, read `cfg` alone for every setting it carries; before that, read `home_flag`. On a printer that sends `cfg`, take `home_flag` only from a full status report (more than 30 `print` keys, bambuddy's test): H2D also sends small heartbeat frames whose `home_flag` is partial (bits 8-9 clear with a card inserted). P1 and A1 send no `cfg`, and their small diff frames carry a complete `home_flag` (`tests/mocks/P1S_print_sequence.ndjson`: 4 of 7 `home_flag` frames are 6-8 keys, matching the full reports apart from homing bits), so every status frame counts there. bambuddy applies the full-report test to those families too (for Filament Backup), so a change there waits for the next full report. The same applies to the `home_flag` support bits below. Only status frames count: a `project_file` ack echoes the request's own `"cfg": "0"` (bambuddy #3040). The printer can keep reporting the old value for about 3 s after a change: BambuStudio ignores telemetry for a setting for `HOLD_TIME_3SEC` after sending, and bambuddy's `_xcam_hold_start` comment says "the next 1-2 push_status frames may still carry the printer's OLD cfg for ~3 s".

**Support.** BambuStudio's support bits (`DevPrintOptions.cpp` `ParseDetectionV1_0`; a non-empty `fun` overrides `home_flag`): prompt sound `fun` 8 / `home_flag` 18; tangle detection `fun` 9 / `home_flag` 19; nozzle blob v1 `fun` 13 / `home_flag` 25; nozzle blob v2 `fun2` 15; air purification `fun2` 4; air-printing detection `home_flag` 29, its second switch `fun2` 32. Auto-recovery and Filament Backup have no telemetry bit: `support_auto_recovery_step_loss` and `support_filament_backup` in `resources/printers/*.json` are true on every model, on X1/X1C (`BL-P001`/`BL-P002`) only from firmware `01.01.01.00`. Prompt sound's per-model `support_prompt_sound` is true only on `N1`, `N2S` and `N9` (A1 Mini, A1, A2L).

##### Other Persistent Settings (`set_door_stat`, `set_against_continued_heating_mode`, `print_cache_set`)
Three more settings read back from `cfg` like the `print_option` ones, each with its own command. All three are single-source (BambuStudio). On a P1S, `set_against_continued_heating_mode` acks; `set_door_stat` and `print_cache_set` don't reply (see the ack-correlation section).

| Setting | Request | Value in `cfg` | Support |
| --- | --- | --- | --- |
| Door-open check | `{"system": {"command": "set_door_stat", "config": 0\|1\|2\|3}}`: disabled, warn, pause print, keep printing but slow the toolhead (`MachineObject::command_set_door_open_check`; `DOOR_OPEN_CHECK_ENABLE_SLOW_DOWN = 3` in `DeviceManager.hpp`) | bits 20-21, same codes | `fun` bit 12 (`DeviceManager.cpp`); bambino falls back to the model having a door sensor. `3` only when `fun2` bit 27 is set: BambuStudio never sends it otherwise ("The slow down behaviour only exists on firmwares reporting fun2[27]; never push it elsewhere") |
| Idle heating protection | `{"print": {"command": "set_against_continued_heating_mode", "enable": bool}}` (`DevPrintOptions::command_set_against_continued_heating_mode`) | bits 32-33: `0` off, `1` on, `2` unavailable while heating maintenance runs (meaning from `SafetyOptionsDialog.cpp` UI text) | `fun` bit 62 (`DevPrintOptions.cpp`) |
| Store sent files on external storage | `{"system": {"command": "print_cache_set", "config": bool}}` (`MachineObject::command_set_save_remote_print_file_to_storage`) | bit 19 | none reported; per-model `support_save_remote_print_file_to_storage`: X1, X1C, X2D, P2S, H2S, H2D, H2D Pro, H2C |

BambuStudio shows the door-open check in its Safety Options dialog on models with `support_safety_options: true` (X2D, P2S) and in Print Options elsewhere. Both send the same command.

##### Air Purifier (APS)
An accessory reporting through `print.aux` and `print.device.aps`, from BambuStudio's `DevAirPurifier.cpp`/`.hpp` (`MachineObject::parse_new_info`); ha-bambulab's `pybambu/air_purifier.py` agrees on presence, `device.aps` and the command. bambuddy has no purifier code. Which printers accept the accessory is not recorded.

- **Presence**: `print.aux` (hex string) bit 37.
- **State**: `print.device.aps` with integers `type`, `pm`, `gear`, `rpm`. ha-bambulab also reads `f_type`, `f_use`, `f_to`; bambino leaves those out until a second source agrees.
- **Command**: `{"print": {"command": "part_control", "module": "aps", "action": "2"}}`. `action` is a **string**, `std::to_string(gear)`. Gears (`AIR_PURIFIER_GEAR`): `0` off, `1` silent, `2` standard, `3` max, `15` auto.

Wire framing not verified on hardware.

##### Filament Track Switch
`print.aux` (hex string) bit 29 reports the switch installed (BambuStudio `DevFilaSwitch::ParseFilaSwitchInfo`, `DevFilaSwitch.cpp`). What it changes for `ams_change_filament` is in `05_materials_ams.md` §5.3 (`extruder_id`). The switch's own `print.device.fila_switch` block is not modelled.

##### Setting the Clock (`sntp`)
`{"system": {"command": "sntp", "second": u64, "us": u32, "tz": "UTC+HH:MM", "src": 1, "path": 2}}` (`MachineObject::command_set_sntp`). `tz` is the offset in effect now, formatted by `get_timezone_utc_hm` (`libslic3r/Utils.hpp`): `UTC+00:00`, `UTC-03:30`. `src` is `1` in BambuStudio, the only value documented. `path` is `1` internet, `2` LAN only, `3` USB wired. BambuStudio sends it on every connect and ignores an `err_code` in the reply (`MachineObject::parse_json`), so an unsupporting printer may answer with an error. Which firmware honours it is not recorded. The clock is the one behind `hms[].ts_unix` (`07_diagnostics_hms.md` §7.1). Wire framing not verified on hardware.

##### Camera Detectors (`xcam_control_set`)
Switches one camera detector. The wrapper is `xcam`, not `print` (BambuStudio `DevPrintOptions::command_xcam_control`; bambuddy's `set_xcam_option` builds the same payload):
```json
{
  "xcam": {
    "command": "xcam_control_set",
    "sequence_id": "30020",
    "module_name": "spaghetti_detector",
    "control": true,
    "enable": true,
    "print_halt": true,
    "halt_print_sensitivity": "medium"
  }
}
```
`enable` and `print_halt` are old-protocol fields; BambuStudio still sends both, with `print_halt` always `true`. `halt_print_sensitivity` (`never_halt`, `low`, `medium`, `high`) goes with the five modules that take one. bambuddy omits it for `never_halt`, while BambuStudio sends it.

| `module_name` | Detector | Sensitivity | Support |
| --- | --- | --- | --- |
| `printing_monitor` | AI monitoring (older global switch) | yes | `xcam.cfg` present, else per-model `support_ai_monitoring` |
| `spaghetti_detector` | Spaghetti | yes | `fun` bit 42 |
| `pileup_detector` | Purge chute pile-up | yes | `fun` bit 43 |
| `clump_detector` | Nozzle clumping | yes | `fun` bit 44 |
| `airprint_detector` | Air printing (camera) | yes | `fun` bit 45 |
| `first_layer_inspector` | First-layer inspection | no | per-model `support_first_layer_inspect` (X1, X1C, X1E) |
| `buildplate_marker_detector` | Build plate marker / type | no | per-model `support_build_plate_marker_detect` |
| `plate_offset_switch` | Build plate alignment | no | `fun2` bit 2 |
| `fod_check` | Foreign object | no | `fun2` bit 13 |
| `model_movement_check` | Displacement | no | `fun2` bit 14 |

Values read back from `print.xcam` (see the `xcam.cfg` decoding in `src/types/telemetry/xcam.rs`), and first-layer inspection from `print.cfg` bit 12. `Telemetry::xcam_detector_state` does the routing. AI monitoring (`printing_monitor`) is a separate switch from spaghetti detection, not `xcam.cfg` bit 7: BambuStudio (`DevPrintOptionsParser::ParseDetectionV1_0`) reads it from `print.cfg` bit 15 with sensitivity in bits 13-14, the only field that reports `never_halt`. Without `print.cfg` it reads `xcam.printing_monitor`, else `xcam.spaghetti_detector` (neither when `xcam.cfg` is present), with sensitivity from `xcam.halt_print_sensitivity`, else `medium` when the oldest generation sends `print_halt: true`. BambuStudio reads the reply's `module_name` and `control`/`enable` under `print`. A P1S doesn't reply at all (`ack-probe`, 2026-10-07), so the reply's wrapper on a supporting model is still unknown. bambuddy says the firmware links spaghetti and pile-up sensitivity; that is unconfirmed.

##### Configure Enclosure Buzzer Mode (`buzzer_ctrl`)
Controls the operating behavior of the physical fire alarm buzzer module. Supported on: `H2S`, `H2D`, `H2D Pro`, `H2C`.
```json
{
  "print": {
    "command": "buzzer_ctrl",
    "mode": 0,
    "reason": "",
    "sequence_id": "30015"
  }
}
```
*   `mode`: Integer code representing the target alarm state:
    *   `0`: Silent (disarmed)
    *   `1`: Alarm (triggered)
    *   `2`: Beeping (attention required)

#### Material Settings & Configuration
Modifies filament and preset attributes inside physical or virtual storage slots.

##### Set Tray Filament Attributes (ams_filament_setting)
```json
{
  "print": {
    "command": "ams_filament_setting",
    "sequence_id": "20009",
    "ams_id": 255,
    "tray_id": 254,
    "tray_info_idx": "GFL05",
    "tray_type": "PLA",
    "tray_sub_brands": "PLA Basic",
    "tray_color": "FFFF00FF",
    "nozzle_temp_min": 190,
    "nozzle_temp_max": 230
  }
}
```

The printer refuses this command for the slot feeding a running print, and a P3C also refuses it during a filament load. See "When `ams_filament_setting` Is Refused" in `05_materials_ams.md`.

###### Colour List (`cols`, `ctype`)
A printer that sets `fun2` bit 23 keeps the slot's previous colour when the command carries `tray_color` alone, and still answers success (bambuddy #3767, seen on an H3C). It also needs:
*   `cols`: the filament's colours, each `RRGGBBAA` like `tray_color`; `[tray_color]` for one colour.
*   `ctype`: `0` gradient, `1` multi-colour, `2` single (BambuStudio `DevFilaColorType`, `DevDefs.h`). One colour is always `2`.

BambuStudio (`AMSMaterialsSetting::on_select_ok`, `MachineObject::command_ams_filament_settings`) and bambuddy (`ams_set_filament_setting`) both send the two fields only when the bit is set. bambino sends one colour; it has no multi-colour input yet.

###### Polymorphic Tray ID Rule (`tray_id`)
The directory parameters inside `"ams_filament_setting"` behave polymorphically based on the targeted unit and printer architecture:
*   **Standard AMS Units (`0` to `3`)**: `tray_id` strictly represents the local slot index (`0` to `3`) within the designated unit.
*   **Virtual External Spool (`255` / `254`)**:
    *   **Single-Nozzle Printers (X1, P1, A1 series)**: When targeting the virtual external spool, `ams_id` must be set to `255` and `tray_id` must be set to `254`. Transmitting a local slot index (such as `0`) alongside an `ams_id` of `255` causes the printer's local broker (most notably on the `P1S` track) to reject the payload and return a failure response (`result: "fail"`).
    *   **Dual-Nozzle IDEX Printers (H2D, X2D, H2C series)**: The external spools are mapped as independent virtual units. Both the left external spool (Ext-L, `ams_id: 254`) and the right external spool (Ext-R, `ams_id: 255`) must be configured with `tray_id: 254` (BUG-117; confirmed against BambuStudio's `command_ams_filament_settings`, `DeviceManager.cpp` — `tag_ams_id` `254` or `255` both map to `tag_tray_id = 254`, never `0`).

##### AMS Physical Control (ams_control)
Answers or controls a filament load or change in progress.
```json
{
  "print": {
    "command": "ams_control",
    "param": "resume",
    "sequence_id": "20011"
  }
}
```

`param` is one of the five values `MachineObject::command_ams_control` (`DeviceManager.cpp`) accepts:

| `param` | Sent by BambuStudio for | bambino |
| --- | --- | --- |
| `done` | Error dialog: filament extruded, continue (`FILAMENT_EXTRUDED`); `DBL_CHECK_DONE` | `confirm_filament_loaded` |
| `resume` | Error dialog: not extruded yet, retry (`RETRY_FILAMENT_EXTRUDED`); `CONTINUE`; `RETRY_PROBLEM_SOLVED`; the AMS retry button (`StatusPanel::on_ams_retry`) | `retry_filament_load` |
| `abort` | Error dialog `ABORT`; stopping a filament change (`StatusBasePanel::on_fila_change_abort`, after a confirmation); quitting an extruder switch (`DevExtderSystem::CtrlQuitSwitching`) | `abort_filament_change` |
| `pause`, `reset` | Accepted, no caller recorded here | `AmsControlOp` only |

The error-dialog buttons are in `DeviceErrorDialog::on_button_click` (`DeviceErrorDialog.cpp`). bambuddy's `execute_hms_action` (`bambu_mqtt.py`) sends the same three for them.

**External-spool load prompt.** After an external-spool load the printer asks whether filament came out of the nozzle, with `print_error` `07FF_8007` (main/right hotend) or `07FE_8007` (deputy/left). It waits until it gets `done` or `resume` (ha-bambulab `FILAMENT_LOAD_CONFIRMATION_ERRORS`, `pybambu/const.py`).

##### Trigger Physical RFID Scan (ams_get_rfid)
Commands the designated AMS unit to physically advance the filament in a targeted slot to its internal reader node and execute a passive RFID tag inventory sweep.
```json
{
  "print": {
    "command": "ams_get_rfid",
    "ams_id": 0,
    "slot_id": 1,
    "sequence_id": "20012"
  }
}
```

#### Physical Calibration Controls

##### Hardware Calibration Routines (calibration)
Triggers automatic physical self-test, structural, and alignment calibrations on the physical machine chassis.
```json
{
  "print": {
    "command": "calibration",
    "option": 6,
    "sequence_id": "20013"
  }
}
```

###### Option Bitmask Calculation
The `"option"` value is a 32-bit integer built by evaluating active calibration requests against a strict bitwise parameter mapping:

| Active Bit | Decimal Value | Calibration Target |
| :--- | :--- | :--- |
| **Bit 0** | `1` | Micro-Camera (xcam) Calibration *(Internal)* |
| **Bit 1** | `2` | Auto Bed Leveling |
| **Bit 2** | `4` | Vibration Compensation (Resonance Sweep) |
| **Bit 3** | `8` | Motor Noise Cancellation |
| **Bit 4** | `16` | Nozzle Height/Tilt Calibration (IDEX/Dual-Nozzle only) |
| **Bit 5** | `32` | Heatbed Leveling & Thermal Profile Calibration |
| **Bit 6** | `64` | Nozzle Clumping Position Calibration *(Internal)* |

###### Observed Run Telemetry

**Verification source: direct wire capture, P1S firmware `01.10.00.00`, two runs (`option: 2` and `option: 6`).** This supersedes the earlier assumption that a standalone calibration reports nothing observable.

The command is acknowledged on the report topic before the run starts:

```json
{"command": "calibration", "option": 2, "result": "success", "reason": "success"}
```

During the run the printer reports as if executing a print job, with these distinguishing marks:

*   `print_type` becomes `"system"` (not `"local"`/`"idle"`), and `subtask_name` is `"auto_cali_for_user_param.gcode"`. Together these are the reliable way to tell a calibration sweep from a user print.
*   **`print_type` never lags `gcode_state` in the P1S captures** (three calibrations and four prints seen starting, checked 2026-12-29). At the start of a job it arrives in the same report as the busy state (`RUNNING` for a calibration, `PREPARE` for a print) or an earlier one, and it returns to `"idle"` in the report that says `FINISH`. `cancel_calibration` relies on this. Other models are unchecked.
*   `gcode_state` walks `IDLE` → `RUNNING` → `FINISH`; `mc_print_stage` is `"2"` during the run and `"1"` at finish.
*   `layer_num`/`total_layer_num` are `0` — meaningless here, do not surface them.

**`mc_percent` is a single aggregate ramp over the whole sweep, not per-routine.** It climbs monotonically `0 → 100` with no reset at a routine boundary, and a single-routine run (`option: 2`) covers the same full `0 → 100` range as a two-routine run (`option: 6`). A consumer can therefore drive one progress bar from it, but cannot derive per-routine progress. `mc_remaining_time` populates alongside it and counts down in **minutes** (`26 → 0` on both runs).

**Per-routine boundaries come from `stg`/`stg_cur`, which are emitted in `msg: 1` incremental updates** (see the correction in the numbered notes above — an earlier claim that these were `pushall`-only was wrong). `stg` is the queued stage list for the run and `stg_cur` is the stage currently executing; `stg` empties to `[]` at `FINISH`. The queue corresponds directly to the option bitmask:

| `option` | Routines requested | `stg` | `stg_cur` sequence |
| :--- | :--- | :--- | :--- |
| `2` | Auto Bed Leveling | `[14, 1]` | `255` → `14` → `1` → `0` |
| `6` | + Vibration Compensation | `[14, 1, 3]` | `255` → `14` → `1` → `3` → `0` |
| `62` | + Motor Noise, Nozzle Height, Heatbed Thermal | `[14, 1, 3, 25]` | `255` → `14` → `1` → `3` → `25` → `255` → `0` |

Each supported bit adds exactly one stage. Stage IDs match pybambu's `CURRENT_STAGE_IDS` (`const.py`), which also lists `82` = `heatbed_stabilizing`, annotated "H3C: confirmed on-device as heatbed stabilization"; BambuStudio's `get_stage_string` (`DeviceManager.cpp`) stops at `77`, so `82` is single-source: `14` = `cleaning_nozzle_tip` (an unrequested preamble the firmware always queues first), `1` = `auto_bed_leveling`, `3` = `sweeping_xy_mech_mode` (annotated upstream as vibration compensation), `25` = `calibrating_motor_noise`, `255` = idle in the P1 encoding, `0` = `printing`.

**Unsupported option bits are silently accepted and silently dropped.** The `option: 62` run requested all five externally-documented routines (bits 1-5) on a P1S and queued only four stages: bits 4 (Nozzle Height) and 5 (Heatbed Thermal) produced **no stage at all**. The command was still acknowledged `"result": "success", "reason": "success"`, and no HMS entry or `print_error` was raised at any point in the run. There is therefore no wire-level way to distinguish "routine ran" from "routine silently ignored" other than diffing the requested bitmask against the resulting `stg` queue. Bit 4 being inert on a single-nozzle machine is expected (it is IDEX/dual-nozzle gated); bit 5 being inert on a P1S is a capability limit not previously recorded here.

**`stg_cur` returns to idle (`255`) mid-run, while `gcode_state` is still `RUNNING`.** On the `option: 62` run the last queued stage (`25`) completed around 65%, after which `stg_cur` read `255` for roughly a third of the run before flipping to `0` at 99%. Consumers must treat "no stage currently active" as a normal mid-run condition and not as run completion — `mc_percent`/`gcode_state` are the completion signal, not `stg_cur`. Note also that `stg_cur` reaches `0` near 99% while still `RUNNING`, so the [REF-MQTT-IDLEBUG] gate correctly leaves it readable there.

Unverified beyond this: all observations are P1S, firmware `01.10.00.00`. Bits 0 and 6 are internal and untested. Whether bits 4/5 are inert on other models is unknown.

#### Printer Motion & Operation Parameters

##### Configure Print Feed Speed Level (print_speed)
Dynamically scales maximum velocity and acceleration envelopes during an active print task.
```json
{
  "print": {
    "command": "print_speed",
    "param": "2",
    "sequence_id": "20014"
  }
}
```

###### Speed Parameters Schema
The `"param"` field represents speed scaling targets and must be serialized on the wire as a string containing one of the following scale keys:
*   `"1"`: Silent Mode (50% max acceleration and feedrate limits).
*   `"2"`: Standard Mode (100% nominal feedrate limit).
*   `"3"`: Sport Mode (124% nominal feedrate limit).
*   `"4"`: Ludicrous Mode (166% nominal feedrate limit).

#### Diagnostic Fault Management
Clears active error codes from the printer's active status state.

##### Clear Active Error
```json
{
  "print": {
    "command": "clean_print_error",
    "sequence_id": "20010"
  }
}
```

`clean_print_error` clears the error latch only. The printer's on-screen dialog, and the choice between resuming, ignoring or dismissing the fault, are separate commands — the ones BambuStudio's error-dialog buttons send (`DeviceErrorDialog.cpp`, built in `DeviceManager.cpp`).

##### Error-Dialog Actions

| Command | Extra fields | Purpose | bambino |
| --- | --- | --- | --- |
| `ignore` | `err`, `param: "reserve"`, `job_id` | Skip the next re-check of this fault **and** resume | `ignore_error_and_resume` |
| `resume` / `stop` | `err`, `param: "reserve"`, `job_id` | Resume or stop, naming the fault | `resume_print_after_error` / `stop_print_after_error` |
| `idle_ignore` | `err`, `type` (`0` once, `1` permanently) | Dismiss a non-pausing warning without resuming | `dismiss_error` |
| `ams_control` | `param: "resume"`, `mc_remind_disable: true` | AMS error dialog's "Ignore. Don't Remind Next Time" (`AMS_RESUME_REMIND`); needs no cloud HMS dictionary | `AmsControlRequest::resume_dont_remind` (no client method) |
| `refresh_nozzle` | — | Re-read nozzle information | `refresh_nozzle` |
| `close_air_filt` | — | Turn off air purification | `disable_air_purification` |
| `auto_stop_ams_dry` | — | Stop AMS drying (a different command from `ams_filament_drying` mode `0`; equivalence unknown) | `auto_stop_ams_drying` |

```json
{
  "print": {
    "command": "ignore",
    "err": "83935248",
    "param": "reserve",
    "job_id": "4242",
    "sequence_id": "20011"
  }
}
```

*   **`err` is decimal** here — the `print_error` register value through `std::to_string` (`0x0500C010` → `"83935248"`). `job_id` is the current job's, or `""` when unknown (bambuddy's fallback).
*   **`ignore` vs. `resume`.** A plain `resume` means "I fixed it, re-check": for a fault such as a wrong build plate the firmware re-detects it and pauses again with the same code 1-2 s later. `ignore` suppresses that re-check (bambuddy #1869, which fixed exactly this by switching from `resume`). BambuStudio routes both "ignore and resume" and "ignore, no reminder next time" to `ignore`.
*   **Plain vs. error-aware `resume`/`stop`.** bambuddy deliberately sends the plain `{"command":"resume","param":""}` shape from its own error dialog, confirmed by a user on H2D/H2S to leave `PAUSE` cleanly, so bambino keeps `resume_print`/`stop_print` as the default and offers the error-aware form separately.
*   BambuStudio refuses `ignore`, `idle_ignore`, `resume` and `ams_control` `resume` for a job that may only be resumed at the printer, such as a laser job; see "Jobs That Can't Be Resumed Remotely" below.
*   "Don't remind next time" (`command_dont_remind_next_time`) re-sends a command named by the error's own entry in Bambu's cloud HMS dictionary, with an `err_ignored` integer list. bambino has no access to that metadata and does not implement it.

##### Jobs That Can't Be Resumed Remotely (`job_attr`)

`print.job_attr` is an integer bitmask. Bits 4-7 are the job state (BambuStudio `jobState_ = get_flag_bits(jobAttr, 4, 4)`, `parse_json`, `DeviceManager.cpp`); the other bits are unrecorded. When the state is above `1`, `MachineObject::check_resume_condition` shows "To ensure your safety, certain processing tasks (such as laser) can only be resumed on printer." and nothing is sent. The check runs in `command_task_resume` (`resume`), `command_hms_resume` (`resume` with `err`), `command_hms_ignore` (`ignore`), `command_hms_idle_ignore` (`idle_ignore`) and `command_ams_control` for `resume` only. `pause` and `stop` are never checked. The state starts at `0`, so an unreported `job_attr` allows the resume.

**Single-source (BambuStudio):** neither bambuddy nor ha-bambulab reads `job_attr`. ha-bambulab's captures carry `0`, `3`, `17` and `18`, all state `0` or `1`; none shows a laser job. Its P1P and A1 full reports, and this repo's P1S one, carry no `job_attr`. **Whether the firmware refuses such a resume itself is unrecorded**, so a client that doesn't check may restart a laser with nobody at the machine.

bambino: `PrinterTelemetry::job_attr`, cached across partial frames. `resume_print`, `resume_print_after_error`, `ignore_error_and_resume`, `dismiss_error` and `retry_filament_load` return `InvalidState` when the state is above `1`. The cache is empty on a fresh connection, so `bambino-cli control resume` waits for a full report first, and warns when it has no `job_attr`.

##### Close the On-Screen Error Dialog

```json
{
  "system": {
    "command": "uiop",
    "sequence_id": "9",
    "name": "print_error",
    "action": "close",
    "source": 1,
    "type": "dialog",
    "err": "0500C010"
  }
}
```

Unlike the commands above, `err` is **8 uppercase hex digits** (`%08X`). `source` is `0` for the printer's own UI and `1` for BambuStudio. BambuStudio sends it once whenever its own copy of the dialog closes (`m_uiop_sent`); bambuddy sends it after `clean_print_error` for its "double-check OK" button. bambino: `close_error_dialog`.

`ignore`, `idle_ignore`, `uiop`, `refresh_nozzle`, `close_air_filt` and `auto_stop_ams_dry` are not in bambino's ack-correlated set: no `ack-probe` run has shown that they echo their `sequence_id`, so their handles settle on publish. The error-aware `resume`/`stop` share the plain commands' names and so are correlated like them.

*(Verification source: BambuStudio `MachineObject::command_hms_ignore`/`_resume`/`_stop`/`_idle_ignore`, `command_clean_print_error_uiop`, `command_refresh_nozzle`, `command_purification_disable`, `command_ams_drying_stop` in `src/slic3r/GUI/DeviceManager.cpp`, and their call sites in `DeviceErrorDialog.cpp`; bambuddy's HMS action dispatcher in `backend/app/services/bambu_mqtt.py`, September 2026.)*

#### Command Acknowledgment Envelope [REF-MQTT-ACK]

All commands published to the request topic produce an acknowledgment response on the report topic. The ack echoes the command name and the client's `sequence_id`, enabling correlation. The envelope varies by command family:

**Print commands** (gcode_line, pause, resume, stop, clean_print_error, calibration, print_speed, etc.):
```json
{
  "print": {
    "command": "<echoed_command_name>",
    "param": "<echoed_param_if_present>",
    "reason": "success",
    "result": "success",
    "sequence_id": "<echoed_sequence_id>"
  }
}
```

**System commands** (ledctrl):
```json
{
  "system": {
    "command": "ledctrl",
    "led_node": "<echoed>",
    "led_mode": "<echoed>",
    "led_on_time": 0,
    "led_off_time": 0,
    "loop_times": 0,
    "interval_time": 0,
    "reason": "success",
    "result": "success",
    "sequence_id": "<echoed_sequence_id>"
  }
}
```

**Observed behavior (P1S, firmware 2025):** All tested commands return `result: "success"` regardless of whether the command had a meaningful effect. This includes motion commands when axes are unhomed, pause/resume/stop when no print is active, and clearing errors when none exist. The ack confirms command *receipt and dispatch*, not successful *execution*. Clients must not treat `result: "success"` as confirmation that the intended physical action occurred.

The printer's own incremental `push_status` telemetry uses an independent `sequence_id` counter (starting from low values like `0` or `1`; captures show `"11"` and `"58"`), separate from the client's command sequence IDs. **A number alone does not identify an ack.** The report topic is shared: every subscriber receives every client's echoes, and the ranges overlap —

| Party | `sequence_id` range | Source |
| :--- | :--- | :--- |
| Printer `push_status` | counts up from 0 | wire captures |
| bambuddy | counts up from 1; hardcodes `"0"` for pause/resume/stop/clean_print_error/print_speed | `backend/app/services/bambu_mqtt.py` |
| BambuStudio | `20000..30000` for its own commands, `0` for cloud | `DeviceCore/DevUtil.h` `STUDIO_START_SEQ_ID`/`STUDIO_END_SEQ_ID`/`CLOUD_SEQ_ID` |
| bambino | `30000..i32::MAX`, seeded from the wall clock per connect | `src/client/mod.rs` `SEQUENCE_ID_FLOOR` |

Correlate on the echoed `command` name and `sequence_id` together. BambuStudio shows an error dialog for any echo with an `err_code` whose `sequence_id` falls in its own range, so a third-party client minting ids there would raise dialogs in a user's open BambuStudio.

###### Ack Correlation Confirmed by Wire Capture (P1S, firmware 2025)

A `bambino-cli ack-probe` run (issue #26) published each of the following with a client-chosen `sequence_id` and captured the response stream for 5s. All eight echoed that exact `sequence_id` back inside a `print` wrapper carrying the same `command` name, 13–57ms after publish, with background `push_status` traffic interleaved in six of the eight windows:

| Command | Ack latency | `result` |
| :--- | :--- | :--- |
| `ams_control` | 13ms | `success` |
| `ams_get_rfid` | 22ms | `success` |
| `skip_objects` | 35ms | `success` |
| `set_airduct` | 50ms | `success` |
| `print_option` | 16ms | `success` |
| `buzzer_ctrl` | 15ms | `success` |
| `ams_change_filament` | 29ms | `success` |
| `project_file` | 57ms | `success` |

This extends the "success regardless of effect" observation above in an important direction: `set_airduct` and `buzzer_ctrl` address hardware a P1S does not physically have (no chamber airduct damper, no fire-alarm buzzer), and `project_file` named a `.3mf` that does not exist on the SD card. All three still acked `result: "success"`. The ack therefore does not confirm feature support or file existence, only that the command reached the broker.

`project_file`'s ack echoes the entire submitted payload back verbatim (every flag, `task_id`/`subtask_id`/`project_id`, and the derived `url`), unlike the other commands' compact `command`+`reason`+`result`+`sequence_id` envelope.

Not confirmed by this run: whether any of these behave the same on other models. The capture is P1S-only.

A second P1S run (2026-10-07, 5s windows) tested the settings commands from #616-#619:

| Command | Wrapper sent | Result |
| :--- | :--- | :--- |
| `set_against_continued_heating_mode` | `print` | acked in 18ms, `print`-wrapped, `result: success` (the P1S lacks the feature) |
| `xcam_control_set` | `xcam` | no reply; `push_status` arrived in the window |
| `set_door_stat` | `system` | no reply; `push_status` arrived in the window |
| `print_cache_set` | `system` | no reply; `push_status` arrived in the window |

The three silent commands address features the P1S doesn't have. So did `set_airduct` and `buzzer_ctrl`, which ack anyway, so a missing feature alone doesn't explain the silence. A likely explanation (inferred, not verified) is that P1S firmware has no handler for these commands at all. Whether a model that supports them replies is unknown. The same run re-confirmed `ams_control`, `skip_objects`, `set_airduct`, `print_option`, `buzzer_ctrl` and `get_access_code`. Its `print_option` reply also echoed the setting field sent (`sound_enable: true`), which matters for #615.

###### Ack Verdict Vocabulary

BambuStudio and bambuddy agree on how an echo says a command was refused. bambino decodes it into `CommandOutcome` (`src/client/command.rs`):

| Field | Meaning | Source |
| :--- | :--- | :--- |
| `result` | `"success"`, or a refusal spelled `"fail"` (BambuStudio `DeviceCore/DevCalib.cpp`; bambuddy `await_cali_ack`) or `"failed"` (signature-verify refusal, §3.2). The inbound `project_file` push spells success `"SUCCESS"`, so compare case-insensitively. | both |
| `result` absent | Receipt with no verdict, unless `err_code` is set. bambuddy #2732 records P1S firmware 01.10.00.00 answering `ams_filament_setting` with a bare `{command, sequence_id}` while refusing it. In bambino's run on that firmware the refusal carried `err_code` (§3.2). Not success. | bambuddy `_handle_dev_mode_probe_response` |
| `reason` | Free text, e.g. `"mqtt message verify failed"`. `"success"` on accepted commands. | both |
| `err_code` | Integer device error code; `0` means none. BambuStudio raises its error dialog for any non-zero value regardless of `result`, through the same `DeviceErrorDialog::show_error_code` as the `print_error` register, so it decodes as `MMMM_CCCC` the same way. `84033543` means the command was not signed, when `reason` is absent, empty (both seen on a P1S, §3.2) or contains `verify failed` (open-bamboo-networking `research/`). With any other `reason` it may not: BambuStudio's H2D catalog (`hms_en_094.json`) gives the code an unrelated filament-loading text. | BambuStudio `DeviceManager.cpp`, `StatusPanel.cpp` |
| `errno` | Per-command integer. `ams_change_filament`: `-2` chamber too hot, `-4` AMS too hot to load without softening the filament; `soft_temp` (°C) gives the limit when present. `set_ctt`: `-2` low-temperature filament loaded, `-4` target below 40 °C so control will not activate. | BambuStudio `DeviceManager.cpp` |

###### Effect Signals: Did the Command Do Anything?

Because an ack confirms receipt only, whether a command took effect has to be read from later telemetry, and the field differs per command. Telemetry carries the printer's own `sequence_id` counter, so none of these can be tied to the causing command by id — attribute by the command's scope (which tray, which axis) and a short window after its ack. That attribution is a heuristic.

| Command (bambino method) | Effect signal | Refusal signal |
| :--- | :--- | :--- |
| `pause`/`resume`/`stop` (`pause_print`, `resume_print`, `stop_print`, `cancel_calibration`) | `print.gcode_state` (`Telemetry::print_status`) | `print_error`, HMS |
| `project_file` (`start_print`) | `gcode_state` leaving `IDLE`/`FINISH`, `subtask_name` | `print_error` (e.g. `0500_4003` on replay, §3.4), HMS |
| `gcode_line` homing (`home_axes`) | `home_flag` bits 0-2 (`is_all_axes_homed`, `wait_for_homing`) | HMS |
| `gcode_line` motion (`move_relative`, `extrude`) | none reported — no absolute position over MQTT | HMS |
| `gcode_line` heaters (`set_bed_temperature`, `set_nozzle_temperature`, `set_chamber_temperature`) | `bed_target_temper`, `nozzle_target_temper`, chamber target | HMS |
| `gcode_line` fans (`set_fan_speed`) | `cooling_fan_speed`, `big_fan1_speed`, `big_fan2_speed` | — |
| `ams_filament_drying` (`dry(..).send()`, `stop_drying`) | AMS unit `dry_status`, `dry_sub_status` | `dry_block_reasons` (`dry_sf_reason`); for a start, see "Reading the Result of a Drying Start" below |
| `ams_change_filament`/`ams_control` (`change_filament`) | `ams_status` main/sub state, tray `tray_now` | ack `errno` (above), HMS |
| `ams_filament_setting` (`set_tray_filament`) | tray `tray_type`, `tray_color`, `tray_info_idx`, `nozzle_temp_min`/`nozzle_temp_max` read back on the next push (bambuddy #2756); the ack can say `success` over a corrupted colour (P1S) | ack `result` |
| `extrusion_cali_sel` (`select_k_profile`) | tray `cali_idx` | ack `result` |
| `extrusion_cali_set`/`_del` | `get_k_profiles` read-back (bambuddy `await_cali_ack` doc: "callers that need certainty read the calibration table back") | ack `result`/`reason` |
| `ledctrl` (`set_led`) | `lights_report` node `mode` | — |
| `set_airduct` (`set_airduct_mode`) | `device.airduct` mode | none: acks success on models without a damper (P1S) |
| `buzzer_ctrl` (`set_buzzer_mode`) | none reported | none: acks success on models without the hardware (P1S) |
| `print_option` (`set_prompt_sound`, `set_auto_recovery`, ... in `src/client/print_options.rs`) | `print.cfg` bit, else `home_flag` bit (the matching getter, e.g. `prompt_sound_enabled`); the reply echoes the field sent | none: acks success on models without the feature (P1S), so setters check `Capabilities` first |
| `set_door_stat`, `set_against_continued_heating_mode`, `print_cache_set` | `print.cfg` bits 20-21, 32-33, 19 (`door_open_check`, `idle_heating_protection`, `store_sent_files_enabled`) | none known; only `set_against_continued_heating_mode` replies on a P1S |
| `xcam_control_set` (`set_xcam_detector`) | `print.xcam` detector fields (`xcam()`), `print.cfg` bit 12 for first-layer inspection | none known; no reply on a P1S |
| `calibration` (`start_calibration`) | `gcode_state`, `stg_cur` stage | unsupported option bits are silently dropped (§3.3) |
| `skip_objects` | `s_obj` list; a P1S (`01.10.00.00`) sends it only in full status reports, so a frame without it says nothing: keep the last list until the job changes (bambuddy #3980) | — |

###### Reading the Result of a Drying Start

`AmsUnit::drying_start_result()` (`AmsZone::drying_start_result()` for a start that named a zone) applies these rules to one report. Use only reports that arrive after the ack.

| Report | Result |
| :--- | :--- |
| `dry_status` `1` (Checking) or `2` (Drying) | started |
| otherwise, a `dry_sf_reason` code other than `4` and `6` | refused, for that reason |
| anything else, `3` (Cooling) and `4` (Stopping) included | nothing yet |

*   Codes `4` (already starting) and `6` (already drying) say that the unit can't take another start, so after a start they mean it worked. `6` is an ordinary value on a unit that is drying: bambuddy's `test_h3c_ams3h.py` has it in its drying data.
*   Cooling and Stopping belong to an earlier cycle that is ending.
*   The reading of `4`, and which statuses count as started, are inferred from the names and the upstream sources. No capture of a start being accepted or refused has been checked.
*   P1-family firmware never sends `dry_sf_reason` (bambuddy, `PrintersPage.tsx`), so there a refused start only ever reads as nothing yet.

**How long to wait after the ack.** No measurement exists. bambuddy gives up after 30 s in its UI (`DRY_START_CONFIRM_MS`) and ignores a missing countdown for 120 s in its scheduler (`SCHEDULED_DRYING_GRACE_SECONDS`, "firmware needs time to report dry_time"). A countdown that is set but stands still isn't a running cycle either (`05_materials_ams.md`, "An Accepted Drying Command Is Not Proof of a Running Cycle").

---

### 3.4 Mechanical & Firmware Quirks

#### Keep-Alive Socket Zombies [REF-MQTT-ZOMBIE]
Under certain conditions, the broker on P1P, P1S, and A1 series printers enters a state where the TCP socket remains established and publishes telemetry updates, but completely ignores or discards incoming control commands published to the `request` topic. This write-channel silent failure can only be detected on the wire by verifying that the printer publishes a corresponding state change or response payload on the `report` topic within 10 seconds of a write transaction.

#### Local QoS 1 Queue Replay Errors [REF-MQTT-REPLAY]
When re-establishing an MQTTS connection with Clean Session = False, the broker's QoS 1 queue replay mechanism may retransmit previously unacknowledged control commands (such as `project_file`) on the command topic. Replaying a print job payload (`project_file`) while a print is already actively running causes the motion-controller board to throw error `0500_4003` (MicroSD Read/Write Exception) and halt execution.
