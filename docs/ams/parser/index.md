*[bambino](../../index.md) / [ams](../index.md) / [parser](index.md)*

---

# Module `parser`

# AMS Telemetry & Bitmask Parser

Implements low-level bitwise operations and sanitization logic for parsing
Bambu Lab AMS telemetry reports [REF-AMS-DECODE]. This includes checking spool
presence via hex bitmasks, managing power-down state anomalies, cleansing stale
tray data, and calculating global indexes.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`clean_stale_tray_data`](#clean-stale-tray-data) | fn | Explicitly sanitizes and nullifies telemetry fields when a physical slot becomes empty. |
| [`evaluate_spool_presence`](#evaluate-spool-presence) | fn | Evaluates if a physical spool is present in a specific standard AMS slot. |
| [`resolve_global_tray_id`](#resolve-global-tray-id) | fn | Computes the unique global channel identifier for a given expansion unit and local tray. |
| [`resolve_global_tray_id_for`](#resolve-global-tray-id-for) | fn | Resolves a global tray id as [`resolve_global_tray_id`](#resolve-global-tray-id) does, but accepts the external inputs `quirks` reports. |
| [`resolve_printing_global_id`](#resolve-printing-global-id) | fn | Resolves the currently printing tray's global ID via `tray_now` + an `ams_extruder_map` inversion, accounting for IDEX map translations. |
| [`slot_label`](#slot-label) | fn | BambuStudio's short label for a slot or external spool, such as `"A1"`, `"HT-A"` or `"Ext-R"`. |

## Functions

### `clean_stale_tray_data`

```rust
fn clean_stale_tray_data(tray: &mut crate::types::AmsTray, ams_id: u8)
```

**Types:** [`AmsTray`](../../types/telemetry/ams/index.md#amstray)

Explicitly sanitizes and nullifies telemetry fields when a physical slot becomes empty.

**Incremental Telemetry Update Slot Cleansing Rules [REF-AMS-DECODE]:**
To save network bandwidth, the printer's incremental telemetry pushes omit configuration
parameters (like `tray_type` or `tray_color`) when a spool is extracted. Without active
cleanup on the client side, standard parsers would preserve the material properties of the
previously loaded spool indefinitely.

This routine inspects the tray's state — 9 (`AMS_TRAY_STATE_EMPTY`) meaning Empty/Absent and
10 (`AMS_TRAY_STATE_SPOOL_NOT_FED`) meaning a spool is physically present but not yet fed to
the extruder, both treated as absent-equivalent for stale-data cleansing (verified
against pybambu/Bambuddy — see `AMS_TRAY_STATE_SPOOL_NOT_FED`'s doc comment) — and clears all
stale config keys if either applies. Treats an explicit empty `tray_type` string as a
clearing signal too — but an *absent* `tray_type` (the common incremental-update case,
e.g. a `state: 11` update that simply doesn't repeat `tray_type`) is not, by itself, a
clearing signal. Confirmed against `reference/05_materials_ams.md`'s
Bambuddy cross-check (`on_ams_change`'s `loaded = cur_state == 11 or (cur_state not in
(9, 10) and cur_type.strip())`): state 11 is unconditionally treated as loaded regardless
of whether `tray_type` was repeated in that update, so clearing on absence alone would
wipe a currently-printing tray's material data.

`ams_id` gates the state heuristic: on AMS-HT units (`ams_id` 128-135), a partial
power-on frame reports its *loaded* tray as state 9 — the opposite of its meaning on a
standard 4-slot AMS — and its state field is firmware-variant, so neither state 9 nor
state 10 is treated as a clearing signal for HT units. Independently corroborated by
Bambuddy's incremental-merge handler, which skips the same heuristic for `ams_id >= 128`
after a live H2D Pro wiped an HT spool on every power-on (their issue #2594); the
exception is recorded in `reference/05_materials_ams.md`, which also explains why
`AMS_TRAY_STATE_POWER_OFF` (0) is deliberately *not* gated the same way.

A tray whose update carries **no `state` field at all** is treated as absent only when it
also carries no filament metadata. Some firmware reports a fully populated tray without a
`state` key, and an omitted field is not a report of emptiness — see the inline note on the
`has_filament_metadata` check below.

### `evaluate_spool_presence`

```rust
fn evaluate_spool_presence(tray_exist_bits: &str, ams_id: u8, tray_id: u8, power_on_flag: bool) -> Option<bool>
```

Evaluates if a physical spool is present in a specific standard AMS slot.

Standard AMS units contain up to 4 slots. The physical presence is tracked via
a hexadecimal bitmask string (`tray_exist_bits`).

**The Printer-Shutdown Telemetry Exception [REF-AMS-DECODE]:**
During printer shutdown sequences, the firmware often emits a final status packet
where `tray_exist_bits` is `0` and `power_on_flag` is `false`. To prevent downstream
observers from falsely reporting a cascade of physical "spool removed" events,
this evaluator returns `None` strictly when both conditions are met. If `power_on_flag`
is `false` but the parsed bitmask is non-zero, this represents a valid offline state
and is processed normally.

**AMS-HT units (IDs 128-135) do participate in `tray_exist_bits`, at a fixed offset**
— BambuStudio's `DevAms::GetTrayId` (`DevFilaSystem.cpp`, `GetTrayId`'s N3S
branch) computes the bit index as `16 + (ams_id - 128) + slot_id`, confirmed independently
in OrcaSlicer with an equivalent formula. This reopens and reverses the earlier "AMS-HT
doesn't participate" conclusion, which was based on an incomplete read of BambuStudio's
source.

### `resolve_global_tray_id`

```rust
fn resolve_global_tray_id(ams_id: u8, tray_id: u8) -> Option<u8>
```

Computes the unique global channel identifier for a given expansion unit and local tray.

Returns `None` if `ams_id` falls outside all valid ranges (standard 0–3, the
A2L-attached AMS Lite's normalized 6, the AMS 3H's 32, the AMS 3P's 33, AMS-HT 128–135,
external 254–255) or if `tray_id` is past the unit's slots (`>= 4` on a four-slot path, `>= 9`
on the AMS 3H, `>= 7` on the AMS 3P).

The physical mapping aligns as:
* **Standard AMS Slots**: Sized in blocks of 4 per expansion unit: `(ams_id * 4) + tray_id`.
* **AMS Lite on an A2L**: the normalized id 6 through the same formula, giving global ids
  24–27. Its raw wire id 16 is rejected here — run it through [`normalize_ams_unit_id`](../index.md#normalize-ams-unit-id)
  first (`.claude/rules/ams-lite-on-a2l-unit-id.md`).
* **AMS 3H** (unit 32): nine slots, global ids `28 + tray_id`, i.e. 28–36. BambuStudio keys
  this on the unit type; this keys on the id.
* **AMS 3P** (unit 33): seven slots, global ids `37 + tray_id`, i.e. 37–43 (BambuStudio's
  `ZMULTI_B` branch of `DevAms::GetTrayId`).
* **AMS-HT Units**: Single-slot systems where the channel ID equals the bus `ams_id` directly.
* **Virtual Spools**: Channels mapped to the external spool holder (ID 254 or 255).

AMS-HT is single-slot, so its only valid `tray_id` is `0`; a non-zero one is rejected
rather than silently ignored. Without that check this function and its sibling
[`evaluate_spool_presence`](#evaluate-spool-presence) disagreed on the same `(ams_id, tray_id)` pair — an
AMS-HT id paired with a bad `tray_id` (from a mis-decoded `tray_now`, say) got a
silently-accepted `Some(ams_id)` here but `None` there, masking the caller bug the
sibling catches. [`normalize_ams_unit_id`](../index.md#normalize-ams-unit-id)'s doc comment requires the two to agree.

### `resolve_global_tray_id_for`

```rust
fn resolve_global_tray_id_for(quirks: &crate::quirks::ModelQuirks, ams_id: u8, tray_id: u8) -> Option<u8>
```

**Types:** [`ModelQuirks`](../../quirks/index.md#modelquirks)

Resolves a global tray id as [`resolve_global_tray_id`](#resolve-global-tray-id) does, but accepts the external inputs `quirks` reports.

On the H3C `247..=253` are external inputs too, and resolve to the id itself as `254`/`255`
do. Every other address resolves exactly as in the model-free function.

### `resolve_printing_global_id`

```rust
fn resolve_printing_global_id(tray_now: u8, active_extruder: Option<u8>, ams_extruder_map: &[u8]) -> Option<u8>
```

Resolves the currently printing tray's global ID via `tray_now` + an `ams_extruder_map`
inversion, accounting for IDEX map translations.

**Multi-AMS Local Index Resolution [REF-AMS-DECODE]:**
Multi-extruder platforms (such as the H2D series) emit local slot indexes (0 to 3) inside
their `tray_now` telemetry parameter. To resolve this back to a global index, the client must
inspect the active extruder carriage and correlate it against the `ams_extruder_map` matrix.

This is the *fallback* path — prefer
[`crate::client::PrinterClient::printing_tray_global_id`](../../client/index.md#printerclient), which decodes
`ExtruderInfo::current_ams_slot()` (`snow`) directly and needs no `ams_extruder_map` at all.
This function remains unwired in the crate's own client code: `ams_extruder_map`'s
construction from real wire data is itself an unresolved, unconfirmed design question
(no field in this crate's telemetry types currently sources it), and the map can be
genuinely ambiguous (N AMS units per extruder) in ways a flat `&[u8]` array can't express —
a caller with its own confirmed `ams_extruder_map` source may still use this directly.

Map entries may be wire ids: each is passed through [`normalize_ams_unit_id`](../index.md#normalize-ams-unit-id), so an
A2L-attached AMS Lite resolves under either its physical 16 or its normalized 6 (#344).

### `slot_label`

```rust
fn slot_label(ams_id: u8, slot_id: u8, extruder_count: u8) -> Option<String>
```

BambuStudio's short label for a slot or external spool, such as `"A1"`, `"HT-A"` or `"Ext-R"`.

Transcribed from BambuStudio's `GUI_App::transition_tridid` (`src/slic3r/GUI/GUI_App.cpp`),
applied to the global tray id [`resolve_global_tray_id`](#resolve-global-tray-id) returns:

- a standard unit's slot is the unit's letter (`A` for id 0) and the 1-based slot, `A1`…`D4`
- an A2L's AMS Lite is `Q1`…`Q4`; `ams_id` may be its physical 16 or its normalized 6
- an AMS-HT is `HT-A`…`HT-H`, lettered from id 128
- an AMS 3H or AMS 3P slot has no label here: `None`
- an external spool is `Ext`, or `Ext-R` (255) and `Ext-L` (254) when `extruder_count` is 2

These are the labels BambuStudio's print, mapping and sync dialogs show, which pass this same
tray id. Its device page instead passes `ams_id * 4 + slot` for every unit, which labels an
AMS-HT plain `A` and collides with standard unit 0; that route is deliberately not
reproduced. For a unit's own name see `crate::types::AmsUnit::display_name`.

`extruder_count` is the printer's, as
`ExtruderCollection::extruder_count`
reports it. `None` when `(ams_id, slot_id)` addresses no slot, as for
[`resolve_global_tray_id`](#resolve-global-tray-id).

