# Chapter 5: Physical Material Expansion (AMS, AMS-HT & Spools)

---

### 5.1 Bus Telemetry & Bitmask Parsing [REF-AMS-DECODE]

The physical printer monitors modular material expansion units connected to its hardware expansion bus. Telemetry updates are broadcast within the `"print"` root envelope under the `"ams"` and `"ams_status"` keys.

#### Per-Model AMS Pool Composition (BUG-122)
The wire-decode boundary constants (`AMS_MAX_STANDARD_ID`, `AMS_HT_ID_MIN`/`AMS_HT_ID_MAX`) are protocol-wide, not model-dependent — every model uses the same bit addressing. What *is* model-dependent is how many units of each type a given machine physically supports, confirmed against `MODEL_MATRIX.csv`'s "AMS Unit Limits" row (user-supplied official Bambu documentation):

*   **Shared pool** (X1, X1C, X1E, P1P, P1S, A1, A1 Mini, A2L, H3C, P3C): standard AMS and AMS-HT units draw from one combined pool of up to 4 units total.
    *   **A2L**: one AMS Lite attaches *in addition* to the full pool (5 units). It reports its own unit id (16), so it is counted separately.
    *   **A1, A1 Mini**: one AMS Lite attaches *instead of* the pool, never combined with it. It uses the standard ids `0..=3`, so an `ams_mapping2` cannot say which unit is the Lite; only the unit type in telemetry (`AmsUnitModel`) can.
    *   **H3C, P3C**: the 4 units all feed PrintTool 1. The built-in AMS 3H (unit 32) or AMS 3P (unit 33) is outside the pool. *(Bambu Lab wiki, H3C and P3C "Connecting Multiple AMS Guide", updated 2026-12-22.)*
*   **Independent pools** (H2C, H2D, H2D Pro, H2S, X2D): up to 4 standard AMS units *and* up to 8 AMS-HT units simultaneously, capped separately.
*   **Independent pools, narrower HT cap** (P2S): up to 4 standard AMS units *and* up to 4 AMS-HT units simultaneously (8 units / 20 slots total).

`ModelQuirks::ams_pool_composition()` exposes this per model as `AmsPoolComposition` (the AMS Lite rule is its `AmsLiteSlot`: `None`, `Additive`, `Exclusive`), and `AmsPoolComposition::max_units()` gives the total to size a per-unit UI to, not counting an H3C's or P3C's built-in unit. `ams::is_ams_pool_composition_valid()` checks a constructed `ams_mapping2` against it, rejecting configs no real hardware combination could serve (e.g. 4 standard + 8 AMS-HT units on a P2S, which only has independent pools of 4 and 4, or an id-16 AMS Lite entry on any model but the A2L). The A1's exclusivity cannot be checked from a mapping, for the reason above.

#### Spool Presence Masking
The physical presence of loaded spools across standard expansion units is tracked via a hexadecimal bitmask string:
*   `tray_exist_bits`: A hexadecimal string representing which physical slots contain a spool.

##### Bitmask Evaluation Formulas
To determine if a physical spool is present in a specific standard slot, parse the hexadecimal string `tray_exist_bits` to an integer and evaluate the bitwise representation using standard shift logic. 

Standard physical AMS units (IDs `0` to `3`) each manage 4 physical slots. The global tray bit index is calculated as follows:

```text
shift_standard = (ams_id * 4) + tray_id
```

With the shift index determined, the existence of the physical spool in the slot is verified:

```text
slot_exists = (tray_exist_bits >> shift_standard) & 1
```

*   **AMS-HT Units (IDs 128-135)**: These single-slot, high-temperature dry-chamber units reside on a separate bus address but still occupy a dedicated range in `tray_exist_bits`, immediately following the standard units': `shift_ht = 16 + (ams_id - 128) + slot_id` (BUG-114; confirmed against BambuStudio's `DevAms::GetTrayId` N3S branch, `DevFilaSystem.cpp`). Note the standard-unit ID cap above is `0` to `3` (BUG-125), not `0` to `7` — the base offset `16` for AMS-HT only holds if standard units never reach bits 16+.

*   **AMS 3H (unit type `6`, H3C) and AMS 3P (unit type `7`, P3C)**: these rack units sit after the AMS Lite range. BambuStudio's `DevAmsTray::get_tray_flag_bit` and `DevAms::GetTrayId` (`DevFilaSystem.cpp`) give `shift = 28 + slot_id` for an AMS 3H (`ZMULTI_A`) and `37 + slot_id` for an AMS 3P (`ZMULTI_B`). bambuddy's `utils/tray_ids.py` (`RACK_TRAY_BASE`) agrees. An H3C capture in ha-bambulab (`mock_data/MOCK-H3C.json`) shows slots 0 and 1 loaded as `tray_exist_bits` `"30000000"` (bits 28 and 29, `28 + slot`).

**Unit presence (`ams_exist_bits`) uses a different layout.** BambuStudio's `DevAms::IsExist` reads `ams_exist_bits` bit `ams_id` for a standard AMS, AMS Lite or AMS 2 Pro, `4 + (ams_id - 128)` for an AMS-HT, `12` for an AMS Lite on an A2L, `13` for an AMS 3H and `14` for an AMS 3P. bambuddy measured the standard and AMS-HT bits: an X1C with unit 1 read `"2"`, and `"0"` with the unit unplugged; an H2C with units 0–2 and AMS-HT 128 read `"17"`.

**`tray_reading_bits` shares this layout.** The active-RFID-read bitmask uses the same bit positions: `ams_id*4 + slot` for AMS / AMS Lite / AMS 2 Pro, `16 + (ams_id - 128) + slot` for AMS-HT, and `24 + slot` for an AMS Lite on an A2L (next section). *(Verification source: BambuStudio `DevAmsTray::is_reading` via `sGetAmsFlagBit`, `DeviceCore/DevFilaSystem.cpp`.)*

##### Unit ID of an AMS Lite Attached to an A2L

**"AMS Lite" is the unit; "A2L" is the printer.** The pairing is what matters here, because the same physical AMS Lite reports a different id depending on which printer it is plugged into. On an A1 / A1 mini it is the machine's *only* possible AMS (see the pool table above) and takes id `0`. An A2L can run it alongside up to four shared-pool units already occupying ids `0`-`3`, so there it reports physical unit **id 16**, outside every other range (standard `0`-`3`, AMS-HT `128`-`135`, external `254`/`255`).

BambuStudio encodes this pairing as a distinct *unit type* rather than a distinct id: `AMS_LITE_MIXED = 5`, commented "AMS-Lite for N9" (`DeviceCore/DevDefs.h`), N9 being the A2L's dev token, read from the unit's own `info` type nibble. Its tray-id branches for that type ignore `ams_id` entirely, so it never reads the 16 at all.

The firmware is internally inconsistent about this unit, so no single id works everywhere:

| Field | What the A2L uses |
|---|---|
| `tray_exist_bits` | bit base **24** — the position for id 6 (`6*4`), *not* id 16 (which would be bit 64) |
| `tray_now` | a **local** slot `0`-`3`, not a global id |
| `ams_mapping2`, per-unit commands | the **physical** id `16` |
| flat `ams_mapping` | the **local** slot `0`-`3` — not a global channel value at all |

Note the last row: the flat `ams_mapping` array is *not* uniformly "global channel ids". AMS-HT puts its unit id there (`128`-`135`), a regular AMS puts `ams_id*4 + slot`, and the AMS Lite puts a bare local slot. The encoding is per-unit-type.

The resolution is to normalize `16 -> 6` at the telemetry ingest boundary, so global tray ids land at `24`-`27` (colliding with nothing: regular `0`-`15`, AMS-HT `16`-`23` in the bitmask, external `254`/`255`), and to translate back to the physical form only on the outbound wire.

**Verification source:** bambuddy's `a2l_lite_wire_ids()` / `normalize_am_unit_id()` (`bambu_mqtt.py`) marks both of its wire encodings CONFIRMED against the firmware's own mapping — a captured flat `[1]` paired with `ams_mapping2 {"ams_id": 16, "slot_id": 1}`. BambuStudio corroborates the bit-base-24 half independently: `AMS_LITE_MIXED_TRAY_INDEX_OFFSET` is `24` (`DeviceCore/DevDefs.h`), applied as `24 + slot_id` in `DevAms::GetTrayId` (`DevFilaSystem.cpp`), `DevMappingUtil::ams_filament_mapping`, and `DevMapping.cpp`.

**Not confirmed:** the *global* tray value some commands want (load `target`, `extrusion_cali` `tray_id`). bambuddy extrapolates it as `16*4 + slot` = `64`-`67` and flags it as its single unverified encoding. bambino does not implement that path; a BambuStudio-to-A2L capture of a load or calibration command would settle it.

##### `tray_exist_bits` Is Applied Unconditionally
`tray_exist_bits = 0` means every slot is empty, whatever `power_on_flag` says. `power_on_flag` and `insert_flag` are the AMS "read RFID on startup" and "read RFID on insert" options (`DevFilaSystemParser::ParseV1_0`, `DeviceCore/DevFilaSystem.cpp`: `SetDetectOnPowerupEnabled` / `SetDetectOnInsertEnabled`; `print.cfg` bits 1 and 0 carry the same options, `MachineObject::parse_new_info`), not a power state. `evaluate_spool_presence` takes no `power_on_flag`.

bambuddy's #765 heuristic (ignore a zero mask while `power_on_flag` is `false`, to avoid a spurious "spool removed" cascade at shutdown) is deliberately not followed. BambuStudio applies `tray_exist_bits` unconditionally and reads `power_on_flag` only as a user option, and bambuddy's own #1365 note shows `power_on_flag` `false` on a normal idle X1C, so the heuristic would suppress genuine all-empty reports. An earlier version of this section described the heuristic as a firmware shutdown behaviour; that was not verified against BambuStudio.

##### Filament Backup Groups (`filam_bak`)

Each entry of `device.extruder.info[].filam_bak` is an independent **backup-group bitmask**, not a slot index. A set bit names a member tray in the same global-tray layout as `tray_exist_bits`: bits `0`-`15` are standard AMS trays (`ams_id*4 + slot`), bits `16`-`23` are AMS-HT units `128`-`135`, and bits `24`-`27` are the slots of an AMS Lite on an A2L. The backup candidates for a slot are the *other* members of whichever group contains it. *(Verification source: BambuStudio `DevExtder::GetBackupStatus` and `DevExtderSystem::GetBackupAmsSlotInGroup`, `DeviceCore/DevExtruderSystem.cpp`.)*

#### Over-the-Wire Slot State Mappings
The physical printer's AMS controller represents spool presence and active routing status using native integer codes in the `"state"` parameter of each tray object.

| Native Integer Code | Protocol State Meaning | Physical Hardware Condition |
| :--- | :--- | :--- |
| **`11`** | Loaded / Active | Spool detected; filament has successfully fed past the hub multiplexer and is routed to the Active Toolhead. |
| **`10`** | Spool Present | Spool detected in the tray and loaded into the local feeder drive, but filament is currently retracted (unloaded from toolhead). |
| **`9`** / **`0`** | Empty Slot | No spool is detected in the tray, or the slot configuration has been cleared. **Does not hold for AMS-HT** — see the AMS-HT exception below. |
| *(Key Absent)* | Empty Slot | **Firmware Exception**: On some firmwares (e.g., P1S, A1 Mini), physically removing a spool omits the `"state"` key entirely (yielding `{id: N}`). Absent state parameters default to `9`. |

##### Symmetrical Absent-Key Empty Slot Signalling (P1S & A1 Mini)
On the P1 and A1 hardware series, when a physical AMS slot is completely empty, the printer emits an extremely truncated JSON object for that tray (e.g., only `{"id": N}`). All other keys (such as `state`, `tray_type`, etc.) are completely omitted. Evaluators must interpret the absence of these descriptive keys as a physical empty-slot indicator, defaulting the tray's state to `9` (Empty).

##### Incremental Telemetry Update Slot Cleansing Rules
When the bitwise presence check indicates a spool has been removed (or when the `"state"` transitions to a non-loaded code like `9`), all stale material telemetry fields (including `tray_type`, `tray_color`, `tray_info_idx`, `tag_uid`, `tray_uuid`, and `remain`) must be explicitly cleared or nullified by the parser. This is required because the printer's incremental telemetry updates often omit configuration keys for inactive slots, causing stale material attributes to persist indefinitely in standard parsers.

**Units are removed, not just slots.** When a push carries the `ams.ams` key, BambuStudio's `DevFilaSystemParser::ParseV1_0` (`DevFilaSystem.cpp`) erases every cached unit that the list does not contain, so an empty `ams.ams` list removes all of them. A push without the `ams.ams` key leaves the cached units alone. Treating "key absent" and "empty list" alike therefore keeps an unplugged AMS cached forever: bambuddy found an unplugged unit staying on its printer card until restart (commit `ad62d1063`). bambuddy fixed it with a narrower rule: drop a unit only when `ams_exist_bits` says it is gone (see the presence layout above).

Additionally, some models (such as `H2D`) only emit `{id, state}` in incremental updates when a slot is not fully loaded. A transition to state `9` (empty) or `10` (present but retracted), or receiving an empty string for `tray_type`, must be treated as an explicit clearing signal. Without this active sanitization, stale material parameters from previously loaded spools will persist in the state representation.

##### Absent `state` Field
The table above assumes `state` is always present. It is not: some firmware sends a complete tray payload (`tray_info_idx`, `tray_type`, `tray_color`, `remain`) with **no `state` key at all**. An omitted field is not a report of emptiness, and treating it as absent-equivalent scrubs a loaded spool's material data.

When `state` was never reported for a tray, fall back to the filament metadata: a non-empty `tray_info_idx`, or a `tray_type` that is neither empty nor `"Empty"`, means a spool is loaded. This is distinct from the AMS-HT exception below — it is not model-scoped, and it triggers on the field being *absent* rather than on a particular code.

**Verification source:** pybambu tracks a `_state_reported` flag and resolves through `_has_filament_metadata` when `state` was never reported (`models.py`, ha-bambulab PR #2105), using exactly the `tray_info_idx` / `tray_type` test above. `src/ams/parser.rs::clean_stale_tray_data` implements the same gate.

##### AMS-HT State Exception (IDs 128-135)
An AMS-HT is a single-tray high-temperature dry box, not a 4-slot multiplexer: it does not feed filament into a shared buffer, so it has no distinct "loaded past the hub" condition to report as `11`. On a partial power-on frame it reports its **loaded** tray as `state: 9` — the opposite of the standard-AMS meaning tabulated above. Applying the generic `state ∈ {9, 10} → empty` rule to an HT unit therefore wipes a physically present spool on every power-on.

Parsers must not treat state `9` or state `10` alone as a clearing signal when `128 <= ams_id <= 135`. A genuine HT spool removal still clears via the explicit empty-`tray_type` signal and via `tray_exist_bits`, so nothing is lost by the carve-out. State `0` (power-off) is **not** carved out: it is a shutdown artifact covered by the `power_on_flag` rule above, and no HT unit has been observed reporting `0` while loaded — so code `0` is deliberately handled differently from `9` and `10` here despite all three being grouped in the table.

**Verification source:** Bambuddy `bambu_mqtt.py`'s incremental-merge handler skips the state heuristic for `ams_id >= 128`, citing their issue #2594 — a live H2D Pro observation where an HT spool was wiped on every power-on. This independently corroborates the evidence behind bambino issue #27 (commit `d840b04`), which introduced `clean_stale_tray_data`'s `is_ht` gate without recording the exception here. Bambuddy's carve-out is broader than bambino's original (they skip the heuristic for *any* non-`11` state on HT, treating the HT state field as firmware-variant and unreliable); bambino issue #181 extended the `9` carve-out to `10` on that same evidence, since both states are "spool-present" readings that must not wipe a live HT spool.

**Verification source (BUG-012):** confirmed against two independent reverse-engineering projects, not just this doc's original wording. `pybambu`'s `AMSTrayStateFlags` bitmask model disagreed (treated state 9 as "present but unknown"), but `Bambuddy`'s `bambu_mqtt.py` (`apply_tray_exist_bits`, incremental-merge handler citing issue #784) and `main.py`'s `on_ams_change` (`loaded = cur_state == 11 or (cur_state not in (9, 10) and cur_type.strip())`, citing issue #1322, cross-tested against H2D/A1 Mini/P1S firmware) both treat `state ∈ {9, 10}` as the firmware's explicit "not loaded" signals — matching this doc, not pybambu. `src/ams/parser.rs::clean_stale_tray_data` now clears on both.

#### Multi-AMS Local Index Resolution (`tray_now`)
When multiple standard AMS units or virtual slots are connected, the printer's status stream may report only the local slot ID (0-3) in `tray_now` rather than a global ID.

*   **IDEX / Dual-Nozzle Printers (H2D series)**: Reports only slot numbers `0-3` representing the active tray position on the active extruder's linked AMS. **Preferred resolution (BUG-124)**: decode `device.extruder.info[active].snow` directly — low 8 bits = slot_id, next 8 bits = ams_id (see `ExtruderInfo::current_ams_slot()`) — confirmed as BambuStudio's own preferred method (`ExtderSystemParser::ParseV2_0`), no extruder-map inversion needed. The `active_extruder` + `ams_extruder_map` inversion described below is a fallback only; `ams_extruder_map`'s own construction from wire data is unconfirmed in this crate.
*   **Single-Nozzle Printers (P2S series)**: Multi-AMS configurations on single-nozzle printers may also report local slot indices in `tray_now`. State trackers must evaluate the MQTT `mapping` array field (below) to match the local slot position to the active physical AMS unit.

**The telemetry `print.mapping` array** is the running print's per-filament tray mapping, not an AMS-to-extruder map. Each entry is `ams_id * 256 + slot_id` (`(v >> 8) & 0xFF` = ams_id, `v & 0xFF` = slot_id), and `65535` (`0xFFFF`) means unmapped. It is task-level state: an idle H2 keeps reporting the previous print's mapping, so trust it only while a print runs. *(Verification source: BambuStudio `DeviceManager.cpp` decodes it and `:4498-4505` labels it "per-filament-index AMS slot mapping (task-level state)"; bambuddy `_resolve_local_slot_from_mapping`, issue #3242.)*

**`snow` lags `tray_now` by about a second on every filament change.** On a dual-nozzle printer with several AMS units on one extruder, `tray_now` (a bare local slot) arrives about one second before the extruder's `snow` names the new tray. A tracker that fills that gap with the bare slot points at AMS 0 for that second. Resolve through `mapping` while printing, or keep the previous tray until `snow` arrives. *(Verification source: bambuddy issue #3242 — 2,416 occurrences across H2C, H2D and H2D Pro support bundles.)* bambino's `printing_tray_global_id` reads `snow` only and never falls back to the bare slot, so it is not affected.

**H2S and A2L firmware report the idle AMS slot while the external spool feeds.** `tray_now` then reads that slot (usually `0`) where an X1C, P1S or A1 reports `254`. bambuddy overrides it to `254` when the running print maps only to the external spool. *(Verification source: bambuddy `_external_feed_tray` and `apply_external_feed`, `bambu_mqtt.py`, issues #1822 and #3832. Single-source.)* `printing_tray_global_id` doesn't read `tray_now`, so it is not affected.

#### AMS Unit Info Bitmask (`info` Field)
Each AMS unit object in the `print.ams.ams[]` array may include an `"info"` field — a hex-encoded bitmask string (e.g. `"11002103"`). Parse via `AmsUnit::parse_info()` (bambino's shared fixed-width hex reader, which also tolerates surrounding whitespace and a `0x`/`0X` prefix). The bit layout encodes unit metadata and IDEX routing:

| Bit Range | Mask | Field | Values |
| :--- | :--- | :--- | :--- |
| **0–3** | `0xF` | AMS unit type | Which accessory is attached — see the table below. `3` = AMS 2 Pro, **not** AMS Lite (`2`) |
| **4–7** | `0xF0` | Dry status | `0` off, `1` checking, `2` drying, `3` cooling, `4` stopping, `5` error, `6` heater out of control, `7` production test (BambuStudio `DevAms::DryStatus`, `DevFilaSystem.h`) |
| **8–11** | `0xF00` | Extruder assignment | `0` = right/main, `1` = left/deputy, `0xE` = uninitialized |
| **22–23** | `0xC00000` | Dry sub-status | `0` off, `1` heating, `2` dehumidifying (`DevAms::DrySubStatus`, `DevFilaSystem.h`) |
| **18–19** | `0xC0000` | Dry fan 1 status | `0` off, `1` on (`DevAms::DryFanStatus`, `DevFilaSystem.h`) (BUG-120; confirmed against BambuStudio's `DevFilaSystem.cpp` and independently by `bambu-printer-manager`'s `bambutools.py`) |
| **20–21** | `0x300000` | Dry fan 2 status | Same values as fan 1 (BUG-120; `DevFilaSystem.cpp`, `bambutools.py`) |
| **24–27** | `0xF000000` | `bind_switch_in` | Filament Track Switch inlet this unit feeds. `0` = inlet In-B, `1` = inlet In-A, any other value = not bound |
| **30–31** | `0xC0000000` | Remain-estimate version | Which filament-remaining estimation algorithm the unit reports (`DevAms::RemainEstimateVersion`; `0` = Legacy) |
| **32** | `1 << 32` | Supports filament-tab auto read RFID | BambuStudio `DevAms::SupportsFilamentTabAutoReadRfid`, read in `DevFilaSystem.cpp` as `get_flag_bits(info, 32)`. Single-source. Decoded as `AmsUnit::supports_filament_tab_auto_read_rfid`; the `info` string is wider than 32 bits, so it is read as a `u64` |
| **33** | `1 << 33` | Supports reading an external spool's RFID | `DevAms::m_support_read_ext_rfid`, same function. Single-source. Decoded as `AmsUnit::supports_external_rfid_read` |

##### Unit-Type Nibble (bits 0–3)

Bits 0–3 identify which physical accessory is plugged in. BambuStudio casts the nibble straight to its `DevAmsType` enum (`DevFilaSystem.cpp`, `type_id = (DevAmsType)DevUtil::get_flag_bits(info, 0, 4)`), enumerated at `DevDefs.h`:

| Value | Unit | Slots | Dries |
| :--- | :--- | :--- | :--- |
| `0` | External spool / dummy | n/a | no |
| `1` | Original 4-slot AMS | 4 | **no** |
| `2` | AMS Lite (A1 series) | 4 | no |
| `3` | AMS 2 Pro (BambuStudio `N3F`) | 4 | **yes**, 45–65 °C |
| `4` | AMS-HT (BambuStudio `N3S`) | 1 | **yes**, 45–85 °C |
| `5` | AMS Lite for N9 (`AMS_LITE_MIXED`) | varies | no |
| `6` | AMS 3H (`ZMULTI_A`, H3C) | 9 | **per zone**, see below |
| `7` | AMS 3P (`ZMULTI_B`, P3C) | 7 | **no**, see below |

**AMS 3H.** The H3C's AMS 3H reports as unit `id "32"` with nine trays `0`–`8`, module name `n10a` in `get_version` (with no `/<id>` suffix), and a `zone_info[]` array. *(Verification source: ha-bambulab's H3C capture `MOCK-H3C.json`; bambuddy `tray_ids.py` `AMS3H_UNIT_ID = 32`, tested on an H3C; BambuStudio `resources/printers/N10.json` `"hotend_ams_type_string": "n10a"`.)*

**AMS 3P.** Unit type `7` is the P3C's rack unit, reported as unit `id "33"` with seven trays `0`–`6`. BambuStudio's type for it is `ZMULTI_B` and its display name is "AMS-3P" (`DevFilaSystem.cpp` `s_ams_display_formats`); it ties it to the P3C (model `N11`): `DevNozzleRack.h` `RackType_B` is `ZMULTI_B`, and `N11.json` uses the rack-B images. Global tray ids, `tray_exist_bits` bits and flat `ams_mapping` channels are all `37 + slot` (`37`–`43`); `ams_mapping2` carries `{ams_id: 33, slot_id: k}` with the local slot. Its `ams_exist_bits` bit is `14`. The module name in `get_version` is `n11a` (BambuStudio `N11.json` `hotend_ams_type_string`; bambuddy `RACK_AMS_MODULE_NAMES` and ha-bambulab `RACK_AMS_MODULES` agree; no version capture exists). It has no feeder motor: `devAmsTypeUtil::CanAutoFeed` (`DevDefs.h`) is false for it, and `DevMappingUtil::QuerySlotFeedBlock` (`DevMapping.cpp`) reports `NeedManualFeed`, so its filament reaches the hotend only when fed by hand. It reports one `zone_info[]` entry holding all seven slots (`zone_slots` `[0..=6]`), so the unit itself cannot dry: a zone dries only with exactly two slots, and the P3C's separate `ht` module does the drying (below). *(Verification source: bambuddy `backend/tests/unit/test_p3c_ams3p.py` `FRAME`, a P3C support-package capture at firmware 01.01.00.00 with unit type `7`, `info` `"140001007"`, `dry_sf_reason` `[8]`; BambuStudio `DevAms::GetTrayId`, `DevAmsTray::get_tray_flag_bit`, `DevFilaSystem::GetTrayIndexMap`, `_parse_tray_info` in `DeviceCore/DevMapping.cpp` (`37 + slot_id` for `ZMULTI_B`), and `MachineObject::command_multi_slot_ams_change_filament`, which encodes `0x21` (33) as a rack unit.)*

**Zones.** Each `zone_info[]` entry carries `zone_id`, `zone_slots` (integers or numeric strings; BambuStudio accepts both), its own `humidity`, `humidity_raw` and `temp`, plus `dry_setting`, `dry_time`, `dry_sf_reason`, `zone_dry_info` and `info`. In the H3C capture, zone `0` holds slots `[5, 7]` and zone `1` the other seven, and `ams_exist_bits` reads `"2000"` (bit 13). BambuStudio treats a zone as able to dry only when it has **exactly two** `zone_slots` (`DevAmsZone::SupportDrying`, `DevFilaSystem.h`), and a type `6`/`7` unit dries only if at least one zone can (`DevAms::SupportDrying`). Bambu Lab's H3C spec sheet agrees: the AMS 3H has a drying capacity of 2 spools, up to 85 °C. AMS 3H humidity is a percentage, as on the AMS 2 Pro and AMS-HT (`SupportHumidityPercent`).

**This is the only field that answers "can this unit dry?" — `ams_id` cannot.** Addresses `0..=3` are shared by the original AMS, the AMS Lite and the AMS 2 Pro, and only the last has a heater. A drying command addressed by range rather than unit type reaches heaterless hardware, which acks nothing and leaves `dry_status` at `0`; BambuStudio gates on the type (`Widgets/AMSItem.hpp`, `support_drying() { return ams_type == N3S || ams_type == N3F; }`) and so does bambuddy, by module-name prefix (`print_scheduler.py`, `if module_type not in ("n3f", "n3s"): skip`). Exposed here as `AmsUnitModel` (`src/types/telemetry/ams.rs`) with `supports_drying()` and `dry_temp_range()`.

Note that "standard" elsewhere in this chapter — the "Shared pool" bullet in §5.1 above especially — is **pool accounting only** and carries no capability implication. The original AMS and the AMS 2 Pro are both 4-slot units counting against the same pool while differing on whether they have a heater at all.

##### Per-Unit Humidity (`humidity` and `humidity_raw`)

Each unit object in `print.ams.ams[]` carries up to two humidity readings, parsed by BambuStudio at `DevFilaSystem.cpp`:

*   **`humidity`** — a coarse level `1..=5`, present on every AMS including the original. **`1` is the wettest and `5` the driest** — the direction is inverted relative to what "higher is worse" intuition suggests, and a consumer that reads it as percentage-like gets the meaning backwards. BambuStudio's own level-to-icon mapping proves the direction (`AMSDryControl.cpp`: `humidity_percent <= 20` maps to level `5`, `> 80` to level `1`), and `DevFilaSystem.h` defaults `m_humidity_level = 5` for a unit with no reading. ha-bambulab inverts it for display (`models.py`, `6 - humidity_index`) with a comment saying the same.
*   **`humidity_raw`** — integer percent, stored separately as BambuStudio's `m_humidity_percent`. Present on the units that also report chamber `temp`, and additionally firmware-gated per printer: ha-bambulab's `Features.AMS_HUMIDITY` requires A1 ≥ 01.06.10.33, P1 ≥ 01.07.50.18, X1 ≥ 01.08.50.18, and reports X1E as unsupported (`pybambu/models.py`).

##### `bind_switch_in` is four bits, not two (BUG-136)
This field was previously documented here and in two places in `src/` as occupying bits **24–25**. That was wrong: BambuStudio reads `DevUtil::get_flag_bits(info, 24, 4)`, whose implementation is `(value >> start) & ((1 << count) - 1)` — four bits at offset 24, i.e. bits 24–27, mask `0xF000000`.

The value semantics confirm the width independently. Upstream distinguishes `0` (In-B) from `1` (In-A) and treats every other value as "not bound", so a 2-bit read would alias values 4–15 down into 0–3 and silently misreport a binding as a valid inlet.

The field is only meaningful when the extruder-assignment field (bits 8–11) reads `0xE` *and* a Filament Track Switch is installed — that combination is what "not wired to a fixed extruder, routed through the switch instead" looks like on the wire. With no FTS installed, `0xE` simply means uninitialized and this field carries nothing.

**Verification source:** BambuStudio `DevFilaSystem.cpp` and `DevUtil.cpp`, read directly; corroborated by bambuddy's independent parser (`c5e00558`, `7a42e0a7`), which uses the same 4-bit extraction. The adjacent dry-sub-status claim (bits 22–23) is unaffected — only the parenthetical about `bind_switch_in` was wrong.

The extruder assignment field is used on IDEX platforms to track which extruder carriage an AMS unit is physically wired to. A value of `0xE` indicates the assignment has not been initialized by the firmware.

#### Virtual / External Spool Telemetry (`vt_tray` and `vir_slot`)
External spool holders (filament loaded directly into the extruder without an AMS unit) report their state via two distinct telemetry paths depending on the platform architecture:
*   **Single-Nozzle Platforms (P1S, A1, X1C, H2S, etc.)**: The `print.vt_tray` field contains a single object with the same schema as an AMS tray (`tray_type`, `tray_color`, `tray_info_idx`, `tag_uid`, `tray_uuid`, `remain`, temperature limits, calibration indices, etc.). The virtual tray ID is typically `"254"`.
*   **Dual-Nozzle IDEX Platforms (H2D, H2D Pro, X2D)**: The `print.vir_slot` field contains an array of objects (one per extruder), each using the same schema. Index `0` corresponds to the right/primary external spool, index `1` to the left/deputy external spool.

    **"Main" and "deputy" in bambino are BambuStudio's code names, not the printer's labels.** Extruder `0` is `MAIN_EXTRUDER_ID` and extruder `1` is `DEPUTY_EXTRUDER_ID` (`DeviceCore/DevDefs.h`). External spool `255` (`VIRTUAL_TRAY_MAIN_ID`) feeds extruder `0`, and `254` (`VIRTUAL_TRAY_DEPUTY_ID`) feeds extruder `1`: `DevMappingUtil::ams_filament_mapping` (`DeviceCore/DevMapping.cpp`) offers `255` as the right spool and `254` as the left one (`USE_RIGHT_EXT`, `USE_LEFT_EXT`). Extruder `0` is the right nozzle on both the H2D and the X2D. For the H2D, `resources/printers/O1D.json` `tool_head_display_names` names extruder `0` "Right". For the X2D, open-bamboo-networking `research/12.08-pa-calibration.md` gives the printer's stored `Right_SF_…`/`Left_SF_…` profile names, and BambuStudio's `physical_extruder_map` agrees. The X2D's own screen, though, labels extruder `0` "Auxiliary" and extruder `1` "Main" (`resources/printers/N6.json`, `tool_head_display_names`). So wherever bambino writes "right/main" or "left/deputy", the side holds on both models, but "main" is not the nozzle an X2D user knows as Main. A consumer should show the model's own name.

*   **H3C (hotend rack)**: one external input per rack hotend, `vir_slot` ids `247`–`255`. Input `v` feeds the hotend with rack address `255 - v`, which is nozzle id `16 + (255 - v)` (BambuStudio `DevAmsTray::get_nozzle_addr_id` / `get_nozzle_pos_id`, `EXT_SPOOL` branch; bambuddy `tray_ids.py`, "247-255 are only ever external inputs").

    **A spool sitting in a rack AMS slot can be reported here instead of in the AMS (H3C, P3C).** When its filament is fed through the hotend's bypass inlet, the printer reports it on that hotend's external input, RFID tag included, and the AMS slot reads empty. So on these printers an external input can carry a real `tag_uid`, and an empty rack slot may still hold a spool. *(Verification source: bambuddy `_tagged_external_units` (`main.py`, issue #3992) and the `drying_plan.py` module docstring (issue #3927). Single-source.)*

Both fields are optional — they are only present when the printer has external spool data to report.

#### Combined AMS Status Bitmask (`ams_status`)
The `print.ams_status` field is a 32-bit integer encoding the combined operational state of the AMS expansion bus:
*   **Bits 0–7 (low byte)**: AMS sub-status code.
*   **Bits 8–15**: AMS main status code. BambuStudio's `AmsStatusMain` (`DeviceCore/DevDefs.h`) names `0` idle, `1` filament change, `2` RFID identifying, `3` assist, `4` calibration, `7` cold pull, `8` switch hotend, `16` self check, `32` debug, `255` unknown.

**The main status is not idle during a print.** Every capture with `gcode_state: "RUNNING"` and this field reads `768` (main status `3`), on H2D, H2S, P2S and X2D (ha-bambulab's mocks), including an H2D printing from its external spool. Idle, finished and failed printers read `0`. Our P1S print sequence reads `258`–`262` (main status `1`) at the start and end of the print, `768` in between, and `0` just before `FINISH`.

**A print can't be sent during a filament change or a cold pull.** `gcode_state` stays `IDLE` or `FINISH` during either one, so only this field shows it. BambuStudio disables Send while the main status is `7`, and while it is `1` or a print is running (`SelectMachineDialog::update_show_status`, `SelectMachine.cpp`). bambuddy holds a queued job while it is `1`, on every model (`_is_printer_idle`, `print_scheduler.py`); its issue #4051 reports a P3C refusing a job sent during a load. `start_print` refuses on `1` and `7` when the current connection reported them, and during a print (`reference/03_mqtt_telemetry.md`, "A Job Sent During a Print").

This field provides a high-level summary of the AMS bus state (e.g. idle, feeding, retracting, error) without requiring inspection of individual unit or tray states.

#### Filament-Change Telemetry (`ams.stat`, `cfs_m`, `csl`/`cs`, tray `print_status`)
Fields of `print.ams` and of each tray that say a filament change is under way. **Single-source for their meaning (BambuStudio `DevFilaSystemParser::ParseV1_0` and `ParseAmsTrayInfo`, `DeviceCore/DevFilaSystem.cpp`; `DevAmsTray::PrintStatus` in `DevFilaSystem.h`).** ha-bambulab's `pybambu/mock_data/MOCK-H3C.json` and `MOCK-P3C.json` carry `ams.cfs` (`[2, 5, 7]`), `"cfs_m": []`, `"csl": [8192]`, `"stat": 0` and `"print_status": 0` on their trays, which confirms the key names and types at idle; bambuddy's `backend/tests/unit/test_h3c_ams3h.py` carries `"csl": [8193]`. Neither project's code reads them. No capture shows a change in progress, so the non-idle values below come from BambuStudio alone.

| Field | Wire type | Meaning |
| :--- | :--- | :--- |
| `ams.stat` | integer | AMS-wide status word, `m_ams_stat`. Bits 0-3 are the task run status (`DevAmsTaskRunStatus`: `0` normal, `1` abnormal; BambuStudio offers a filament-change retry on `1`). Other bits are not decoded there. |
| `ams.cfs` | integer array | Step codes of the current change (`DevFilamentStep`, the same codes as `AmsFilamentStep`). |
| `ams.cfs_m` | array of integer arrays | Multi-slot counterpart of `cfs`: one row of the same step codes per changing slot. Used instead of `cfs` when more than one slot is changing and a row exists for the print task's current sub-step (`GetCurrentFilamentChangeSteps`). |
| `ams.csl`, else `ams.cs` | integer array | The slots changing, each `ams_id << 8 \| slot`. BambuStudio takes `csl` when the key is present, else `cs`. It decodes an entry with the high byte as the unit and the low byte as the slot, tries the bytes swapped when that names no tray, and reads an external-spool unit (`254`/`255`) as slot `0` (`DecodeFilamentChangingSlot`). The slot at index `n` is the one for sub-step `n` (`GetCurrentChangingSlot`). `8192` is `0x2000`, unit `32` slot `0`. |
| tray `print_status` | integer | `DevAmsTray::PrintStatus`: `0` idle, `1` using, `2` refill backup. Absent on older firmware, which BambuStudio keeps distinct from idle. `DevDryer::IsInPrintUse` reads anything but idle as the tray being in use for a print. |

BambuStudio reads `cfs`, `cfs_m`, `csl` and `cs` only from a push that carries the `ams.ams` unit array, and clears them when that push omits them; it reads `stat` whenever present. It reads `cfs_m` and `csl` with a type-tolerant getter (a wrong type gives an empty list) and `print_status` only when it is an integer. bambino: `AmsStatusReport::{stat, cfs_m, csl, cs}` (`task_run_status()`, `changing_slot_codes()`, `changing_slots()`, `filament_change_steps(sub_step)`) and `AmsTray::print_status` (`AmsTrayPrintStatus`). Its merge replaces `cfs_m`, `csl` and `cs` when a push carries the unit array and keeps them otherwise; `stat` and `print_status` keep their last value across a push that omits them. The existing `cfs` is kept on absence, which differs from BambuStudio's clear.

#### Bus Module Firmware & Serial Number Query (get_version Response)
The unique hardware serial numbers and active firmware versions of expansion bus modules are not broadcast in standard telemetry heartbeats. Instead, they are queried over the command channel using the `get_version` request (`[REF-MQTT-LIFECYCLE]`).

The printer returns a structural JSON response over the report topic containing a `"module"` array nested inside an `"info"` root-level object:

```json
{
  "info": {
    "command": "get_version",
    "module": [
      {"name": "ota", "sw_ver": "01.10.00.00", "sn": "01P00A4C2009981"},
      {"name": "esp32", "sw_ver": "01.16.38.70", "sn": "01P00A4C2009981"},
      {"name": "mc", "sw_ver": "00.01.33.24", "sn": "01D000000000001"},
      {"name": "th", "sw_ver": "00.02.09.98", "sn": "01E000000000001"},
      {"name": "n3f/0", "sw_ver": "03.00.21.29", "sn": "19C0FFFFFFFFFFF"}
    ],
    "reason": "",
    "result": "success",
    "sequence_id": "10002"
  }
}
```

The system must map the `"name"` field of each module object using the following naming conventions to identify the physical expansion unit and index:
*   **`ams/<id>`**: Original AMS unit (e.g., standard CoreXY multi-material systems). The trailing number `<id>` corresponds to the physical `ams_id` (`0` to `3`).
*   **`n3f/<id>`**: AMS 2 Pro unit. The trailing number `<id>` corresponds to the physical `ams_id` (`0` to `3`).
*   **`n3s/<id>`**: AMS-HT dry-chamber unit. The trailing number `<id>` represents the physical single-slot ID, **conventionally** starting at `128` (e.g., `n3s/128`).
*   **`ams_f1/<id>`**: A fourth AMS unit type BambuStudio accepts alongside the three above. **What physical product this designates is not confirmed here** — it is referenced in upstream's AMS-settings UI in a branch alongside a "lite" firmware selection and an `f1` printer AMS type, which suggests a lite/basic variant, but that is inference from surrounding code rather than an established mapping. Treat the prefix as recognized and its product identity as open.

Note the `<id>` ranges above are conventions of each unit type, **not rules a parser should enforce.** BambuStudio's `MachineObject::get_ams_version()` splits on `/`, accepts the four types verbatim, and parses whatever integer follows — it previously special-cased a hardcoded 128+ offset for `n3s` and that offset was removed. A parser that rejects an out-of-range `<id>`, or that infers unit type from the number instead of the prefix, will disagree with upstream.

**Verification source:** BambuStudio `DeviceManager.cpp` (the four-type check) and `AMSSetting.cpp` / `UpgradePanel.cpp` for the `ams_f1` usage context, read directly. bambino needs no code change for this — `VersionModule.name` (`src/types/version.rs`) stores the raw string with no prefix dispatch, so an `ams_f1/0` module already deserializes; it simply is not recognizable as an AMS unit by anything reading the list.

---

### 5.2 Spool Presets, Colors & RFID Serialization [REF-AMS-SP_CFG]

For spools equipped with proprietary Bambu Lab RFID tags, the printer automatically scans and populates material characteristics. Generic spools must be configured manually over MQTTS.

#### RFID Tag Serialization
*   `tag_uid`: Unique 16-character hexadecimal string read from the physical RFID tag.
*   `tray_uuid`: Unique 32-character hexadecimal string representing the globally unique ID of the filament spool.

#### Reading Every Slot's RFID Tag (`ams_get_slots_rfid`)
Asks one AMS unit to read the tags of all its slots, where `ams_get_rfid` reads a single slot. **Single-source (BambuStudio); neither bambuddy nor ha-bambulab sends it** (grepped both). No ack capture, so it is not in `ACK_CORRELATED_COMMANDS`, and wire framing is unverified on hardware. Sent by `PrinterClient::read_ams_rfid_tags`, which accepts only the AMS 3P (unit `33`).

```json
{"print": {"command": "ams_get_slots_rfid", "sequence_id": "10020", "ams_id": 33, "mode": 1}}
```

| `mode` | `try` | Sender | Meaning |
| :--- | :--- | :--- | :--- |
| `1` | absent | `MachineObject::command_ams_read_all` | Read every slot now. Called with `1` from the device page's "read all" action (`PageFilament.cpp`, `DevicePageFilamentActionHandler::TryHandle`, skipped while the printer upgrades) and `SyncMachineInfoDialog::OnRefreshClicked`, each for every `ZMULTI_B` unit. The source comment: "Send mode only (no slot_bits): 1 = active mode, refresh all slots" |
| `0` | absent | `DevAmsRfidRefreshCtrl::PublishAutoRefresh` | Automatic refresh. Sent when the "filament tab auto read RFID" option is on, the printer is neither printing nor upgrading (`CanRefresh`) and a unit is a `ZMULTI_B` that has `info` bit 32 set (`CollectTargetAmsId`) |
| `0` | `true` | `DevAmsRfidRefreshCtrl::PublishProbe` | Probe. The reply's `result` is read by `ParseProbeReply`: `"success"` means a refresh is needed, `"fail"` that none is, anything else or no `try` echo means unknown |

`sequence_id` is a string on the wire, `ams_id` and `mode` integers. bambino builds all three shapes (`AmsGetSlotsRfidRequest::read_all`, `auto_refresh`, `probe`) but its client sends only the first. BambuStudio's only caller of the other two is `MonitorPanel::on_activate` (`TriggerRefresh`, when the Monitor tab is shown), never a user action, and nothing calls `ProbeRefreshNeed`; a library has no tab to activate, so they stay request constructors.

#### AMS User Options (`ams_user_setting`)
Sets the AMS-wide RFID-read and remaining-capacity options in one command. **Single-source (BambuStudio `MachineObject::command_ams_user_settings`); neither bambuddy nor ha-bambulab sends it.** No ack capture, not in `ACK_CORRELATED_COMMANDS`, wire framing unverified on hardware.

```json
{"print": {"command": "ams_user_setting", "sequence_id": "10023", "ams_id": -1, "startup_read_option": true, "tray_read_option": false, "calibrate_remain_flag": true}}
```

`ams_id` is always `-1` ("all ams" in the source). The three booleans are always all sent, so changing one means resending the other two; BambuStudio's three AMS-settings checkboxes (`AMSSetting.cpp`) each send the current state of all three. `filament_tab_auto_read_rfid` is added only for its own checkbox.

| Wire field | Option | Reported in `print.cfg` (np firmware) | Reported in `print.ams` |
| :--- | :--- | :--- | :--- |
| `startup_read_option` | Read RFID on startup | bit 1 | `power_on_flag` |
| `tray_read_option` | Read RFID on spool insert | bit 0 | `insert_flag` |
| `calibrate_remain_flag` | Update remaining capacity | bit 17 | `calibrate_remain_flag` |
| `filament_tab_auto_read_rfid` | Read RFID when the filament tab opens | bit 54 | none |

Sources: `MachineObject::parse_new_info` (`DeviceManager.cpp`, `get_flag_bits(cfg, 0/1/17/54)`) and `DevFilaSystemParser::ParseV1_0` (`DevFilaSystem.cpp`, `jj["ams"]["insert_flag"]`/`power_on_flag`/`calibrate_remain_flag`). BambuStudio ignores telemetry for these for a short hold after sending the command (`ams_user_setting_start`). `PrinterClient::set_ams_user_option` reads the other two options from `cfg` when the printer has sent it, else from the `ams` flags, and refuses when either is unreported.

**`print.cfg` bit 54 is the option's current value, not support for it.** The printer-wide `cfg` bit does not say whether a unit has the feature: support is per unit, `info` bit 32 above. An earlier backlog note read bit 54 as the support flag; `SetFilamentTabAutoReadRfidEnabled(get_flag_bits(cfg, 54))` and the `DevAmsSystemSetting` accessor `IsFilamentTabAutoReadRfidEnabled` show it is the state. `PrinterClient::set_filament_tab_auto_read_rfid` is refused unless some reported unit has `info` bit 32 (BambuStudio's `DevAmsSystemSetting::SupportsFilamentTabAutoReadRfid`, the same any-unit test) and sends all four options, as `AMSSetting::on_filament_tab_auto_read_rfid` does; `filament_tab_auto_read_rfid()` reads bit 54.

#### Setting a Tray's Weight (`set_filament_weight`)
Sets a tray's spool weight and the weight left on it. BambuStudio (`DevFilaSystem::CtrlSetFilamentWeight`, `DeviceCore/DevFilaSystemCtrl.cpp`) and bambuddy (`ams_set_filament_weight`, `bambu_mqtt.py`, #3586) send the same fields; ha-bambulab doesn't send it. The printer answers with a `set_filament_weight` report carrying `result` and `reason`, which bambuddy logs. Neither client matches that answer by `sequence_id`, so the command is not in `ACK_CORRELATED_COMMANDS`. bambino's own framing is unverified on hardware.

```json
{"print": {"command": "set_filament_weight", "sequence_id": "10030", "ams_id": 2, "slot_id": 3, "total": 1000, "remain": 750, "src_id": 1}}
```

All of `ams_id`, `slot_id`, `total`, `remain` and `src_id` are integers in the source; `src_id` is always `1` and its meaning is unrecorded. `total` and `remain` are grams.

**Validation (`DevFilamentWeight::Validate`, `DeviceCore/DevFilamentWeight.h`).** In this order: `remain` greater than `total` is refused; `remain` outside `1..=10000` is refused; `total` outside `1..=10000` is refused. BambuStudio does not send an invalid pair (it logs and returns `-1`), so its `remain: -1` for "unknown" on a non-Bambu spool never reaches the wire. The dialog separately caps `remain` at `1000` g for a Bambu RFID spool (`MAX_RFID_REMAIN_GRAMS`, `AMSMaterialsSetting::remain_weight_upper_bound`); that is an input limit, not part of `Validate`. bambino: `SetFilamentWeightRequest::new` and `PrinterClient::set_filament_weight`, refusing with `InvalidArgument`.

**Gate.** BambuStudio shows the weight fields only when `support_filament_remain_edit` is set (`DevConfig::ParsePrintOptionsConfig`), and lets the user edit a Bambu RFID spool's weight only when `support_filament_remain_edit_rfid` is set too; a non-Bambu spool needs only the first (`AMSMaterialsSetting::support_filament_remain_edit`, `can_edit_filament_weight`). Both come from its printer profile, which sets them for the H3C and P3C only, not from the printer; see `reference/03_mqtt_telemetry.md`. A Bambu spool is one whose `tag_uid` has a non-zero digit (`DevFilaSystem::IsBBL_Filament`). bambino: `Telemetry::filament_weight_edit_support(rfid_spool)` answers `Support::Inferred` from the model, or `Support::Reported` for a flag the printer did send; `set_filament_weight` refuses with `ModelMismatch` on either denial (a different message for each) and takes `rfid_spool` from the cached tray's `tag_uid` (an uncached tray counts as not Bambu). BambuStudio also hides the fields for a tray with no filament type; bambino does not check that. The external-spool `slot_id` BambuStudio sends is not verified; bambino sends `0`.

**Order.** When the slot had no filament set, BambuStudio waits for the answer to its `ams_filament_setting` and sends the weight only if that `result` is `success`; a refusal, a failed send or a timeout drops it (`DevFilaSystem::CtrlSetFilamentWeightAfter`, called from `AMSMaterialsSetting::on_select_ok`: "can not set weight for unknown filaments"). For a slot that already had one it sends the weight without waiting. bambuddy waits for `success` whenever it sets both, for up to 10 s (`_send_weight_after_setting`). bambino leaves the order to the caller.

**External spools.** BambuStudio's dialog also opens for an external spool (`StatusPanel::on_ext_spool_edit`), and its local mirror of the weight handles one (`ApplyLocalFilamentWeight`). bambuddy doesn't send the command for one, because "addressing for this command has not been captured" (`_takes_filament_weight`). bambino follows BambuStudio and accepts one.

**Reading it back.** BambuStudio mirrors the weight into its local tray on a successful publish; the printer's own report is `remain_g` and `tray_weight` in the next AMS push, and `remain` as the truncated percentage. The printer doesn't always keep the weight when the spool comes out: bambuddy saw an untagged tray come back as `remain: -1`, and a Bambu spool with the printer's own estimate (`slot_filament_weight.py`).

#### Remaining Filament (`remain`)
`remain` is the AMS's estimate of the filament left on a spool, `0`–`100` percent, or `-1` when it has none. `remain_g` is a separate weight in grams (`-1` = not provided).

**Owner's observation (not from an upstream):** the AMS reads only Bambu spools' RFID tags, and calculates the percentage from that tag's rotation, so a spool without a Bambu tag reports `-1`.

**What the upstreams show:**

*   **A Bambu tag is required.** BambuStudio shows `remain` only for a tray whose `tag_uid` has a non-zero digit (`DevFilaSystem::IsBBL_Filament`), and only while remaining-capacity detection is on; otherwise it draws a full spool (`AMSinfo::parse_ams_info`, `Widgets/AMSItem.cpp`; `ViewModelDisplayBuilder.cpp`, `show_remain = !is_ext && is_bbl && tray.info_ready && detect_remain_enabled`). Its mapping code calls `-1` "the printer does not report a remain (e.g. non-genuine spools)" (`_parse_tray_info`, `DeviceCore/DevMapping.cpp`). The setting's own text: "AMS will attempt to estimate the remaining capacity of the Bambu Lab filaments." (`AMSSetting.cpp`).
*   **Wire captures agree.** Across ha-bambulab's `pybambu/mock_data` fixtures (X1C, H2D, H2D Pro, P2S, X2D, H2S, A2L), every loaded tray with a non-zero `tag_uid` reports `0`–`100` and every tray with `tag_uid` `0000000000000000` reports `-1`. One exception: `MOCK-A1.json` (AMS Lite) reports `100` for four untagged trays.
*   **`calibrate_remain_flag`** is the AMS-side switch for this estimate. BambuStudio sends it in `ams_user_setting` (`MachineObject::command_ams_user_settings`, `DeviceManager.cpp`) and reads it back from `print.ams.calibrate_remain_flag` (`DevFilaSystem.cpp`). The settings checkbox is shown only when the printer reports `support_update_remain`. With it off, BambuStudio hides `remain` client-side; no source says whether the firmware then sends `-1`.
*   **Fetch status.** Bits 5–7 of a tray's `state` carry `RemainFetchStatus` (`0` done, `1` refreshing, `2` cloud timeout, `3` cloud no data, `4` initializing; `DevFilaSystem.h`). BambuStudio's filament manager ignores `remain` while it reads `1` or `4` (`wgtFilaManagerSync.cpp`).
*   **bambuddy** writes `remain: 0` only when it clears a slot it has found empty (`tray_exist_bits` bit clear, or a not-loaded `state` in an incremental update; `bambu_mqtt.py`). That is its own scrubbing of stale data, not a printer value.
*   **`0` can mean "not measured yet".** The AMS reports `remain: 0` for a new RFID spool until it has measured it, so on a freshly inserted spool `0` is as unknown as `-1` (bambuddy `create_spool_from_tray`, `spool_tag_matcher.py`, issue #4041; single-source). The value alone can't tell this from an empty spool.

**Answers:**

| Question | Answer |
| :--- | :--- |
| Valid only for an RFID-read Bambu spool? | Yes on the original AMS, AMS 2 Pro and AMS-HT, per BambuStudio and the captures above. |
| Does `calibrate_remain_flag` off force `-1`? | Unknown. BambuStudio hides the value instead of relying on the firmware. |
| Do AMS Lite, AMS 2 Pro and AMS-HT all estimate it? | AMS 2 Pro (`info` type `3`, H2D/P2S) and AMS-HT (type `4`, `MOCK-MISC.json`, `65`) do. AMS Lite is unconfirmed: the only capture has no tagged spool and reports `100` for untagged ones. |
| Does the external spool report it? | No. `vt_tray`/`vir_slot` report `0` in every capture, and BambuStudio never shows it there (`!is_ext`). |
| A Bambu spool moved between slots? | Unknown; no source covers it. |

bambino's `AmsTray::remain_percent()` returns `None` for `-1`; a consumer should also treat a value from an untagged tray or the external spool as not an estimate.

#### Preset Identifiers (`tray_info_idx`)
These are **two separate wire fields**, and conflating them is a real failure mode:

*   `"tray_info_idx"` carries the **short-format** preset ID (e.g. `"GFA01"` for Bambu PLA Matte, `"GFL05"`).
*   `"setting_id"` carries the **full** preset identifier — the long form, such as `"GFSL05_07"`, or the id the slicer assigns a custom user preset (`"PFUS…"`, as in the open-bamboo-networking capture cited in `reference/07_diagnostics_hms.md` §7.2; no fixed length or digit format is known). It is optional and may be omitted entirely.

**A long id does not belong in `tray_info_idx`.** An A1 sent a 19-character `PFUS…` cloud id in that field and stored only its first 8 characters, uppercased, while acking the command as `"success"`; the slot then resolves to Generic and drops out of the calibration table, which is keyed on the same field (bambuddy issue #3003). This is the printer reacting to the wrong field, not a general width limit worth working around — put the long id in `setting_id` and the short code in `tray_info_idx`.

**Verification source:** BambuStudio's `command_ams_filament_settings` (`DeviceManager.cpp`) assigns the two keys from separate arguments — `j["print"]["tray_info_idx"] = filament_id;` and `j["print"]["setting_id"] = setting_id;`. bambuddy's `ams_set_filament_setting` agrees independently, documenting its `tray_info_idx` parameter as "Filament ID short format (e.g. `GFL05`)" against a distinct optional `setting_id` it includes only when non-empty.

#### When `ams_filament_setting` Is Refused
The printer answers `result: "fail"`, with an empty or meaningless `reason`, in two situations where the same command is accepted later:

| Situation | Seen on | Send again |
| :--- | :--- | :--- |
| A filament load or purge is running | P3C `01.01.00.00` only (bambuddy issue #4037), on several slots, `reason` empty. A retry 30 s later was refused too; one sent by hand about 40 s after that was accepted. | When the `ams_status` main status is back to `0`. It reads `1` for about a minute during such a load (bambuddy issue #4051). |
| The slot is feeding the running print | P3C (#4037), `reason` empty; A1 Mini with an AMS Lite (bambuddy issue #3434), `reason: "error string"` | When the print is over |

**The load case is single-source and P3C only.** That the load causes the refusal is bambuddy's reading of the timing. Whether other models refuse during a load is unknown.

**Other slots during a print.** On the P3C, a slot not in use took a setting during the same print, but it was the preset that slot already had, so this doesn't show that a change is accepted.

**Don't wait for main status `0` during a print**: it reads `3` while the print runs (see "Combined AMS Status Bitmask" above).

**What the clients do:**
*   bambuddy holds the setting until the main status is `0`, for at most 5 minutes, then sends it anyway (`tag_preset.py`, `_ams_busy`, `wait_until_ams_settled`). For the slot feeding a print it waits until the print is over (`hold_for_print`).
*   BambuStudio disables its material dialog for every slot while a print runs or is paused, unless `flag3` bit 3 is set (`is_support_filament_setting_inprinting`; `AMSMaterialsSetting::update_filament_editing`, `MachineObject::parse_json`). The bit is set in the captures that carry `flag3` (A1, A2L, P1P, P1S). The H2, X2D, P2S, H3C and P3C captures have no `flag3`. The bit says nothing about the slot in use: the A1 Mini report above is a refusal on that slot. No BambuStudio source was found for the load case.

bambino doesn't refuse either case itself. `set_tray_filament` sends the command, and the refusal arrives as `CommandOutcome::Refused`. `Capabilities::filament_setting_while_printing_support()` reports `flag3` bit 3 for an application that wants to disable editing as BambuStudio does.

#### Generic Presets per Material
BambuStudio's AMS material dialog (`AMSMaterialsSetting::on_select_ok`, `AMSMaterialsSetting.cpp`) sends `tray_info_idx` = the chosen preset's `filament_id` (via `PresetBundle::get_filament_by_filament_id`) and that preset's `nozzle_temperature_range_low`/`_high`. For a plain material, the preset is `Generic <X> @base.json` in `resources/profiles/BBL/filament/`; `filament_type` and the temperature window resolve through `inherits` to `fdm_filament_<type>.json` (`Generic PETG @base` overrides only the high end). bambino exposes this as `DryingMaterial::generic_filament()`.

| Material | `tray_info_idx` | `tray_type` | Nozzle min-max °C | Studio profile |
|---|---|---|---|---|
| PLA | `GFL99` | PLA | 190-240 | Generic PLA |
| PETG | `GFG99` | PETG | 220-270 | Generic PETG |
| PCTG | `GFG97` | PCTG | 240-270 | Generic PCTG |
| ABS | `GFB99` | ABS | 240-280 | Generic ABS |
| ASA | `GFB98` | ASA | 240-280 | Generic ASA |
| HIPS | `GFS98` | HIPS | 220-270 | Generic HIPS |
| PC | `GFC99` | PC | 260-290 | Generic PC |
| PA | `GFN99` | PA | 240-280 | Generic PA |
| PVA | `GFS99` | PVA | 190-240 | Generic PVA |
| BVOH | `GFS97` | BVOH | 190-240 | Generic BVOH |
| TPU | `GFU99` | TPU | 200-250 | Generic TPU |
| PP | `GFP97` | PP | 220-250 | Generic PP |
| PE | `GFP99` | PE | 175-220 | Generic PE |
| PHA | `GFR98` | PHA | 190-240 | Generic PHA |
| EVA | `GFR99` | EVA | 175-220 | Generic EVA |
| PPA | `GFN97` | PPA-CF | 280-320 | Generic PPA-CF |
| PPS | `GFT97` | PPS | 300-340 | Generic PPS |

Studio has no plain "Generic PPA"; PPA-GF is `GFN96`.

**`setting_id` is omitted.** The machine-specific "Generic X @BBL <machine>" profiles carry a model- and nozzle-specific `setting_id` (Generic PLA: `GFSL99_04` for "@BBL A1", `GFSL99_10` for "@BBL P1P", `GFSL99_05` for "@BBL A1 0.2 nozzle"), which would need a per-model, per-nozzle table that drifts every Studio release. The firmware accepts its absence and bambuddy omits it when empty. The preset code and temperature window do **not** vary by model or nozzle; those profiles inherit them unchanged.

**Verification sources:** the Studio profile files above (spot-checked directly). bambuddy `backend/app/utils/filament_ids.py` agrees on PLA, PETG, ABS, ASA, PC, PA, TPU, PVA, HIPS, PCTG, PE and PP. ha-bambulab `pybambu/filaments.json` (an id-to-name list) agrees on all seventeen codes, including `GFN97` = "Generic PPA-CF".

#### Color Encoding
Color parameters (`"tray_color"` and `"cols"`) are formatted as 8-character hexadecimal strings representing RRGGBBAA. Empty or unconfigured slots transmit `"00000000"` (zeroed alpha channel), whereas configured filaments use `"RRGGBBAA"` with `"FF"` alpha (e.g., `"FF0000FF"`).

**Outbound hex digits must be uppercase.** The firmware parses a lowercase hex letter in an outbound `tray_color` as `0` and stores the corrupted value. The failure is silent — the `ams_filament_setting` ack echoes the value that was sent and reports `result: "success"`; only the next AMS push status reveals it:

```
sent 09ff00ff -> stored 09000000
sent ff5100ff -> stored 00510000
sent 090000FF -> stored 090000FF   (uppercase survives intact)
```

Measured on a P1S running firmware `01.10.00.00` (bambuddy issue #2987). Normalize at the point the command is assembled, stripping a leading `#` and leaving an empty string empty — bambino does this in `AmsFilamentSettingRequest::new`. Case is **not** to be normalized in `tray_type` or `tray_sub_brands`, where it is meaningful.

---

### 5.3 AMS Slicer Mappings & Filament Changes [REF-AMS-MAP]

Slicers coordinate the mapping between project-defined filaments and the physical hardware channels using two symmetrical array structures inside the `print.project_file` command payload.

#### Flat `ams_mapping` Array
The `"ams_mapping"` parameter is a flat, 1-to-1, forward-mapped JSON array of integers that correlates the filament slots defined in the sliced print job to the physical hardware channels of the printer.

##### Array Mapping Mechanics
*   **Array Length via Maximum ID**: The length of the `ams_mapping` array is determined by the *highest filament ID index* present in the sliced project metadata (`slice_info.config`), not the total count of unique filaments. If a project utilizes filament ID 1 and filament ID 4, the array must be sized to 4.
*   **Forward 0-Indexed Mapping & Padding**: The array positions map sequentially from left to right. Index `i` corresponds directly to the 0-indexed filament slot `i` defined in the sliced project file. Intermediate unused filament IDs must be explicitly padded with the `-1` (unmapped) sentinel.

##### Hardware Channel Identifiers
The integer values within the flat `ams_mapping` array represent absolute physical hardware channels:
*   **`0` to `15`**: Standard AMS channels. Calculated via `(ams_id * 4) + slot_id` (`ams_id` 0-3, `slot_id` 0-3).
*   **`128` to `135`**: Physical single-slot high-temperature AMS-HT units. Global channel ID equals the unit's bus ID (`ams_id`).
*   **`0` to `3` (an A2L-attached AMS Lite only)**: a bare **local** slot index, not a global channel. This unit is the exception to "absolute physical hardware channels" above — see "Unit ID of an AMS Lite Attached to an A2L" in §5.1 for the full per-field encoding table and its verification sources.

    **Verification source:** BambuStudio's `DevMappingUtil::ams_filament_mapping` (`DevMapping.cpp`) computes the N3S tray index as `ams_id + tray_id`, yielding 128-135, and that value flows through `FilamentInfo::tray_id` into `mapping_v0_json` — the chain that actually builds this flat array. Corroborated independently by Bambuddy, whose `print_scheduler.py::_global_tray_id` returns `ams_id if ams_id >= 128 else ams_id * 4 + tray_id` and whose `bambu_mqtt.py` puts that `tray_id` straight into `command["print"]["ams_mapping"]`.

    Do not confuse this with the **16-23** range: BambuStudio carries three different N3S index formulas for three different consumers, and `DevAms::GetTrayId` (`DevFilaSystem.cpp`) yields `16 + (ams_id - 128) + slot_id` — but BambuStudio uses that value only as a `tray_exist_bits` bit index (see §5.1), never as the flat `ams_mapping` channel it sends. `DevFilaSystem::GetTrayIndexMap` uses `tray_index = ams_id` (128-135) for calibration `tray_id` and AMS settings. **Cloud jobs can carry 16-23**: ha-bambulab PR #2068 shows a P2S reporting `ams_mapping: [3, 16]` with the cloud task's `amsDetailMapping` pairing `16` with `{amsId: 128, slotId: 0}`, and its PR #2213 says cloud sends use `16 + unit - 128`. The cloud publishes its own `project_file`, so it probably renumbers (inferred; no capture shows both sides of one job). Send 128-135 over LAN, and don't take a LAN flat value from a cloud job.
*   **`28` to `36`**: AMS 3H slots (`28 + slot_id`), and **`37` to `43`** for the AMS 3P (`37 + slot_id`). BambuStudio's `DevFilaSystem::GetTrayIndexMap` builds these ids, and bambuddy, tested on an H3C, puts `28 + k` in the flat array with `{"ams_id": 32, "slot_id": k}` in `ams_mapping2`; the AMS 3P is `37 + k` with `{"ams_id": 33, "slot_id": k}`.
*   **`512` to `540` (inbound only)**: in telemetry, `print.ams_mapping` of a print started on the printer's own screen names an AMS-HT tray as `ams_id * 4`, `512` for unit `128`. Never send it; the outbound value is `128` to `135` above. bambino's `PrinterTelemetry::ams_mapping` is the raw array. *(Verification source: bambuddy `ams_ht_from_flat_mapping`, `tray_ids.py`, issue #3947. Single-source.)*
*   **`-1`**: Omit/Unmapped. Mandatory marker for any unused project filament slot or any slot routed to an **External Spool** (non-bus tray).

**At most 32 entries.** BambuStudio caps `ams_mapping`, `ams_mapping2` and `nozzle_mapping` at 32 entries (`MAX_PHYSICAL_FILAMENT_COUNT`; commit `b2a10986e`, whose message says the mappings sent to the printer are limited to 32 entries). A project can hold up to 64 further *mixed* (virtual colour-blend) filaments. They come after the physical ones in the filament list and are never mapped to a tray: BambuStudio sends `-1` for each, up to the limit (bambuddy captured 31 entries for a P3C print with 5 physical filaments and 26 mixes).

**An H3C or H2D hangs on a longer array.** It reports `RUNNING` ("Homing toolhead" on the H3C) but never moves or heats. bambuddy tested it on real printers, restarting the printer before each H3C and H2D run:

| Printer | Firmware | 35 entries | 32 entries |
|---|---|---|---|
| H3C | `01.01.03.00` | hung for 5 minutes | started |
| H2D | `01.04.20.00` | hung for over 6 minutes | started |
| P1S | `01.10.00.00` | printed | not run |

The H3C runs used the same file, and apart from the task ids only the two mapping arrays differed. *(Verification source: bambuddy issue #4089 and PR #4106.)*

bambino's limit is `AMS_MAX_PROJECT_FILAMENTS` (32), on every model. `ProjectFileRequest::from_config` cuts both arrays to it when every later entry is unmapped, as bambuddy's `pad_mapping_for_mixed_slots` does. When a later entry names a tray, cutting would drop a filament, so `start_print` refuses the job; bambuddy sends that mapping unchanged.

##### External Spool Flat-Mapping Restrictions
The flat `ams_mapping` array cannot accept absolute external spool IDs (`254` or `255`). To print from an external spool, the flat array must assign `-1` (unmapped) to the respective index, and let the structured `ams_mapping2` array handle specific external routing. Passing virtual external spool IDs directly into the flat array triggers a `"Failed to get AMS mapping table"` exception (such as error `0700_8012` or `07FF_8012`) on the motion board.

**A rack printer's other external inputs keep their id.** On the H3C (`247..=255`) and P3C (`249..=255`), BambuStudio `SelectMachineDialog::get_ams_mapping_result` (`SelectMachine.cpp`) writes each pick's `tray_id` into the flat array, and rewrites only `VIRTUAL_TRAY_MAIN_ID`/`VIRTUAL_TRAY_DEPUTY_ID` (255/254) to `-1`. For an external tray, `_parse_tray_info` (`DeviceCore/DevMapping.cpp`) sets that `tray_id` to the input's own id, so input 248 goes out as `248`, with `{ams_id: 248, slot_id: 0}` in `ams_mapping2`. bambuddy's dispatch (`bambu_mqtt.py`, the rack-input branch) sends `-1` instead, with a comment claiming that's what Studio sends. That claim contradicts BambuStudio's source. bambino follows BambuStudio, the authoritative source (#698). Neither source records what the firmware does with `-1` there.

#### Structured `ams_mapping2` Array
The `"ams_mapping2"` parameter is a JSON array of structured objects that maintains a direct 1-to-1 index pairing with `"ams_mapping"`. It defines detailed unit and slot routing:

*   **Standard AMS Slot**: `{"ams_id": ams_id, "slot_id": slot_id}` (where `ams_id` is `0` to `3`, and `slot_id` is `0` to `3`).
*   **AMS-HT Slot**: `{"ams_id": ams_id, "slot_id": 0}` (where `ams_id` is `128` to `135`).
*   **Unmapped / Unused Filament**: `{"ams_id": 255, "slot_id": 255}`. *(Note: Do not pass `-1` inside the structured object; it violates 8-bit unsigned bounds)*.
*   **External Spool**:
    *   *Single-Nozzle Printers*: `{"ams_id": 255, "slot_id": 0}`.
    *   *Dual-Nozzle IDEX Printers*: `{"ams_id": 254, "slot_id": 0}` (Left/Deputy) or `{"ams_id": 255, "slot_id": 0}` (Right/Primary).

##### Mandatory use_ams Override on Single-Nozzle Systems [REF-AMS-USEAMS]
On single-nozzle platforms (such as the X1C, P1S, A1, and H2S), if all mapped filaments reside on the external spool (no active spool is routed to a physical AMS unit), the `use_ams` command parameter must be set strictly to `false` in the dispatch payload. If `use_ams: true` is transmitted when printing exclusively from the external spool, the print processor fails to build the material routing table, rejecting the task with error `07FF_8012`.

This includes a multi-filament project whose unused filament slots are padded with `-1`: a mapping such as `[-1,-1,-1,-1,-1,-1,254]` is still all-external. Sent with `use_ams: true` on a P1S, it sat at "Heatbed preheating" for about 10 minutes before pausing with `07FF_8012` — so the failure is not an immediate rejection. bambino's `is_external_spool_safety_valid[_flat]` (`src/ams/mapping.rs`) keeps `use_ams: true` only when some entry is a physical AMS slot. *(Verification source: bambuddy issue #3087, fixed in its print scheduler by sending `use_ams: false` when every filament the plate prints is external.)*

#### Choosing a Mapping When the User Is Not Asked
No sender found leaves the mapping to the printer. Both derive one from the file's filament list and the AMS telemetry, and send it with the job:

*   **BambuStudio** runs `DevMappingUtil::ams_filament_mapping` (`DeviceCore/DevMapping.cpp`) from `SelectMachineDialog::do_ams_mapping` (`SelectMachine.cpp`) before the user sees the dialog, also for a file printed from the printer's storage (`SyncAmsInfoDialog.cpp`). The match: filament type must agree, then the preset (`setting_id`), then the filament class (`filament_id`), then the nearest colour. On a tie between two exact `filament_id` matches it picks the tray with less filament left (`_prefer_tray_by_remain`). It then sets `use_ams` from the result: `true` if any filament maps to an AMS tray, `false` if all map to the external spool, and always `false` on a printer without an AMS (`SelectMachine.cpp`).
*   **bambuddy** computes a mapping for a queued job that has none (`PrintScheduler._ensure_ams_mapping` / `_compute_ams_mapping_for_printer`, `print_scheduler.py`). When it can't, it keeps `use_ams: true` so that the firmware fails with an AMS-mapping error instead of printing from an empty external feed. On a printer with no AMS it maps every filament to the external spool, since a job sent with the AMS on is rejected with `0700_8012` there (bambuddy issue #3239).

What the printer does with a job sent without a mapping, or started from its own screen, has no source. A job sliced for AMS slots and sent with `use_ams: false` prints from the external spool.

**bambino refuses to start a job with no mapping** (#726). `PrinterClient::start_print` returns an error and publishes nothing unless the config carries a mapping (`with_ams_mapping_result`, `with_ams_mapping2`, `with_ams`) or the caller chose the external spool with `PrintJobConfig::external_spool()`. Where bambino can tell, this is BambuStudio's rule; where it can't, it is looser (below). `SelectMachineDialog::update_show_status` (`SelectMachine.cpp`) keeps Send disabled until `MachineObject::is_info_ready()`, and `CheckErrorWarningFilamentMapping` and `on_send_print` refuse a job when `DevMappingUtil::is_valid_mapping_result` (`DeviceCore/DevMapping.cpp`) fails: every filament must map to a tray the printer reports (`_is_mapping_slot_on_machine`: `GetAmsTray(ams_id, slot_id)` non-null, or `GetVirtualTray(ams_id)` present), and an empty result is invalid. There is no override in Studio. `s_is_ams_mapping_result_valid` (`SelectMachine.cpp`) rejects a mapping with nothing mapped. On a printer without an AMS, Studio maps each filament to the external spool explicitly. bambino can apply the every-filament rule only to a derived result, because a derived result records which filaments matched nothing. A hand-picked mapping (`with_ams_mapping2`) gets the nothing-mapped check and the slot-exists check only: an entry left unmapped is sent, since it can't be told from a filament index the plate doesn't use, and the caller is responsible for covering every filament the plate uses. bambino's checks, in order, all before the file is read:

1. no mapping and no `external_spool()`: `Error::InvalidArgument`;
2. a `with_ams_mapping_result` result with an unmatched filament, while `config.ams` is still that result's mapping (a caller who assigned `config.ams` afterwards has made their own choice): `Error::InvalidArgument` naming the filament ids, with no override (a mapping the user chose goes through `with_ams_mapping2`);
3. a mapping, from any source, with every entry unmapped (or empty): `Error::InvalidArgument`; the external spool is chosen with `external_spool()`;
4. no AMS report received (`ams()` is `None`; a printer without an AMS still reports `"ams": {"ams": []}`, ha-bambulab `pybambu/mock_data/MOCK-P1PNOAMS.json`): `Error::InvalidState`, "poll telemetry (or request_pushall) first";
5. a mapped `ams_mapping2` entry naming a unit and slot the report doesn't have (both A2L AMS Lite spellings, `16` and `6`, match the unit reported as `6`), or an external spool that `vt_tray` (single-nozzle) or `vir_slot` (dual-nozzle, H3C) doesn't report, or `external_spool()` with neither reported: `Error::InvalidState`. The slot need not hold filament, as in Studio's send (`check_empty_slot` is false there). A flat `with_ams` mapping gets checks 1 to 4 only: a flat channel is a bare local slot with no unit, so it names no tray.

**The material check is opt-in** (#772). None of checks 1 to 5 compares a tray's material with the file's, so a PETG filament mapped to a tray of PLA, or to an empty tray, is sent. `PrintJobConfig::require_matching_materials(filaments)` makes `start_print` run the comparison after check 5, and `PrinterClient::check_ams_mapping(&filaments, &config)` returns the same findings without sending (`Error::InvalidState` when no AMS report has been received). Filament `N` (1-based) uses mapping index `N - 1`; only the filaments the plate lists are checked.

*   **Blocking** (`Error::MappingMismatch`, nothing published): a used filament that is unmapped (a missing index, `{255, 255}` or flat `-1`); a tray the report doesn't have; an empty tray; a tray whose type differs from the file's. The type compare is an exact string `==` of the file's `type` with the tray's, folded as `derive_ams_mapping` folds it (`Sup.PLA` is `PLA-S`). Source: `AmsMapingPopup::on_left_down` and `is_match_material` (`AmsMappingPopup.cpp`), which refuse a click on a normal tray whose `filament_type` isn't the file filament's, and always refuse an empty one.
*   **Warnings** (returned in `PrintStarted::findings`): an external spool whose non-empty type differs from the file's; an external spool that filaments of more than one `tray_info_idx` are mapped to (no type check is made for those); a flat channel that names no single tray. Source: the confirm step of `SelectMachineDialog` (`SelectMachine.cpp`), which asks the user to confirm both external-spool cases without blocking. An external spool reporting no type gives no finding.
*   **Flat `ams_mapping` is resolved to trays** as the inverse of `flat_channel_id_for_entry`: `-1` unmapped; `0..=15` standard unit `c / 4`, slot `c % 4`; `28..=36` the AMS 3H's slot `c - 28`; `37..=43` the AMS 3P's slot `c - 37`; `128..=135` the AMS-HT unit `c`; `247..=253` a rack external input on a model that has it, and unmapped elsewhere, since `ProjectFileRequest::from_config` sends `-1` for it there (#698); any other value is sent as `-1` too, so it is unmapped, both here and in check 3 (nothing mapped). **`0..=3` is ambiguous when the report holds an AMS Lite on an A2L** (the flat channel is its bare local slot): with only that unit reported it is the AMS Lite's slot, with standard unit 0 reported too it is unresolved and only a warning.
*   **A job with no mapping that chose `external_spool()`** is checked on a single-nozzle printer as every filament on `vt_tray`. **On a printer with more than one nozzle that case is not checked**, since the job names no spool.

**What bambino provides** (#656), in two parts that don't depend on each other:

*   `ftps::project::read_project(source, &options, buf)` reads a plate's filament list (`ProjectReadOptions::plate_filaments()`, then `ProjectRead::plate_filaments(plate)`: `id` 1-based, `type`, `color`, `tray_info_idx`, and the plate's `filament_maps`) from a `.3mf` the **caller holds**, through an `UploadSource`; it returns the same `ProjectRead` as `PrinterClient::read_project`, and `ProjectReadOptions::filament_sequence()` adds each plate's filament change order (`Metadata/filament_sequence.json`) on every route. `Metadata/slice_info.config` sits near the end of the file and is deflated, so a local read finds it through the ZIP's end of central directory, then its central entry and local header; Zip64 is refused. `parse_slice_info` is the same parse over text that is already inflated. Reading the list from the printer is `PrinterClient::read_project` with `ProjectReadOptions::slice_info()` (or `read_print_dialog`), then `ProjectRead::plate_filaments(plate)`: over FTPS, which has no `REST`, it streams the whole file up to the member; the file tunnel reads the member alone (`SUB_FILE`). The format comes from BambuStudio's exporter (`_BBS_3MF_Exporter`, `bbs_3mf.cpp`: `slice_filaments_info`, `FILAMENT_MAP_ATTR`). The file has `tray_info_idx` but no `setting_id`.
*   `ams::derive_ams_mapping` (and `PrinterClient::derive_ams_mapping`, which feeds it the cached `ams()` and `vir_slot()`) ports `ams_filament_mapping`: the same distance (`type` hard, then `setting_id`, `filament_id`, colour in CIELAB ΔE76 plus alpha), the same greedy rounds and `_prefer_tray_by_remain`. It returns the `ams_mapping2` array (read with `AmsMappingResult::mapping2()`) and, per filament, the tray it matched, so the caller can report an unmatched one. Pass the whole result to `PrintJobConfig::with_ams_mapping_result`. A filament nothing matched is `{255, 255}`, and `start_print` refuses a result with one (see above), where it used to send it: on a single-nozzle printer a mapping with nothing matched went out with `use_ams: false` ([REF-AMS-USEAMS]) and printed from the external spool without being asked. bambuddy reports the firmware rejecting an unresolved mapping with an AMS mapping error. To go ahead anyway the caller reports the unmatched filaments, asks the user for a mapping and sends it with `with_ams_mapping2`, or chooses `external_spool()`. The CLI's `files map --print` does the last with `--external-spool` (the derived mapping is then not sent at all), which a printer with no AMS needs: `derive_ams_mapping` never maps a single-nozzle filament to the external spool.

Where it deviates from BambuStudio (the module doc of `src/ams/auto_map.rs` is the full list):

*   The tie-break reads the tray the matrix column names; BambuStudio indexes its tray map by key with a column position (`tray_filaments[picked_tar_idx]`), which reads the wrong tray whenever flat indexes have gaps.
*   Two empty `filament_id`s are not an exact match in the tie-break (BambuStudio's `==` says they are).
*   The used-tray retry runs after the unused-tray pass has covered every remaining filament, not as soon as one filament finds nothing.
*   A single-nozzle printer ignores a unit's extruder binding. A tray counts as loaded by `AmsTray::is_loaded`, since the cache keeps an emptied tray's old fields.
*   For a unit reporting `0xE` ("not fixed"), BambuStudio uses both extruders only when a Filament Track Switch is installed (`DevFilaSystem.cpp`, `ParseAmsInfo`: `extuder_id == 0xE && GetFilaSwitch()->IsInstalled()` with a valid `bind_switch_in`), and none otherwise. `IsInstalled()` is `print.aux` bit 29 (§5.3, `extruder_id`), and bambino reads it the same way. Before any `aux` has been seen, it checks the `bind_switch_in` inlet alone. That check alone is not enough: `bind_switch_in` `0` is In-B, so an uninitialized `0xE` unit on a printer without a switch decodes as bound. Unverified on hardware.
*   With `use_ams = true` BambuStudio never maps a single-nozzle printer to its external spool, and bambino follows. On two extruders it matches each side separately, using that side's external spool only when no AMS unit is bound to it. A filament whose `filament_maps` value is missing or not 1 or 2 is left unmatched on a dual-nozzle printer.
*   The sub-class (`setting_id`) branch is in the code but never fires for a file's filaments, which carry none.

**Hotend-rack printers (H3C, P3C) take a different path.** *Single-source (BambuStudio only) and unverified on hardware (#681): no print on a rack printer has been mapped with it, and no capture shows a non-empty `bind_ams`.* BambuStudio takes it when `DevNozzleRack::IsDirectConnectedRack()` holds, which is a rack with no fixed hotend (`NozzleLayout::Rack { fixed_hotend: false }`; the H2C maps as dual-nozzle). `PrinterClient::derive_ams_mapping` selects it through `MappingNozzles::for_model` and also feeds it the cached `device().nozzle`. In `src/ams/auto_map/rack.rs`:

*   **Candidates** (`_collect_mapping_hotend_item_candidates`): for each dock, the hotend with that `addr_id` (it keeps it after being picked up and reporting `id: 0`), else the rack entry at that position, provided its bit in `nozzle.exist` is set. Each hotend reaches one bound slot (`DevNozzleSystemParser::sTraverseBindAmsSlot`, `DevNozzleSystem.cpp`), the first that applies: the slot its `snow` names, when that tray exists and the entry is a hotend, and either the slot's unit is not in the hotend's `bind_ams` or filament is at the inlet (`stat` bit 5, or bits 6 to 8 non-zero); else the rack AMS slot equal to `addr_id` (unit 32 on the H3C, 33 on the P3C), skipped for a TPU285 hotend on the H3C; else the external input `255 - addr_id`. It also reaches every tray of each `bind_ams` unit that is an AMS, AMS 2 Pro or AMS-HT. A slot belongs to the first hotend to reach it.
*   **Feed block** (`QuerySlotFeedBlock`, `DevMapping.cpp`): the external inputs and the AMS 3P (`CanAutoFeed`, `DevDefs.h`) need a manual step, and so does any slot behind a hotend already holding filament from an external spool or a rack AMS (`CanAutoRetract`), other than the slot feeding it. Such a slot is eligible only with `RackMapping::allow_manual_feed`, which BambuStudio leaves `false`, and loses an equal match to one without the step.
*   **Selection** (`_run_hotend_rack_color_mapping`): not greedy. Each filament independently takes the lowest-distance eligible slot (same distance as above), slots can be shared, `filament_maps` is ignored, and slots are walked in `(ams_id, slot)` order. A hotend whose diameter (to 1e-3 mm) or flow differs from what the file was sliced for is not eligible (`NozzleMatchWeight::Require`). The file's values are `PlateFilament::nozzle_diameter` and `nozzle_volume_type`, resolved as `fill_slicing_nozzle_info` does from the filament's `group_id` and the plate's `<nozzle>` elements. Ties go to a slot with no manual step, then a class match, then a slot outside a sub-AMS, then less filament left.

Deviations: the flat channel of external inputs 247..=253 differs from BambuStudio as on the other paths (#698), the sub-AMS loop does not check `ams_exist_bits`, and a rack print's `nozzle_mapping` is not derived (#699).

#### Select Calibration Profile Command (`extrusion_cali_sel`)
To bind a stored pressure advance (K-profile) to an AMS slot, `"ams_id"`, `"tray_id"` and `"slot_id"` must be transmitted. `"tray_id"` must be formatted as the absolute global tray ID; `"slot_id"` is the local slot — `tray_id - ams_id * 4` for a standard AMS, `tray_id - 24` for an AMS Lite on an A2L, and `0` for an AMS-HT or external spool. BambuStudio `commnad_select_pa_calibration` (`DeviceManager.cpp`) and bambuddy (`bambu_mqtt.py`) both send `slot_id` (#315). Furthermore, the `setting_id` field must be strictly omitted to prevent database mislinking. When the profile belongs to a specific nozzle, its `nozzle_pos` and `nozzle_sn` go at the top level of `print` too (`reference/07_diagnostics_hms.md` §7.2).

```json
{
  "print": {
    "command": "extrusion_cali_sel",
    "ams_id": 0,
    "tray_id": 1,
    "slot_id": 1,
    "cali_idx": 4,
    "filament_id": "GFA01",
    "nozzle_diameter": "0.4",
    "sequence_id": "40003"
  }
}
```

**Changing a slot's filament does not change its K-profile.** BambuStudio (`AMSMaterialsSetting::on_select_ok`, `save_pa_profile_selection`) follows `ams_filament_setting` with this command: the chosen profile's `cali_idx`, or `-1` (the default K) with the new filament's id when none is chosen. Clearing a slot (`on_select_reset`, `reset_calibration`) sends `-1` too. It does not wait for the first command's ack. bambino's `set_tray_filament_with_k_profile` does, and sends the selection only on `result: "success"`.

##### Polymorphic External Spool Parameter Rules
When configuring an External Spool, parameter formatting depends on whether the command is for configuration or calibration profile binding:

1.  **Filament Configuration (`ams_filament_setting`)**: Handled by the AMS MCU.
    *   *Single-Nozzle Platforms*: Requires `"ams_id": 255` and `"tray_id": 254`.
    *   *Dual-Nozzle IDEX*: Ext-L requires `ams_id: 254` / `tray_id: 254`. Ext-R requires `ams_id: 255` / `tray_id: 254` (never `0` — BUG-117 / BambuStudio DeviceManager.cpp).
2.  **Calibration Profile Binding (`extrusion_cali_sel`)**: Handled by the Main Motion/Extruder MCU. Uses global tray rules.
    *   *Single-Nozzle Platforms*: `"ams_id": 255`, `"tray_id": 255`, `"slot_id": 0`. BambuStudio names the single `vt_tray` `255` (`DevFilaSystem::ParseVirtualTrayInfos`), and `AMSMaterialsSetting::save_pa_profile_selection`, `DevFilaSystem::GetTrayIndexMap` and `MachineObject::commnad_select_pa_calibration` carry that id to the wire. bambuddy (`BambuClient.extrusion_cali_sel`) sends `254`/`254` instead, and its changelog entry for bambuddy #1279 reports that selection succeeding on a P1S. We have no capture and have run neither on hardware; BambuStudio's form is followed.
    *   *Dual-Nozzle IDEX*: Ext-L requires `ams_id: 254` / `tray_id: 254`. Ext-R requires `ams_id: 255` / `tray_id: 255`.
        *   *Warning*: Failing to correctly target the `255` address for Ext-R on IDEX machines will mis-route the pressure advance profile to the left carriage (Ext-L) EEPROM, leaving the primary right carriage completely uncalibrated.

##### Virtual Slot Remapping on Single-Nozzle Platforms
Single-nozzle printers report `tray_now = 254` for the external spool on the telemetry channel. However, the slicer-facing configuration and `ams_mapping2` payload must always send `ams_id = 255` (VIRTUAL_TRAY_MAIN_ID) to identify the single external slot. Transmitting `254` during dispatch commands causes the printer's internal lookup to target physical AMS tray 0 instead of the external spool feed, producing a `"Failed to get AMS mapping table"` exception.

#### Filament Load & Unload Commands (ams_change_filament)
Filament loading and unloading sequences are triggered directly by publishing an `"ams_change_filament"` command payload to the request topic.

**`target` derivation (BUG-116)**, confirmed against BambuStudio's `command_ams_change_filament` (`DeviceManager.cpp`): `255` on unload; the `ams_id` itself for any AMS-HT/external-spool unit (`ams_id >= 16`, covers `128`-`135` and `254`/`255`); otherwise the flat global tray ID `(ams_id * 4) + slot_id` for a standard unit. `target` only coincidentally equals `slot_id` when `ams_id == 0` (example 1 below) — the earlier version of this doc generalized that coincidence into a wrong rule, and examples 2/3's `target` values below were wrong for the same reason (both should be `255`, the external-spool `ams_id`, not `slot_id`).

**`extruder_id` (optional): `0` = right/main, `1` = left/deputy.** BambuStudio's `MachineObject::command_ams_change_filament` takes it as an optional field and omits it unless a **Filament Track Switch** is fitted, and the omission is correct on any printer without one: each AMS is wired to exactly one hotend, and the firmware derives the target from that binding.

With an FTS fitted the situation inverts. Every AMS reports its extruder as "not fixed" (`0xE` in the `info` bitfield — see §5.1's `filament_switch_inlet` notes), each unit is plumbed into one of the switch's two inlets, and from there it can reach *either* hotend. The firmware then has nothing to derive from, and a **load** naming neither extruder is **discarded in silence**. On an H2C this shows as the load doing nothing, with no error and no HMS entry.

**Unloads never carry `extruder_id`**, with or without a switch. BambuStudio's unload paths call `command_ams_change_filament(false, ams_id, "255")` with no extruder (`StatusPanel::on_ams_unload`, `command_unload` in `AmsControlWeb/ViewModelActions.cpp`), and bambuddy's `ams_unload_filament` sends none.

**When a load must name its hotend.** BambuStudio's load paths (`StatusPanel::on_ams_load_curr`, `command_load`) ask for the hotend on every load, external spools included, whenever `DevFilaSwitch::IsInstalled()` is true. It refuses the load when `DevFilaSwitch::IsReady()` is false ("The Filament Track Switch has not been setup. Please setup on printer."):

- **Installed** is `print.aux` bit 29 (`DevFilaSwitch::ParseFilaSwitchInfo`, `DevFilaSwitch.cpp`). bambuddy instead treats the presence of `print.device.fila_switch` as installed; BambuStudio is authoritative.
- **Ready** means installed, and every AMS unit has a switcher position. `ParseAmsInfo` (`DevFilaSystem.cpp`) sets one only for a unit reporting extruder `0xE` with `bind_switch_in` `0` (In-B) or `1` (In-A). A unit with a fixed extruder or no `info` has none. An empty unit list is ready. bambuddy's `ready` (`api/routes/printers.py`, `printer_manager.py`) likewise requires an inlet binding for every AMS unit.

Omit the key entirely rather than sending a default when the target hotend is unknown; a wrong explicit value feeds the wrong nozzle. bambino's `Telemetry::load_extruder_requirement` applies the rule above, and `change_filament` refuses a load it would send without a needed `extruder_id`, or any load while the switch is not set up.

**Verification source:** BambuStudio's `DevFilaSwitch.cpp`, `DevFilaSystem.cpp` and the load/unload call sites above. bambuddy commit `9500c046` ("Ask which nozzle to feed when a Filament Track Switch is fitted"), whose `ams_load_filament` attaches `extruder_id` only when the caller supplies one, verified on an H2C-1 with AMS-A slot 3 across all four load/unload combinations.

##### 1. Load Filament from standard AMS Slot
Instructs the printer to heat the hotend and feed filament from the designated physical AMS tray to the toolhead.
```json
{
  "print": {
    "command": "ams_change_filament",
    "ams_id": 0,
    "slot_id": 1,
    "target": 1,
    "curr_temp": -1,
    "tar_temp": -1,
    "sequence_id": "40005"
  }
}
```

##### 2. Load Filament from External Spool (Single-Nozzle Platforms)
Instructs single-nozzle printers to load from the virtual external spool.
```json
{
  "print": {
    "command": "ams_change_filament",
    "ams_id": 255,
    "slot_id": 254,
    "target": 255,
    "curr_temp": -1,
    "tar_temp": -1,
    "sequence_id": "40006"
  }
}
```

##### 3. Load Filament from External Spool (Ext-R on Dual-Nozzle IDEX)
Instructs dual-nozzle IDEX printers to heat the designated nozzle carriage and target the right-hand external spool (slot index `0` of the `255` virtual unit).
```json
{
  "print": {
    "command": "ams_change_filament",
    "ams_id": 255,
    "slot_id": 0,
    "target": 255,
    "curr_temp": 215,
    "tar_temp": 215,
    "sequence_id": "40007"
  }
}
```

##### 4. Unload Filament
Initiates the filament cutting and physical extraction sequence, returning the active filament back to its originating feeder channel. The `ams_id` must target the absolute identifier of the physical unit currently in use, or `255` if retracting from an external spool.
```json
{
  "print": {
    "command": "ams_change_filament",
    "ams_id": 0,
    "slot_id": 255,
    "target": 255,
    "curr_temp": 210,
    "tar_temp": 210,
    "sequence_id": "40008"
  }
}
```

**A rack AMS slot is unloaded with `slot_id = 255 - slot`, not `255`.** BambuStudio's new web device page (`DeviceWeb/ViewModels/DevicePage/AmsFilamentHotend/PageFilament.cpp` `s_command_unload_filament`, and `ConnectedSlots/ViewModelActions.cpp` `command_unload_slot`) sends `ams_id` = the unit, `target: 255` and `slot_id: 255 - slot` for an AMS slot, keeping `255` only for an external spool. Its comment: plain `slot_id 255` "the N-series firmware reads as 'unload whatever is loaded'. A real AMS slot needs the 255-slot_id encoding so the right feeder retracts." bambuddy sends the same for the H3C's AMS 3H (`ams_id: 32`, `slot_id: 255 - k`; loading is `ams_id: 32, target: 32, slot_id: k`) and notes that the AMS 3H cannot rewind, so an unload ends with pulling the filament out by hand (`bambu_mqtt.py` `_rack_change_filament`). Which models besides the H3C need this encoding is not recorded.

**`temper_check` (optional, on `ams_change_filament` and `multi_slot_ams_change_filament`).** BambuStudio's `command_ams_change_filament` and `command_multi_slot_ams_change_filament` first run `check_chamber_soft_temp` on a load: the chamber temperature against the filament's softening temperature minus 5 °C, or 43 °C for an unknown filament. After the user confirms the warning, Studio re-sends with `"temper_check": false`; it only ever writes `false`, and omits the key otherwise. `DevNozzleRack::CtrlNozzleExchange` does the same when taking a hotend from the rack (`from >= 0x10`). The firmware side is described only by Studio's own comments. bambino: `AmsChangeFilamentRequest::without_temper_check`, `MultiSlotAmsChangeFilamentRequest::without_temper_check`. Wire framing unverified on hardware.

##### 5. Multi-Slot Load / Unload (`multi_slot_ams_change_filament`)
Acts on several slots in one command; BambuStudio uses it for a rack's "Unload All". Shape per `MachineObject::command_multi_slot_ams_change_filament` (`DeviceManager.cpp`):
```json
{
  "print": {
    "command": "multi_slot_ams_change_filament",
    "sequence_id": "40011",
    "is_load": false,
    "request_array": [
      {"ams_id": 32, "slot_id": 255},
      {"ams_id": 32, "slot_id": 254}
    ]
  }
}
```
*   **Encoding.** On a load each `slot_id` is the plain local slot. On an unload it is `255 - slot` for unit `0x20` (32, the AMS 3H) or `0x21` (33), and the plain `255` for any other unit. Unit `33` is the P3C's AMS 3P, a rack unit in Studio's encoding; bambino's `unload_rack_ams_slot` takes either rack unit.
*   **Single slot.** With one slot Studio falls back to `ams_change_filament` rather than sending this command; bambino's `unload_all_rack_ams_slots` does the same.
*   **H3C touchscreen variant.** bambuddy's `CAPTURED_UNLOAD_ALL` (`test_h3c_ams3h.py`), the printer's own Unload All captured on an H3C, adds `"soft_temp": 0` to every `request_array` entry and at the top level, and an explicit `"temper_check": true`. Studio sends neither `soft_temp` nor `temper_check: true`; bambino sends Studio's shape. Both agree on the command, `is_load`, `request_array` and the `255 - slot` encoding.
*   **Which slots.** bambuddy (`rack_loaded_slots`, `bambu_mqtt.py`) lists the AMS 3H slots whose tray `state` is `27`. Nothing shows the printer acks this command, so bambino does not treat it as ack-correlated. The AMS 3H cannot rewind, so the printer asks for a hand pull at the end (bambuddy `ams_unload_all`). Wire framing is unverified on hardware.
*   **Which AMS 3P slots.** Not the tray `state`: the AMS 3P reports low bits `27` on every slot, loaded or not (bambuddy `test_p3c_ams3p.py` `FRAME`: `283` loaded, `27` empty). A slot is in the hotend when a `device.nozzle.info[]` entry's `snow` equals `(33 << 8) | slot` (bambuddy `rack_slot_in_hotend`, tested on a P3C; see [REF-NOZZLE-KEYS] in `03_mqtt_telemetry.md`). bambino's `unload_all_rack_ams_slots` reads `NozzleInfo::current_ams_slot()` for unit `33` and the tray `state` for unit `32`, sending entries in ascending (unit, slot) order; one entry falls back to `ams_change_filament`.
*   **AMS 3P load needs a hand feed.** A load is accepted and the printer then asks for the filament to be fed in by hand: BambuStudio's `devAmsTypeUtil::CanAutoFeed` is false for `ZMULTI_B`, while bambuddy's `ams_load_filament` sends the load anyway (tested on a P3C). Either rack unit's unload ends with a hand pull.

**AMS 3H tray `state`.** In the same H3C capture, `27` means the filament is in the hotend and `26` a spool held at the AMS inlet (bambuddy `_RACK_TRAY_IN_HOTEND`, `rack_loaded_slots`). ha-bambulab's `MOCK-H3C.json` reports `283` on loaded trays. Inferred, not verified: `283` is `0x100 | 27`, and BambuStudio reads bits 5-7 as `remain_fetch_status` (`ParseAmsTrayInfo`, `DevFilaSystem.cpp`), so the low five bits (`state & 0x1F`) carry the filament position. bambino compares `state & 0x1F == 27`; bambuddy's exact `== 27` would miss `283`.

---

### 5.4 Dry-Chamber Operations [REF-AMS-DRYER]

Supported AMS units (AMS 2 Pro and AMS-HT) feature built-in heaters and air-recirculation systems to perform in-enclosure filament drying. Operations are initiated by publishing an `ams_filament_drying` payload to the request topic.

**BUG-118**: the field set and shapes below were rewritten to match the real wire protocol — confirmed against BambuStudio's `DevDryer::CtrlStartDrying`/`CtrlStopDrying` (`DevDryer.cpp`, the sole outbound `ams_filament_drying` constructor in the tree; they replaced `DevFilaSystem::CtrlAmsStartDryingHour`/`CtrlAmsStopDrying` in `DevFilaSystemCtrl.cpp` with the same AMS wire shape) and independently corroborated by bambuddy's `send_drying_command` (`bambu_mqtt.py`). The earlier version of this doc used `dry_temp`/`dry_time` (minutes) and omitted `humidity`/`cooling_temp`/`close_power_conflict` entirely — none of that matched either source.

**P1-connected AMS is remote-control-blind for drying**: on a P1P/P1S host, the printer's firmware accepts `ams_filament_drying` and acks `result: success`, then silently discards it — no heater/fan activation, `dry_status` telemetry stays `0`. This is documented in Bambu's own P1 manual ("P1S connected AMS drying functions may only be controlled from the P1S screen") and confirmed independently by bambuddy (`fix(drying)`, #2533) and by direct hardware testing against this crate's own drying builder (`PrinterClient::dry(..).send()`)/CLI (`ams dry`) against a P1S — command published successfully, `dry_status` never left `0`. `ModelQuirks::supports_ams_remote_drying()` reports this; `DryingCycle::send()` returns `Error::ModelMismatch` on P1 rather than dispatching a command the firmware will accept-then-drop.

```json
{
  "print": {
    "command": "ams_filament_drying",
    "ams_id": 128,
    "zone_id": 0,
    "mode": 1,
    "filament": "PA-CF",
    "temp": 55,
    "duration": 8,
    "humidity": 0,
    "rotate_tray": true,
    "cooling_temp": 20,
    "close_power_conflict": false,
    "sequence_id": "40004"
  }
}
```

**`zone_id` is now always sent on a start.** BambuStudio's `DevDryer::CtrlStartDrying` writes `zone_id` on every start, passing `zone_id.value_or(0)` to `DevDryer::FillCommandTarget`; its caller (`AMSDryControl.cpp` `start_sending_drying_command`) passes the unit's drying zone, if any. For an AMS 3H the zone must be one that can dry (see "Zones" in §5.1). Whether AMS 2 Pro or AMS-HT firmware reads `zone_id` at all is not recorded. The stop command carries no `zone_id`. **`cooling_temp` is the filament's softening temperature.** BambuStudio's `start_sending_drying_command` sets it from the tray filament's drying preset, `filament_dev_drying_softening_temperature` for the unit's model, defaulting to `50` when no preset is found, for every unit type. bambuddy does the same for an AMS 3H (`bambu_mqtt.py` `ams3h_drying_cooling_temp`) but still sends `20` for other units, the value in the example above.

**`close_power_conflict` is always sent as `false`, and bambino offers no way to set it.** Every upstream sends a constant `false`: BambuStudio (`DevDryingSettings::close_power_conflict` in `DevDryer.h`, which nothing sets), bambuddy (`send_drying_command`), ha-bambulab (`pybambu/commands.py`) and bambu-printer-manager (`bambucommands.py`). What `true` does is unknown; open-bamboo-networking's notes describe it only as "accept power conflict". If it skips the firmware's insufficient-power check (`dry_sf_reason` `1`), it could overload the supply. Expose it only with evidence of what the firmware does with `true`, not because the field exists upstream.

**Drying presets per unit.** Each `fdm_filament_<type>.json` in BambuStudio's `resources/profiles/BBL/filament/` carries them, laid out as `DevUtilBackend.cpp` reads them. `filament_dev_ams_drying_temperature` and `filament_dev_ams_drying_time` (hours) have eight positions: `0`-`3` are AMS 2 Pro idle, AMS-HT idle, AMS 2 Pro printing, AMS-HT printing; `4`/`5` AMS 3H idle/printing; `6`/`7` AMS 3P idle/printing. `filament_dev_drying_softening_temperature` and `filament_dev_ams_drying_heat_distortion_temperature` have one value per unit (AMS 2 Pro, AMS-HT, AMS 3H, AMS 3P). `filament_dev_ams_drying_ams_limitations` names the units that dry a material completely, as `"0"` AMS 2 Pro, `"1"` AMS-HT, `"2"` AMS 3H, `"3"` AMS 3P. The AMS 3P values apply to the `ht` module below (`DevDryer::GetFormType`). `DryingMaterial` (`src/types/drying.rs`) transcribes them.

#### Optional `ht` Drying Module (P3C)

The P3C (`N11`) can carry an optional drying module that is not part of an AMS. Bambu Lab's P3C spec sheet agrees that drying is optional, and gives the AMS 3P a 75 °C maximum and a drying capacity of 2 spools, matching the profile below. Everything else here is from BambuStudio alone (`DeviceCore/DevDryer.cpp` and `DevDryer.h`); neither bambuddy nor ha-bambulab records it, and no capture exists, so none of it is verified on hardware.

*   **Profile.** `s_module_profiles` has one entry, `{DevHtDryerModule::ID, "N11", ZMULTI_B, {1, 3}, 7, ZMULTI_B, 45, 75, HT_MODULE}`: the module dries host slots `1` and `3` of a 7-slot `ZMULTI_B` host (the AMS 3P, §5.1) between 45 and 75 °C. The host's other slots form an ambient zone that does not dry.
*   **Presence.** The module is online while `print.device.ht` is an object (`DevDryerMgr::ParseV1_0`) and is dropped when the object is absent from a push that carries `device`.
*   **Telemetry (`print.device.ht`).** `DevHtDryerModule::ParseV1_0` reads each number as a JSON number or a decimal string (`parse_number`):

    | Key | Meaning |
    | :--- | :--- |
    | `temp_cur`, `temp_tar` | Current and target temperature, °C |
    | `humidity_level`, `humidity_raw` | Humidity level, and relative humidity in percent |
    | `total_time`, `remain_time` | Cycle length and time left, minutes (Studio derives the hours as `(total_time + 30) / 60`) |
    | `state` | Packed word: bits 0-1 equal to `1` = power adapter connected; bits 2-5 = `dry_status`; bit 6 = damper open; bits 7-8 = `dry_sub_status` |
    | `forbid_reason` | List of `DevAms::CannotDryReason` codes, as `dry_sf_reason` above |
    | `filament` | Filament type being dried |

    The `dry_status` and `dry_sub_status` codes are the AMS ones (`AmsDryStatus`, `AmsDrySubStatus`). This crate decodes the object as `HtDryerTelemetry` (`src/types/telemetry/device.rs`, `DeviceTelemetry::ht`).
*   **Command target.** The module is driven by the same `ams_filament_drying` command. `DevDryer::FillCommandTarget` sets `ams_id` to the module's host AMS (`0` when no host is bound) and, when the dryer is the module, writes `zone_id` as `0` whatever the caller passed (`m_module ? 0 : *zone_id`) and adds `"is_ht": 1`. `CtrlStartDrying` passes a zone, so a start carries `zone_id: 0`; `CtrlStopDrying` passes none, so a stop carries `is_ht: 1` and no `zone_id`. This crate builds them with `AmsFilamentDryingRequest::start_on_ht_module` and `stop_on_ht_module`. The P3C's host is the AMS 3P, unit `33`; the caller supplies `ams_id`.
*   **Firmware version.** The module reports in `get_version` under the module name `ht` (`DevFirmwareVersionInfo::isDryingModule` in `DevFirmware.h` accepts `ht` and `ht/...`; `MachineObject::store_version_info` files it separately).

#### Dryer State Machine & Safety Interlocks
*   **Heater Enablement**: The heater cannot be activated if any slot in the target unit reports a physical status code of `11` (Loaded). Filament must be fully retracted.
*   **`dry_sf_reason` Codes**: an array of independent integer reason codes explaining why a drying cycle will not or did not start. **Not a bitmask** — this doc previously described it as one and listed only codes `1` and `8`, whose reading as bit positions was a coincidence. It is an enumerated code list, which is why this crate parses it as `Option<Vec<i32>>` (`src/types/telemetry/ams.rs`, decoded by `AmsUnit::dry_block_reasons`). BambuStudio's `DevAms::CannotDryReason` (`DevFilaSystem.h`) is the authoritative enumeration and has eleven members; bambuddy's `DRY_SF_REASON_MESSAGES` (`backend/app/services/drying_preflight.py`) agrees on `0`-`8` and omits `9` and `10`:

    | Code | Meaning | Clears |
    | :--- | :--- | :--- |
    | `0` | Printer is busy | on its own |
    | `1` | Insufficient power: too many AMS drying, or external PSU required | **user** (power) |
    | `2` | AMS is busy | on its own |
    | `3` | Filament is at the AMS outlet, retract it first | **user** (retract) |
    | `4` | AMS is already starting a drying cycle | on its own |
    | `5` | Not supported in 2D mode | on its own |
    | `6` | AMS is already drying | on its own |
    | `7` | AMS firmware is upgrading | on its own |
    | `8` | Plug in the external AMS power adapter to start drying | **user** (power) |
    | `9` | A drying cycle is being ended (BambuStudio `ClosingAmsDrying`, shown as "System is busy", wait a few seconds) | on its own |
    | `10` | Filament is at the AMS outlet and must be unloaded manually (BambuStudio `FilamentAtAmsOutletManualUnload`) | **user** (manual unload) |

    The "Clears" column is bambuddy's own split (`POWER_REASON_CODES = {1, 8}`, `RETRACT_REASON_CODE = 3`, everything else transient), extended to `10`, which BambuStudio words as requiring a manual unload (`AMSDryControl.cpp`). The split is the part that matters to a consumer: it decides between "retry in a moment" and "surface a message and stop". bambuddy also picks a single `primary_reason_code` to display when the firmware sets several at once.

    **A start sent while the unit lists a reason is ignored without an error.** That is bambuddy's finding (its #971): its start route and its scheduler refuse beforehand. BambuStudio's dialog replaces the controls with the reasons, except for `6` alone (`AMSDryCtrWin::update_state`). `DryingCycle::send()` returns `Error::DryingBlocked`. How to read the reasons after a start is in `03_mqtt_telemetry.md`, "Reading the Result of a Drying Start".
*   **Drying telemetry is capability-gated upstream.** BambuStudio reads `dry_status`, both dry-fan statuses, `dry_sub_status` and the whole `dry_setting` block only when the printer's own `is_support_remote_dry` bit is set (`DevFilaSystem.cpp`), and ha-bambulab restricts `dry_setting` to the P2 series and H2C (`Features.AMS_DRYING_SETTINGS`, `pybambu/models.py`). This crate parses them unconditionally as `Option`, which is the right shape — but a consumer must not expect them to be present on an X1 or P1.
*   **Remote-drying firmware thresholds.** Whether `ams_filament_drying` is honored over MQTT depends on the host printer and its firmware (`ModelQuirks::ams_remote_drying_support`). Drying *while a print runs* is a separate, narrower capability with its own list (`ModelQuirks::ams_drying_while_printing_support`); the firmware lowers the drying temperature below the printed filament's softening point during a print (the vendor guide's examples: PETG dried while printing PLA clamps to 45 °C, ABS while printing PETG to 55 °C). This crate documents that clamp and does not reimplement it.

    | Model | Idle remote drying | Drying while printing | Source |
    | :--- | :--- | :--- | :--- |
    | H2D | `01.03.00.00` (2026-03-03) | `01.03.00.00` | H2D firmware release history; drying guide |
    | H2D Pro | `01.02.00.00` (2026-04-27) | `01.02.00.00` | H2D Pro firmware release history |
    | H2S | `01.02.00.00` (2026-03-31) | `01.02.00.00` | H2S firmware release history; drying guide |
    | H2C | `01.02.00.00` (2026-06-01) | `01.02.00.00` | H2C firmware release history |
    | P2S | `01.02.00.00` (2026-04-09) | `01.02.00.00` | P2S firmware release history; drying guide |
    | X2D | `01.01.00.00` (2026-04-14, earliest release) | `01.01.00.00` | X2D firmware release history; drying guide |
    | A2L | `01.01.00.00` (2026-06-01, earliest release) | `01.01.00.00` | A2L firmware release history; drying guide |
    | H3C | `01.01.03.00` | `01.01.03.00` | drying guide (updated 2026-12-28); H3C firmware release history |
    | P3C | `01.01.00.00` (2026-11-24) | `01.01.00.00` | P3C firmware release history; drying guide |
    | X1, X1C | never | never | drying guide: "P1S/P1P/X1C/A1/A1mini are not supported yet"; X1 `01.09.00.00` is screen-only, and no release through `01.12.01.00` (2026-10-21) mentions remote drying; the X1 shares the X1C's firmware line |
    | P1P / P1S | never | never | P1 `01.08.00.00` is screen-only; drying guide |
    | A1 / A1 Mini | never | never | drying guide |
    | X1E | not stated — allowed | not stated — denied | no entry in any X1E release through `01.03.01.00` (2026-10-21) |

    **The H3C's number may be too high for its built-in AMS 3H.** The release notes for `01.01.03.00` announce drying for *auxiliary* AMS units connected through PrintTool 1, and no source says when the AMS 3H's remote drying began. A reported `fun2` bit 5 overrides the version for idle drying, and ha-bambulab's `MOCK-H3C.json` has it set.

    Firmware release histories live at `https://wiki.bambulab.com/en/<model>/manual/<model>-firmware-release-history`, with exceptions: H2D Pro, H3C and P3C use `<model>/manual/firmware-release-history` (`h2d-pro`, `h3c`, `p3c`), and X1/X1C and X1E live under `x1/manual/` as `X1-X1C-firmware-release-history` and `X1E-firmware-release-history`. The drying guide is the wiki page *Filament drying guide for AMS 2 Pro and AMS HT*; its two minimum-firmware lists ("Drying Workflow on Bambu Studio" and "Introduction to Simultaneous Drying and Printing Function") omit H2C and H2D Pro, whose own release notes announce both features — the per-model notes are more specific and more recent.

    **Source order for a firmware threshold**, strongest first: (1) the model's firmware release history, (2) a Bambu feature wiki page with a minimum-firmware table, (3) BambuStudio release notes, (4) BambuStudio and bambuddy source agreeing, (5) a single upstream table. Numbers that failed this check, recorded so they are not reintroduced:

    - `01.02.30.00` (H2D) — BambuStudio 2.5.0's release-note minimum for drying *while printing*; absent from the H2D release history (`01.02.10.00` is followed by `01.03.00.00`). bambuddy's `_DRYING_MIN_FIRMWARE` filed it as the idle threshold.
    - `01.09.00.00` (X1/X1C) — the X1's AMS 2 Pro/HT support release, whose only drying line is "starting the filament drying operation from the printer's screen" — the same sentence P1 `01.08.00.00` carries. bambuddy's `_DRYING_MIN_FIRMWARE` read it as remote drying.
    - `01.11.02.00` (X1C) — bambuddy's `_DRY_WHILE_PRINTING_MIN_FIRMWARE`; that release has no drying entry and the drying guide names the X1C as unsupported.
    - `01.08.50.18` (X1) — ha-bambulab's `Features.AMS_DRYING`; a beta build absent from the public history. A `.50.` segment marks one.
    - `01.01.40.00` (H2S) — BambuStudio 2.5.3's notes; the H2S release history and the drying guide both say `01.02.00.00`.
*   **Dry Duration Unit (`duration`)**: The command's `duration` parameter specifies the drying duration and is expressed in **hours** (e.g., an 8-hour cycle is serialized as `8`) — distinct from the *telemetry* `dry_time` field described below, which counts down in minutes. BambuStudio accepts 1 to 72 hours for every unit and material, and disables its start flow outside that (`AMS_DRY_MIN_HOUR`, `AMS_DRY_MAX_HOUR`, `AMSDryCtrWin::update_normal_description` in `AMSDryControl.cpp`); the maximum was 24 until 2026-10-31 (BambuStudio commit `aad75dc3`). bambino refuses the same values (`AmsUnitModel::DRY_DURATION_HOURS_RANGE`). What the firmware does with a value outside the range is not known.

##### Telemetry Edge-Triggering and Omitted Fields Quirk
Drying completion is monitored by tracking the falling edge of the `dry_time` parameter (transitioning from a positive integer value representing remaining minutes down to `0`). However, standard status payloads emitted outside of an active drying cycle or during incremental tray updates frequently omit the `dry_time` key entirely. Telemetry parsers must evaluate transitions strictly when `dry_time` is explicitly present in the JSON payload; treating a missing key as a literal `0` value will trigger false "drying complete" events.

A present `0` is not always completion either. Two further rules:

*   **A falling edge counts only when `dry_status` is idle or absent.** Between the command ack and the countdown settling, the firmware published a transient `0` while the unit was still in its Checking phase: `720 → 0 → 719`, one minute into a 12-hour cycle. bambuddy ignores a `0` while `dry_status` is 1, 2 or 3 (Checking, Drying, Cooling: `ACTIVE_DRY_STATUSES`) and lets the edge through when `dry_status` is absent, so a firmware that never reports one still ends its cycles. A client ignoring such a `0` must keep the last non-zero value, so the push that really ends the cycle still sees a falling edge.
*   **A `0` on the first report after the printer was out of sight may be a cut-off cycle.** After a power loss the first report reads `dry_time` `0`. bambuddy treats that first post-gap `0` as cut off, not finished, when the remaining countdown could not have run out during the gap (with `_UNSEEN_DRY_END_SLACK_MINUTES` = 2 minutes of slack for the report interval), or when bambuddy itself switched the printer's smart plug off and the connection then dropped. Otherwise the cycle may have ended while unseen and counts as finished.

*(Verification source: bambuddy `bambu_mqtt.py` `_handle_ams_data` and `_dry_end_was_cut_off`, issues #2759 and #3662; one observation each, bambuddy only.)*

##### An Accepted Drying Command Is Not Proof of a Running Cycle
A positive `dry_time` does not by itself mean the unit is drying. A live cycle's `dry_time` ticks down once per minute. On an H2D mid-print with two AMS-HT units already drying, a third unit accepted the drying command, but its `dry_time` stayed frozen at the full duration, `dry_status` never went active, and it never heated. Treat a `dry_time` that has not changed for a couple of minutes, with no active `dry_status` phase, as a cycle that is not running. The printer also never echoes the target temperature or duration back, so a client that wants to show them must remember what it sent. *(Verification source: bambuddy `ams_drying.py` `DRY_COUNTDOWN_STALL_SECONDS` and `bambu_mqtt.py`, issue #3096; single observation.)*

### 5.5 Refill Groups [REF-AMS-REFILL]

A refill group is a chain of AMS slots holding the same filament: when the head runs out, the printer carries on from the next. This is the group view of AMS Filament Backup (`print_option` `auto_refill`, see `03_mqtt_telemetry.md`). Newer firmware reports the chains in `print.RefillInfo` and takes edits through the `refill` command.

**Single-source, and unverified on hardware.** Everything below is BambuStudio's account (`DeviceCore/DevFilaAutoRefillMgr.cpp`, `DevFilaAutoRefillMgr.h`, `DevFilaAutoRefillMgrCtrl.cpp`, `DevFilaAutoRefillEdit.h`, `DevCtrlToken.cpp`; `DeviceManager.cpp` `parse_new_info` and `parse_json` for the gates and the reply routing). bambuddy has no refill code. ha-bambulab does not read the key, but its `MOCK-H3C.json` and `MOCK-P3C.json` carry `"RefillInfo": []` inside `print`, next to `fun2` `19F833B7F` (bits 25 and 26 set). That is the only capture: no populated `RefillInfo`, no `refill` request and no reply exists.

*   **Gates.** `fun2` bit `25` selects the `RefillInfo` protocol (`RefillVersion::RefillInfo`; clear means the older `filam_bak` mask per extruder). Bit `26` allows manual editing. BambuStudio's `IsSupportManualEdit()` is both together, and every `refill` command it sends, queries included, sits behind it, so this crate gates the same way (`Capabilities::refill_manual_edit_support`; bit 25 alone is `Capabilities::refill_info_support`). Neither bit is reported on P1 and A1, so both read "assumed off" there.

*   **Slot encoding.** `pos = (ams_id << 8) | slot_id` in the command (`encode_slot_pos`) and in `RefillInfo` (`parse_refill_slot`: `ams_id = (pos >> 8) & 0xff`, `slot_id = pos & 0xff`). An external spool holder is `(ams_id, 0)` (`sGetRefillIndexMap`). BambuStudio's id for an AMS Lite on an A2L in `pos` is not stated anywhere read; this crate sends the physical `16` as it does for every per-unit command and normalizes it to `6` on decode. That choice is inferred.

*   **`print.RefillInfo`** is an array of groups. A push that carries the key **replaces** the whole list (`ParseRefillInfo` rebuilds it from nothing; a non-array value clears it); a push without the key leaves it alone. Elements that are not objects are skipped, and every field below degrades to absent on the wrong type.

    | Key | Type | Meaning |
    | :--- | :--- | :--- |
    | `chain_fila` | string | Filament id the chain is for. |
    | `tag` | string | The printer's identity for the chain, e.g. `GFA00_2_1_C12E1FFF_H_0.4` (BambuStudio's header comment); the `group_tag` a reset takes. |
    | `color.col` | string array | Colours. |
    | `color.ctype` | integer | Colour type; BambuStudio ignores one outside its own range. |
    | `nozzle.dia` | number | Nozzle diameter in hundredths of a millimetre (divided by 100). |
    | `nozzle.vol` | string | Flow type letter `S`, `H`, `U`, `T` or `E`; anything else reads as absent. |
    | `spool[].pos` | number | Packed slot. An entry without one is skipped. |
    | `spool[].ext` | integer | `0` the printer linked it, `1` a user added it. |

    No field marks the head. BambuStudio creates a group with its first slot as the head and lists slots in order, so the first `spool` entry is read as the head here; that is inferred.

*   **The command.** `print` command `refill`, `sequence_id` a string, `version` `0` except for the one-shot edit, and an integer `refill_command`:

    | `refill_command` | Name | Extra fields |
    | :--- | :--- | :--- |
    | `1` | Reset | `group_tag` (string). BambuStudio's comment: drops the manually added members only. |
    | `3` | Edit | `pos`, `to_pos` (packed slots), `as_head` (bool). |
    | `5` | Query | none; which slots may start a group. |
    | `6` | QueryNext | `to_pos`; which slots may still join once that one is picked. |

    Edit conventions (`DevFilaAutoRefillMgr`): `pos == to_pos` with `as_head` opens a chain on that slot (`CtrlCreateGroup`); `pos == to_pos` without it unlinks the slot (`CtrlRemove`); `as_head` false with two slots appends `to_pos` after `pos` (`CtrlPushBack`); a move relinks `pos` onto `to_pos`, as head if asked. **Edit by queue** (BambuStudio's spelling) is the same command with `version` `1`, `refill_command` `3`, the head in `to_pos` and every other member in a `pos` array; it creates a whole group in one shot and carries no `as_head`.

*   **The reply** echoes `command` (`refill`), `sequence_id` and `refill_command`, and carries an **integer** `result`, not `"success"`. BambuStudio matches a reply to its request by `sequence_id` alone (`DevCtrlToken::MatchesReply`, which reads the id as a string or an integer); a query reply is also required to name `refill_command` `5` or `6`. Codes (`DevFilaRefillParseAckResult`; any other value is unknown):

    | `result` | Meaning |
    | :--- | :--- |
    | `0` | Success. |
    | `1` | Success with warning. |
    | `-1` | Request parse failed. |
    | `-2` | Auto-refill switch is off. |
    | `-3` | Invalid `pos`, `to_pos` or `group_tag`. |
    | `-4` | Slot cannot be operated. |
    | `-5` | Slot is empty. |
    | `-6` | Failed to configure the group head or target chain. |

    A query reply adds `blocked`: an array of `{pos, block}` (integers). A slot absent from it is available. `block` codes (`DevFilaRefillBlockCode`), with `0` available: `1` empty slot, `2` invalid feed channel, `3` toolhead disconnected, `4` toolhead is not a nozzle, `5` tool-rack slot not calibrated, `6` filament not loaded to the extruder, `7` hidden by nozzle exclusion, `8` filament identity unavailable, `9` already in another chain, `10` auto-assigned to another chain, `20` source filament tag unknown, `21` duplicate target position, `22` nozzle diameter mismatch, `23` nozzle flow mismatch, `24` custom filament not found, `25` filament category mismatch, `26` support property mismatch, `27` nozzle not calibrated, `28` filament subtype mismatch, `29` visible layer lines, `30` nozzle info unknown. `27` to `29` are warnings (the slot may be used after confirming); every other non-zero code disables the slot. One slot can be reported under several codes.

*   **In this crate.** `RefillRequest` (`src/mqtt/commands/ams.rs`) builds each shape; the `PrinterClient::refill_*` methods (`src/client/refill.rs`) wait for the reply by `sequence_id`, return `RefillResult` or `RefillQueryResult`, and turn a negative `result` into an error naming the code. The command is not in `ACK_CORRELATED_COMMANDS`: no ack evidence exists, and the generic echo verdict reads a `result` only when it is a string, so it would report an integer one as "no verdict". `PrinterClient::refill_info()` caches `print.RefillInfo`.
