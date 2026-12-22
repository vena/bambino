---
paths:
  - "src/ams/**"
  - "src/client/ams.rs"
  - "src/client/drying.rs"
  - "src/mqtt/commands/ams.rs"
  - "src/mqtt/commands/print_job.rs"
  - "src/diagnostics/kprofile.rs"
  - "src/types/telemetry/ams.rs"
  - "src/types/telemetry/device.rs"
  - "src/bin/bambino-cli/control.rs"
---

An AMS Lite attached to an A2L printer is the one AMS unit outside the `0..=3` / `128..=135` / `254..=255` id blocks. Anything that validates, ranges over, matches on, or derives arithmetic from an `ams_id`, `tray_id` or global tray index must handle it. Missed five times so far (#193, #221, #258, #259, #271), each in a layer the previous fix didn't touch.

- **Name the pairing, not a product.** A2L is a printer; AMS Lite is an AMS unit. Write "AMS Lite on an A2L" / "A2L-attached AMS Lite", never "A2L AMS Lite" or "A2L Lite" — there is no such product, and the same unit takes id 0 on an A1. The shorthand comes from bambuddy's `A2L_LITE_*` constants and "A2L AMS-Lite" comments; it spread through issue titles that later sessions copied. Don't reuse upstream identifiers as prose.
- **Two spellings.** The wire carries physical id `16` (`AMS_LITE_ON_A2L_PHYSICAL_ID`) with a **local** `0..=3` slot, confirmed from the firmware's own `ams_mapping2` (bambuddy's `a2l_lite_wire_ids` docstring, `bambu_mqtt.py`). Telemetry ingest normalizes it to `6` (`AMS_LITE_ON_A2L_NORMALIZED_ID`, `normalize_ams_unit_id`), so the crate's internal spelling is `6`.
- **Every id predicate lives in `src/ams/ids.rs`** (`is_ams_lite_on_a2l_id`, `is_bus_unit_id`, `is_valid_ams_id`, `is_unit_slot`, `wire_ams_id`, `normalize_ams_unit_id`, the id constants). Use them; don't spell an id range inline.
- **Client methods accept both** spellings and translate to `16` at dispatch with `wire_ams_id`. A lookup against cached telemetry normalizes first (`ams_unit_model`). Raw `*Request::new` builders take the wire form as given.
- **Global tray id is `24..=27`**, i.e. `resolve_global_tray_id` on the normalized id 6, from BambuStudio's `GetTrayIndexMap` (`DevFilaSystem.cpp`), whose `AMS_LITE_MIXED` branch is `24 + slot` (`AMS_LITE_MIXED_TRAY_INDEX_OFFSET`, `DevDefs.h`), which fills `extrusion_cali_sel`'s `tray_id` (`select_k_profile` derives it from unit + local slot). bambuddy's `64..=67` is its own unconfirmed extrapolation — don't adopt it.
- **BambuStudio has three tray-index formulas; don't mix them up** (settled in #210, re-derived by mistake since). `GetTrayIndexMap` (calibration, AMS settings): AMS-HT = `ams_id` (128-135). `ams_filament_mapping` (flat `ams_mapping`): also 128-135. `DevAms::GetTrayId`: AMS-HT = `16 + (ams_id - 128)`, but only as the `tray_exist_bits` bit index. bambuddy's calibration code disagrees with itself on AMS-HT (local slot in `extrusion_cali_sel`, `(ams_id-128)*4 + slot` in `extrusion_cali_set`); BambuStudio wins.
- **Flat `ams_mapping` channel is the bare local slot**, not a global id (`src/ams/mapping.rs`). The upstreams disagree, and this has been re-argued in #193 and #808; **don't change it, or file it again, on upstream source alone** (owner decision, #808).
  - bambuddy sends the local slot, from one capture of the firmware's own mapping (flat `[1]` with `{ams_id: 16, slot_id: 1}`).
  - BambuStudio's source builds `24 + slot` (`_parse_tray_info`, `DevMapping.cpp`), and ha-bambulab PR #2543 shows `[26, 24]` for slots 2 and 0 on a real A2L, but from a cloud job.
  - **Cloud jobs are not evidence here, even one started from a slicer.** The cloud publishes its own `project_file`, and its flat values can differ from BambuStudio's: an AMS-HT on unit 128 arrives as `16` (ha-bambulab PRs #2068, #2213), where BambuStudio's source builds `128`. That matches the `DevAms::GetTrayId` numbering, which gives this unit `24 + slot`, so a cloud `[26, 27]` says nothing about LAN.
  - Both clients send the same `ams_mapping2`, which the firmware may be using instead (inferred).
  - We own no A2L, so the evidence has to come from outside: someone's capture of a `project_file` BambuStudio sent to an A2L over LAN, or a report of a LAN print that fails or feeds the wrong slot with the local value.
- **`ams_change_filament` `target` is `16`**, via BambuStudio's `ams_id >= 16 → target = ams_id` branch (`MachineObject::command_ams_change_filament`, `DeviceManager.cpp`).
- `test_ams_commands_address_ams_lite_on_a2l` (`tests/integration/client_negative_test.rs`) drives every public `ams_id`-taking client entry point with **both** spellings (`AMS_LITE_ON_A2L_IDS`) and asserts the wire `16` — add any new one inside that loop, with its matching broker read, not as a single-spelling call. `k_profile_scope` reads cached telemetry rather than the broker, so it is covered separately in `tests/integration/client_k_profile_scope_test.rs`.
- Unrelated `>= 16` checks exist (e.g. nozzle ids in `bin/bambino-cli/monitor/dashboard.rs`); confirm the id space before treating one as a hit.
