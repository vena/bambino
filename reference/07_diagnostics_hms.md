# Chapter 7: Diagnostic Mapping & Calibration Profiles

---

### 7.1 HMS Telemetry Decoding [REF-DIAG-HMS]

The physical printer communicates active hardware faults, operational warnings, and diagnostic status logs using two main pathways inside the `"print"` telemetry report envelope: the `"hms"` array of objects and the `"print_error"` 32-bit integer register.

#### 1. The `"print_error"` Register
The `"print_error"` field contains a single 32-bit packed integer representing the primary system execution error. To convert this integer into a Unified HMS Key, the following normalization is executed:

1. Read the 32-bit decimal integer (e.g., `83902476`).
2. Convert the integer to an 8-character uppercase hexadecimal string, padded with leading zeros (e.g., `"0500400C"`).
3. Split the string into two 4-character blocks separated by an underscore (e.g., `"0500_400C"`).

#### 2. The `"hms"` Telemetry Array
The `"hms"` array contains active system faults represented as objects with `"attr"` and `"code"` keys. On X2, H2, and P2 series models, each entry may also include optional timestamp fields:
*   `ts_boot`: Seconds since boot when the alert was raised (`u64`).
*   `ts_unix`: calendar timestamp string when the alert was raised (e.g. `"20260426002648"`, format `YYYYMMDDHHmmss`) — despite the name, **not** Unix epoch seconds. It comes from the printer's own clock, which LAN-mode printers don't keep synced, so it is not guaranteed UTC. Exposed as `HmsEntry::ts_local`.

To convert the `attr` and `code` fields into a standard 16-character wiki troubleshooting key (`MMMM_MMMM_CCCC_CCCC`), apply the following binary unpacking steps:

```python
attr_high = (attr >> 16) & 0xFFFF
attr_low = attr & 0xFFFF
code_high = (code >> 16) & 0xFFFF
code_low = code & 0xFFFF

unified_hms_key = f"{attr_high:04X}_{attr_low:04X}_{code_high:04X}_{code_low:04X}"
```

*Example*: If `attr` = `50331904` and `code` = `65543`:
*   `attr_high` = `(50331904 >> 16) & 0xFFFF` = `768` -> `"0300"`
*   `attr_low`  = `50331904 & 0xFFFF` = `256` -> `"0100"`
*   `code_high` = `(65543 >> 16) & 0xFFFF` = `1` -> `"0001"`
*   `code_low`  = `65543 & 0xFFFF` = `7` -> `"0007"`
*   **Resulting Wiki Slug**: `0300_0100_0001_0007`

##### Wiki Slug Delimiter Domain Boundary
Troubleshooting routing paths on the official wiki are resolved strictly using underscore-delimited formats (`MMMM_MMMM_CCCC_CCCC`). Hyphenated formats are not resolved by the server.

#### 3. Community / Local 8-Character Short-Code Format
To facilitate local lookup of error descriptions without querying remote wiki services, and to match the raw error formats displayed on the physical machine's LCD screen (e.g. `[0500-400E]`), diagnostic parsers construct an abbreviated 8-character short-code:

*   **From the `print_error` Register**:
    The split 4-character blocks are concatenated directly with an underscore separator:
    ```text
    short_code = f"{module:04X}_{error:04X}"
    ```
    *(Example: `83902476` decimal -> `0x0500400C` hex -> `"0500_400C"`)*

*   **From the `hms` Telemetry Array**:
    The high-word (16 bits) of the `attr` parameter and the low-word (16 bits) of the `code` parameter are unpacked and joined with an underscore separator:
    ```text
    short_code = f"{(attr >> 16) & 0xFFFF:04X}_{code & 0xFFFF:04X}"
    ```
    *(Example: `attr = 50331904` (0x03000100) and `code = 65543` (0x00010007) -> `"0300_0007"`)*

#### Severity Scale & Module Identification
The severity level of the diagnostic alert is extracted from the high 16 bits of the `code`
parameter (BUG-108 — not `attr`; confirmed against BambuStudio's `parse_hms_info`,
`DevHMS.cpp`, identical in OrcaSlicer, and pybambu's `get_HMS_severity`):

```python
severity = (code >> 16) & 0xFFFF
```

*   **`1`**: Fatal Error (Immediate execution halt required).
*   **`2`**: Serious Alert (Requires user attention before resuming).
*   **`3`**: Warning (Non-blocking warning or environmental notice).
*   **`4`**: Information / Prompt (Routine user prompt or action confirmation).

The source hardware module is identified by the fourth byte of the `attr` parameter:

```python
module_id = (attr >> 24) & 0xFF
```

#### Real Hardware Faults vs. Non-Error Status Codes
The printer publishes both hardware failures and non-error state indications (such as axis homing progress) within the `print_error` and `hms` registers. For `print_error`, non-error state indications are represented by low-word values less than `0x4000` (16384 decimal); only codes with a low 16-bit value `>= 0x4000` represent actual faults. For `hms` entries specifically, the check must compare the **full 32-bit `code`** against `0x4000`, not just its low 16 bits (BUG-109 — confirmed against BambuStudio's bundled `resources/hms/hms_en_093.json` fault catalog: 4591/4592 cataloged genuine `hms[]` faults have `code_low < 0x4000`, so a low-word-only check misclassifies nearly every real fault as a non-fault status step).

**A `print_error` has no level field; the first hex digit of its low word stands in for one.** `0x4xxx` stops the task, `0x8xxx` pauses it, and `0xCxxx` is a prompt, which map onto the `hms[]` alert levels 1 (error), 2 (warning) and 3 (notification). Anything else is an invalid level. This is consistent with the `>= 0x4000` fault threshold above. *(Verification source: bambuddy `hms_errors.py` `alert_level_from_print_error`, issue #2728; single source — BambuStudio has no equivalent derivation.)*

##### User-Action Echoes
During user-initiated print cancellations, the firmware raises specific confirmation codes (such as `0300_400C` and `0500_400E`) to confirm cancellation has completed. These are status confirmations, not active faults, and must not be treated as actual system errors.

##### Progress Messages in `hms[]`
Some `hms[]` entries clear the `0x4000` threshold yet describe a routine step in progress, and stay listed for as long as the step runs. bambino excludes them from `is_genuine_fault` by their full `attr`/`code` pair (`HMS_STATUS_STEPS` in `src/diagnostics/hms.rs`):

| Wiki key | Catalog text | Source |
|---|---|---|
| `0C00_0300_0003_000B` | "Inspecting the first layer: please wait a moment." | BambuStudio `resources/hms/hms_en_093.json` (`ecode` `0C0003000003000B`); ha-bambulab `pybambu/const.py` `HMS_STATUS_CODES`, observed on an X1C during first-layer inspection (ha-bambulab issue 1698) |
| `12FF_2000_0003_0007` | "Checking the filament location of all AMS slots, please wait." | BambuStudio `resources/hms/hms_en_093.json` (`ecode` `12FF200000030007`) |

Neither BambuStudio nor bambuddy filters these; both show every `hms[]` entry, so the fault/step split is bambino's own. Add a code only when its catalog text describes a progress step, not a fault.

##### `0500_0500_0001_0007` — Control Commands Silently Refused

Firmware from roughly `01.08.03.00beta` / `01.08.05.00` onward can reject a control command whose authorization it cannot verify, and reports it as an HMS entry with `attr = 0x05000500`, `code = 0x00010007`.

**Don't use it to tell whether Developer Mode is on.** It records that a command was refused, not the current mode. On a P1S (firmware `01.10.00.00`, LAN-only mode on), starting with no alert:

1. After Developer Mode was turned off, `hms[]` was still empty until the first `print` command was refused. The entry then arrived within that command's 5 s window.
2. After Developer Mode was turned back on, the entry was still there with its original timestamp at the start and end of a run in which the printer accepted commands.

bambino doesn't read it to tell the mode (`src/client/access.rs`).

With Developer Mode off, telemetry, `get_version` and some `system` commands keep working, so the connection looks healthy and the printer looks idle, while every `print` command tested on that P1S was refused. The refusal is an echo with `err_code` `84033543` and no `result`, so a client that checks only `result` sees nothing wrong. `extrusion_cali_get` is refused too, although it only reads. See "Unsigned Commands with Developer Mode Off" in `03_mqtt_telemetry.md`.

**The 16-character form is load-bearing here.** The meaning lives in `attr`'s low half (`0500`) and `code`'s high half (`0001`):

```
16-char (MMMM_MMMM_CCCC_CCCC):  0500 0500 0001 0007   <- identifies the condition
 8-char (MMMM_CCCC):            0500      0007        <- matches nothing in any catalog
```

The 8-character LCD short code collapses it to `0500_0007`, which appears in no published HMS catalog. Anyone triaging from the short code alone will find nothing and conclude the entry is spurious. Use the 16-character key — `decode_hms_alert` (`src/diagnostics/hms.rs`) produces both, and `DecodedHmsAlert` exposes the 16-character form alongside the 8.

*(Verification source: bambuddy, `backend/app/services/bambu_mqtt.py` — the constant, with the attr/code split explained in the comment above it — and their scheduler's `_mqtt_commands_rejected`, which acts on it. Source issue: bambuddy #2732, which describes the commands as dropped in silence and says `extrusion_cali_get` still answers; the P1S above contradicts both. The P1S results are bambino's own, from `ack-probe` (#907). **The firmware version boundary is theirs and has not been independently checked here**; record it as reported, not established.)*

#### Linking a Code to Its Wiki Page [REF-DIAG-HMS-WIKI]

Wiki paths contain a model family (`/en/x1/troubleshooting/hmscode/0300_0100_0001_0007`, `/en/h2/...`, `/en/p2s/...`) that can't be derived from the code, and one printer's codes can live under several families. Use Bambu Lab's redirector, which picks the page:

```
https://e.bambulab.com/index.php?e=<code>&d=<serial prefix>&s=device_hms&lang=<en|zh-cn>
```

*   `e`: the 16-character wiki key **without underscores** (`0300010000010007`). With underscores it redirects to the HMS home page.
*   `d`: selects the model's page. The 3-character serial prefix is enough. BambuStudio sends the full serial; don't, since it identifies the printer. Without `d`, the redirector picks a page itself (the X1 one in every case tested). An unrecognized prefix goes to the home page.
*   `lang`: `zh` and `zh-cn` give the Chinese page. `en`, `de` and an invalid code all gave the English one.
*   A code with no page for that model redirects to `https://wiki.bambulab.com/en/hms/home`. `0300010000010007` does this for H3C (`32X`), while every other known prefix gets a page.

`DecodedHmsAlert::wiki_url` (`src/diagnostics/hms.rs`) builds this URL for the model recorded on the alert.

**The redirector has no page for a `print_error` code.** 59 codes sampled evenly from the 881 in the H2D `device_error` catalog all redirected to the home page, with `s=device_error` (with and without `d`) and with the bare `?e=<code>` form bambu-printer-manager generates (`bambutools.py`). Direct `hmscode/0700_8006`-style paths return 404. No upstream links them either: BambuStudio calls `get_hms_wiki_url` only for `hms[]` items (`HMSPanel.cpp`), ha-bambulab's `wiki_links.json.gz` holds only 16-character codes, and bambuddy links every error to the home page. Matching by description to an `hms[]` code isn't a workable substitute: only 29 of the 881 share their text with one, and some of those match many codes.

The wiki does cover some of them, outside the redirector. `https://wiki.bambulab.com/en/hms/error-code` is one table of `print_error` codes and their descriptions, not split by model. In it, only `0300_800B` links to a page of its own (`/en/hmscode/0300800B-cutter-is-stuck`, for the A1 series), and that path can't be built from the code. The redirector sends `0300800B` to the home page for A1, A1 mini and P1S prefixes. *(Checked live 2026-12-29.)*

The description text does exist, in the same catalog BambuStudio downloads: `https://e.bambulab.com/query.php?lang=en&d=<serial prefix>` returns `data.device_error.<lang>[]` for `print_error` and `data.device_hms.<lang>[]` for `hms[]`, each entry an `ecode` (no underscores) and an `intro` (the text, sometimes empty).

*(Verification source: BambuStudio `HMS.cpp` `get_hms_wiki_url` and `DevHMSQuery.cpp`; redirector, wiki and catalog responses checked live 2026-12-24.)*

---

### 7.2 Pressure Advance (K-Profile) Calibration [REF-DIAG-KPROF]

The printer's onboard EEPROM database houses user-configured Linear Advance (Pressure Advance) K-factor calibration profiles. These profiles are managed, queried, and loaded via direct MQTTS command schemas.

#### Query Calibration Profiles Database
To retrieve all stored profiles from the machine's database, publish the `"extrusion_cali_get"` command:

```json
{
  "print": {
    "command": "extrusion_cali_get",
    "filament_id": "",
    "nozzle_diameter": "0.4",
    "sequence_id": "50001"
  }
}
```

**A diameter-scoped response is the complete table for that one nozzle diameter, and it echoes the *requested* diameter rather than reflecting installed hardware.** What a bare request (`command` + `sequence_id` only, no `nozzle_diameter`/`extruder_id`/`nozzle_id`) returns depends on the machine, and BambuStudio fetches in two regimes accordingly:

*   **Multi-extruder machines, or machines with a supported nozzle rack** (`MachineObject::supports_full_pa_calib_table()`): one bare request, whose reply is treated as the complete table across every diameter and extruder.
*   **Every other machine**: one request per nozzle diameter *the model supports* — not per installed nozzle, since `cali_version` does not change on a nozzle swap — falling back to `0.4` when the model lists none. Replies are merged, each replacing only the rows its own request covered.

Requests are sent one at a time, and `nozzle_diameter` is written only when the request is diameter-scoped. `filament_id` scopes the query to one preset; upstream sends an empty string for "all filaments".

*(Verification source: BambuStudio `src/slic3r/GUI/DeviceCore/DevCalib.cpp` `DevCalib::PrepareFetchQueue` and `src/slic3r/GUI/DeviceManager.cpp` `supports_full_pa_calib_table` / `command_get_pa_calibration_tab`, September 2026. That the firmware's bare reply really is complete on those machines is the vendor's reliance, not a bambino hardware capture.)*

##### Optional Request Scoping Fields

BambuStudio sends four further request fields, each only when it has a value for it. They narrow which table comes back and are omitted entirely otherwise — an absent field is not the same as a zero.

| Field | Type | Sent when | Meaning |
| --- | --- | --- | --- |
| `extruder_id` | int | BambuStudio's `use_extruder_id` is set | Which hotend's table to return — `0` right/main, `1` left/deputy. Matters on a dual-nozzle machine, where a `cali_idx` is **not** unique across hotends (see "Resolving a Slot to a Profile" below). |
| `nozzle_id` | string | `use_nozzle_volume_type` is set | Flow-type-qualified hotend designation, e.g. `"HS00-0.4"` (standard) or `"HH00-0.4"` (high flow). A printer can hold profiles for both against one diameter, with the same filament reading a different K through each. |
| `nozzle_pos` | int | position is non-negative | Rack position of the target hotend on a machine with a nozzle rack. Always sent together with `nozzle_sn`. |
| `nozzle_sn` | string | as above | Serial number of the target hotend. Paired with `nozzle_pos`; the two together identify a specific physical hotend rather than a carriage. |

*(Verification source: BambuStudio's `extrusion_cali_get` constructor, transcribed into this crate's `ExtrusionCaliGetPayload` doc comments in `src/diagnostics/kprofile.rs`. The `nozzle_id` flow-code vocabulary is separately corroborated by bambuddy issue #3044 / commit `e5a18bf5`, cited below.)*

Two consequences worth stating separately, both of which bambino already handles:

*   Match responses on `sequence_id`. The report topic is shared, so an unmatched read can pick up BambuStudio's response to its own query.
*   Do **not** feed the response's `nozzle_diameter` into live nozzle state. It is the echo of what was asked for, and folding it back in clobbers the real installed nozzle size (bambuddy #2663 — theirs typically left `0.8`, the last diameter probed).

*(Verification source: bambuddy issue #2854. Their client buckets responses per diameter, queries only the fitted diameters, and deliberately keeps the response out of nozzle state.)*

#### Resolving a Slot to a Profile

The two facts below are exactly the traps a consumer falls into, and neither is inferable from the payload shapes above. bambino does no slot-to-K resolution itself, so nothing in the crate depends on them — but this is where a consumer would look.

**1. `cali_idx` is not uniquely keyed per nozzle.** Both of these occur on real hardware:

*   Two profiles share a `cali_idx` and differ only by `extruder_id`. Measured on an H2C: index 16 = left, black PLA, K=0.018; index 15 = right, K=0.020.
*   One profile is what slots on *both* extruders point at. An X2D with one AMS 2 Pro per hotend filed every entry under a single extruder, so the second AMS's slots referenced the first's entries.

Upstream's resolution rule runs in two ordered steps:

1.  A profile filed under the slot's own `extruder_id` wins outright.
2.  If the slot's extruder appears **nowhere** in the table, its tagging carries no information about this slot, so match on `cali_idx` alone — accepting the answer only when the candidates agree on one `k_value`, using the **currently installed nozzle diameters as the tie-break**. That diameter check is what separates a live table from one left behind by a nozzle since swapped out.

The condition on step 2 is load-bearing. Where the table *does* distinguish extruders, a slot pointing at an index only the other hotend has is a real miss — index 16 means entry 16 *of that nozzle's table*, and the other's entry 16 is a different profile. Falling back there is how the wrong K gets shown. If neither step singles out one value, return nothing: a blank is a smaller error than confidently printing the other nozzle's number.

BambuStudio is looser — `CalibUtils::get_pa_k_n_value_by_cali_idx` scans the whole history for a matching `cali_idx` and takes the first hit regardless of nozzle.

**2. `nozzle_id` encodes flow type, and is empty on some models.**

*   `HH00-0.4` = high flow, `HS00-0.4` = standard. A printer can hold both for one diameter — an H2D was observed with 102 high-flow entries against 6 standard ones — and the same filament reads a different K through each.
*   The **fitted** nozzle reports `HH01`, not `HH00`. Comparison must be on the first **two** characters. The trailing digits are the nozzle **material** (`00` stainless steel, `01` hardened steel, `05` tungsten carbide; BambuStudio `DevNozzleSystem.cpp` `_str2_nozzle_type`), and BambuStudio's `_generate_nozzle_id` (`DeviceManager.cpp`) always writes `00` into a K-profile `nozzle_id`, so a calibration table never distinguishes materials.
*   Second-character flow codes BambuStudio emits in `nozzle_id`: `S` standard, `H` high flow, `U` TPU high flow, `T` TPU 2.85 (`TPU285`, new with the H3C), `B` E3D high flow (`_generate_nozzle_id`; read back by `DevCalib.cpp` `convert_to_nozzle_type`). `convert_to_nozzle_type` also reads `E` as high flow (`str[1] == 'H' || str[1] == 'E'`), for P1 high-flow PA profiles; `_generate_nozzle_id` does not emit it. BambuStudio alone.
*   An **X1C declares an empty `nozzle_id` on every profile** (probed live: all eight, against a four-digit `cali_idx` and a populated `setting_id`). A model-capability flag is therefore the wrong thing to gate on — handle the emptiness directly. The firmware does signal it: `flag3` bit 21 is `IsSupportKNByNozzleId` (BambuStudio `DeviceManager.cpp` `parse_json` → `DevCalib::ParseSupportKNByNozzleId`), set when the firmware keys K/N calibration by `nozzle_id`, and `CaliHistoryDialog.cpp` `support_nozzle_volume` checks it. Handling the emptiness directly stays right: the bit is BambuStudio's alone.

Note this is the *same* flow-code vocabulary as `NozzleInfo`'s `type` key on H2-generation printers, but `type` reports nozzle **material** on legacy printers — see §3's note on that key.

*(Verification sources: bambuddy issue #3044 and commit `e5a18bf5`.)*

**A tray `cali_idx` of `-1` can mean "selection lost", not only "never calibrated".** An X1C power-cycled mid-print came back with every tray at `cali_idx: -1` while spools, tags and remain% were unchanged. A consumer that detects AMS changes only from tray type, tag or remain% will miss this and print on the default K. *(Verification source: bambuddy `kprofile_drift.py`, issue #3219; single observation.)*

#### Calibration Profiles Database Telemetry Schema (The Read Stream)
The printer returns the complete onboard profile list over the report topic (`device/{serial_number}/report`). Parsers must inspect the payload to extract the `"filaments"` array nested inside the query response envelope:

```json
{
  "print": {
    "command": "extrusion_cali_get",
    "sequence_id": "50001",
    "nozzle_diameter": "0.4",
    "filaments": [
      {
        "cali_idx": 4,
        "filament_id": "GFA01",
        "nozzle_diameter": "0.4",
        "nozzle_id": "HS00-0.4",
        "extruder_id": 0,
        "name": "My Custom PLA Matte",
        "k_value": "0.022000",
        "n_coef": "0.000000",
        "setting_id": "GFSA00"
      }
    ]
  }
}
```

Single-nozzle firmware may omit the per-entry `"nozzle_diameter"` field inside each
`"filaments"` object shown above, setting it only once at the envelope level (as in the
example). Parsers must fall back to the envelope's `"nozzle_diameter"` when the per-entry
field is absent, rather than treating a filament entry without it as malformed.

Four further per-entry fields are optional and absent from the example above:

| Field | Type | Default | Meaning |
| --- | --- | --- | --- |
| `ams_id` | int | `0` | Links the profile to an AMS unit. |
| `nozzle_pos` | int | `-1` (BambuStudio `DevCalib.cpp`) | Position of the nozzle the profile belongs to; negative means none. `16 +` the rack position for a nozzle in a rack (bambuddy `kprofile_nozzle_fields`, H3C). |
| `nozzle_sn` | string | none | Serial number of that nozzle. Write the pair back unchanged when saving, selecting or deleting the profile, or the profile loses its nozzle. |
| `tray_id` | int | `0` (BambuStudio `PACalibResult`, `libslic3r/Calib.hpp`) | Links the profile to an AMS tray slot. **At least X1C firmware spuriously reports `result: "fail"` for an `extrusion_cali` write using `tray_id: -1` even though the write still applies** — do not treat that ack's `result` as authoritative for a `tray_id: -1` write without cross-checking that the profile actually landed. bambuddy measured the same on an X1C (`reason: "invalid tray_id"`) and found that sending `tray_id: 0` instead turns the ack into `success`, so it now always sends `0` for a profile not tied to a tray (`bambu_mqtt.py` `set_kprofile`, issue #2718). |

*(Verification source: this crate's `KProfileEntry` doc comments in `src/diagnostics/kprofile.rs`; the `tray_id: -1` ack behaviour is a live-probe observation against an X1C, independently reproduced by bambuddy.)*

#### Create or Edit a Calibration Profile
To save or overwrite a specific K-value profile slot, publish an `"extrusion_cali_set"` command containing a nested `"filaments"` array:

```json
{
  "print": {
    "command": "extrusion_cali_set",
    "nozzle_diameter": "0.4",
    "filaments": [
      {
        "tray_id": 0,
        "ams_id": 0,
        "slot_id": 0,
        "filament_id": "GFA01",
        "nozzle_diameter": "0.4",
        "nozzle_id": "HS00-0.4",
        "extruder_id": 0,
        "name": "My Custom PLA Matte",
        "k_value": "0.022000",
        "n_coef": "0.0",
        "setting_id": "GFSA00"
      }
    ],
    "sequence_id": "50002"
  }
}
```

This is the shape BambuStudio's `MachineObject::command_set_pa_calibration` (`DeviceManager.cpp`) builds when a profile is saved:

*   `nozzle_diameter` is set at the `print` level as well as per entry.
*   `cali_idx` is written **only when it is `>= 0`**. Leaving it out creates a new profile in the next free slot; sending an index that is not already in the table is rejected with `reason: "no matched cali_idx or filament_id"`, so an index cannot be chosen for a new profile. *(open-bamboo-networking `research/12.08-pa-calibration.md`, X2D; single source for the rejection.)*
*   `tray_id`, `ams_id`, `slot_id`, `setting_id`, `filament_id`, `name`, `k_value` and `n_coef` are always written. `n_coef` is `"0.0"` for a manual save and the measured value after auto-calibration.
*   `nozzle_pos` and `nozzle_sn` are added to an entry only when its position is `>= 0`, and then always both: with no serial known, `nozzle_sn` is `""`.
*   On an X2D, a frame that left out `tray_id`, `ams_id`, `slot_id` and `setting_id` stored `nozzle_pos` `0` on both extruders, while Studio's full frame stored `nozzle_pos` equal to `extruder_id`. *(open-bamboo-networking, firmware `02.08.04.57`, 2026-10-25; single source.)*
*   Failure `reason` strings seen: `"no matched cali_idx or filament_id"` on `extrusion_cali_set`, and `"Not find"` on `extrusion_cali_get` for a filament with nothing stored (open-bamboo-networking). A P1S (`01.10.00.00`) with no profiles stored answers `extrusion_cali_get` with `result: "fail"`, an empty `reason` and no `err_code`.

##### Dual-Nozzle Multi-Profile Calibration
On IDEX platforms (such as the `H2D`), the `"filaments"` array inside `"extrusion_cali_set"` may carry multiple structured objects to commit calibration constants for both primary (Right - `extruder_id: 0`) and secondary (Left - `extruder_id: 1`) carriages in a single MQTTS write transaction.

##### Calibration Setting ID Boundary Rule
**Corrected 2026-11-19.** This section used to say `setting_id` must be `"PF"` followed by exactly 17 digits, and that alphanumeric ids such as `"PFUS…"` were reserved for slicer presets and would fail or corrupt the table. Upstream contradicts that:

*   BambuStudio fills `setting_id` from the **filament preset's own `setting_id`** (`CalibrationWizard.cpp` `cache_preset_info` / `PressureAdvanceWizard::on_cali_start`: `filament_preset->setting_id`). That is a system preset id such as `"GFSA00"` or a user preset id such as `"PFUS…"` — the same vocabulary as `tray_info_idx`.
*   open-bamboo-networking captured a live Studio `extrusion_cali_set` frame on X2D firmware `02.08.04.57` carrying `"setting_id": "PFUS…"`, and documents other frames with `"GFSA00"` and `"GFL99"`.

No source for the 17-digit rule has been found. Treat `setting_id` as the filament preset id, the same string `ams_filament_setting` sends. BambuStudio sends no `setting_id` on `extrusion_cali_del` (see below).

#### Delete a Calibration Profile
The delete fields sit **flat in `print`** — there is no `filaments` array, unlike `extrusion_cali_set`. Every upstream client agrees on this: BambuStudio `MachineObject::command_delete_pa_calibration` (`DeviceManager.cpp`), bambuddy `delete_kprofile` (`bambu_mqtt.py`) and OrcaSlicer (`DeviceManager.cpp`). An earlier version of this section nested the fields in `filaments[]` and gave the IDEX form no field naming the profile (no `cali_idx`, no `filament_id`); both were wrong (#313). Not yet verified against a wire capture.

The profile is identified by `cali_idx` + `filament_id` (plus `extruder_id`/`nozzle_id`/`nozzle_diameter`) on every model. BambuStudio sends no `setting_id`; bambuddy adds it on single-nozzle printers.

When the profile belongs to a specific rack nozzle (H2C, H3C, P3C), `nozzle_pos` and `nozzle_sn` go beside these fields, in either schema. BambuStudio adds them whenever the position is `>= 0` (`command_delete_pa_calibration`), as it does at the top level of `extrusion_cali_sel` (`commnad_select_pa_calibration`); bambuddy sends them on set and delete on the H3C (`kprofile_nozzle_fields`, #3828).

##### Schema A: Standard Single-Nozzle Deletion (X1, P1, A1, P2S, H2S)

```json
{
  "print": {
    "command": "extrusion_cali_del",
    "extruder_id": 0,
    "nozzle_id": "HS00-0.4",
    "filament_id": "GFA01",
    "cali_idx": 4,
    "nozzle_diameter": "0.4",
    "setting_id": "GFSA00",
    "sequence_id": "50003"
  }
}
```

##### Schema B: Dual-Nozzle IDEX Deletion (H2D, X2D, H2C)
The same flat shape without `setting_id`, with `extruder_id` naming the carriage.

```json
{
  "print": {
    "command": "extrusion_cali_del",
    "extruder_id": 1,
    "nozzle_id": "HS00-0.4",
    "filament_id": "GFA01",
    "cali_idx": 4,
    "nozzle_diameter": "0.4",
    "sequence_id": "50004"
  }
}
```

---

### 7.3 Mechanical & Firmware Quirks

#### K-Profile Request Priming
The firmware's command processor ignores the initial `"extrusion_cali_get"` command received immediately after MQTTS connection establishment. Retrieving the profile database requires sending a dummy `"extrusion_cali_get"` payload first as a priming command.

With Developer Mode off the query is refused as unsigned (`err_code` `84033543`). bambino sends it, primed the same way, when it connects to a P1 or A1, to find out whether Developer Mode is on (`03_mqtt_telemetry.md`, "Unsigned Commands with Developer Mode Off").
