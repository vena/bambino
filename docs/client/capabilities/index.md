*[bambino](../../index.md) / [client](../index.md) / [capabilities](index.md)*

---

# Module `capabilities`

# Client-Scoped Capabilities

[`Capabilities`](#capabilities) answers "can this printer do X" with the client's own cached telemetry
already supplied.

A [`ModelQuirks`](../../quirks/index.md#modelquirks) method that depends on what the machine
reported takes a [`QuirkContext`](../../quirks/context/index.md#quirkcontext). That is what keeps a single answer to each question — a
caller cannot get a stale reading by forgetting to compose the report, because the context is
required. The cost is that every such call needs a context built and threaded in, and the
obvious call (`client.quirks().foo(..)`) makes the caller assemble it.

This view removes that cost: it holds the model's quirks alongside a context built from the
client's cache, so `client.telemetry().capabilities().supports_ams_remote_drying()` takes no arguments
and cannot be given the wrong ones.

**Only context-taking quirks are forwarded here.** Everything a model answers on its own —
build volume, fan layout, camera protocol — stays on
[`PrinterClient::quirks()`](../index.md#printerclient), where no telemetry could change
the answer and a bare `&'static ModelQuirks` is the honest shape. The one exception is
[`external_storage_support`](#capabilities), which takes no context
and is here as the pair of `internal_storage_support`, which does.

The context is a snapshot taken when the view is created. It reflects what the client had
cached at that moment, so a `Capabilities` held across a
[`poll_telemetry()`](../index.md#printerclient) goes stale — build a fresh one per
question rather than storing it.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`Capabilities`](#capabilities) | struct | Capability answers for one printer, with its cached telemetry already supplied. |

## Types

### `Capabilities<'a>`

```rust
struct Capabilities<'a> {
    // [REDACTED: Private Fields]
}
```

Capability answers for one printer, with its cached telemetry already supplied.

Created by `Telemetry::capabilities()`. See the
[module docs](self) for what is and isn't forwarded here.

#### Implementations

- <span id="capabilities-context"></span>`fn context(&self) -> &QuirkContext<'a>` — [`QuirkContext`](../../quirks/context/index.md#quirkcontext)

  The context these answers are resolved against.

  Useful for asking the same question of a different model, or for seeing which inputs were
  actually available — an answer resolved with `firmware: None` rests on a model rule
  rather than on anything the printer said.

- <span id="capabilities-quirks"></span>`fn quirks(&self) -> &'static ModelQuirks` — [`ModelQuirks`](../../quirks/index.md#modelquirks)

  The underlying model quirks, for the capabilities that take no context.

- <span id="capabilities-supports-ams-remote-drying"></span>`fn supports_ams_remote_drying(&self) -> bool`

  Whether this printer honors `ams_filament_drying` sent over MQTT.

  Resolves the printer's reported `fun2` bit 5 against the model's own rules — never
  supported on A1/A1 Mini, P1P/P1S and X1/X1C, firmware-gated on
  H2D/H2D Pro/H2S/H2C/H3C/P2S/P3C/X2D,
  always on A2L, assumed allowed elsewhere. See
  [`ModelQuirks::ams_remote_drying_support`](../../quirks/index.md#modelquirks)
  for the sourcing.

  **Gate UI on this rather than on a model check.** It is the same value
  `DryingCycle::send` tests, so a control offered on the
  strength of it will not then be refused.

  On a firmware-gated model an unread version does **not** deny the capability — it falls
  back to the model's answer, and only a version actually read and found older refuses.
  [`connect_mqtt()`](../index.md#printerclient) and
  [`connect_all()`](../index.md#printerclient) fetch the version for you, so a
  normally-connected client has it; a caller relying on lazy connection gets the
  model-rule answer instead.

- <span id="capabilities-ams-remote-drying-support"></span>`fn ams_remote_drying_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Remote-drying support with its provenance attached.

  The same answer as [`supports_ams_remote_drying`](#capabilities), plus
  whether it came from the printer ([`Support::Reported`](../../quirks/index.md#support)), from its firmware version or a
  model rule ([`Support::Inferred`](../../quirks/index.md#support)), or is the default because nothing was known yet
  ([`Support::Assumed`](../../quirks/index.md#support)). Use it to tell "this printer can't" from "ask again once
  connected".

- <span id="capabilities-supports-ams-drying-while-printing"></span>`fn supports_ams_drying_while_printing(&self) -> bool`

  Whether an AMS drying cycle can run while a print is in progress.

  Strictly narrower than [`supports_ams_remote_drying`](#capabilities),
  and defaults to `false` when the firmware version is unknown — except on X2D and A2L,
  whose earliest firmware already has the feature, so they report `true` before
  `get_version()` completes. See
  [`ModelQuirks::ams_drying_while_printing_support`](../../quirks/index.md#modelquirks) for the sourcing.

- <span id="capabilities-ams-drying-while-printing-support"></span>`fn ams_drying_while_printing_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Drying-while-printing support with its provenance attached.

  The same answer as
  [`supports_ams_drying_while_printing`](#capabilities).

- <span id="capabilities-file-tunnel-support"></span>`fn file_tunnel_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Port-6000 file tunnel support — see [`ModelQuirks::file_tunnel_support`](../../quirks/index.md#modelquirks).

  Gate [`PrinterClient::file_tunnel`](../index.md#printerclient) and anything
  built on it on this; an `Assumed(true)` printer may still fail the handshake, which is the
  signal to use FTPS instead.

- <span id="capabilities-light-support"></span>`fn light_support(&self, node: LedNode) -> Support` — [`LedNode`](../../types/control/index.md#lednode), [`Support`](../../quirks/index.md#support)

  Whether the printer has the light `node` — see [`ModelQuirks::light_support`](../../quirks/index.md#modelquirks).

  `Assumed(true)` until a full status report has listed the printer's lights.

- <span id="capabilities-prompt-sound-support"></span>`fn prompt_sound_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Prompt sound support — see [`ModelQuirks::prompt_sound_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-auto-recovery-support"></span>`fn auto_recovery_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Step-loss auto-recovery support — see [`ModelQuirks::auto_recovery_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-filament-backup-support"></span>`fn filament_backup_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  AMS Filament Backup support — see [`ModelQuirks::filament_backup_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-filament-tangle-detect-support"></span>`fn filament_tangle_detect_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Filament tangle detection support — see [`ModelQuirks::filament_tangle_detect_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-nozzle-blob-detect-support"></span>`fn nozzle_blob_detect_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  On/off nozzle blob detection support — see [`ModelQuirks::nozzle_blob_detect_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-smart-nozzle-blob-detect-support"></span>`fn smart_nozzle_blob_detect_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Smart nozzle blob detection support — see [`ModelQuirks::smart_nozzle_blob_detect_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-air-print-detect-support"></span>`fn air_print_detect_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Non-visual air-printing detection support — see [`ModelQuirks::air_print_detect_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-air-purification-support"></span>`fn air_purification_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  End-of-print air purification support — see [`ModelQuirks::air_purification_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-door-open-check-support"></span>`fn door_open_check_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Door-open check support — see [`ModelQuirks::door_open_check_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-door-open-check-slow-down-support"></span>`fn door_open_check_slow_down_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Door-open check slow-down mode support — see [`ModelQuirks::door_open_check_slow_down_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-non-visual-air-print-detect-support"></span>`fn non_visual_air_print_detect_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Non-visual air-printing detection (`air_printing_detection`) support — see [`ModelQuirks::non_visual_air_print_detect_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-idle-heating-protection-support"></span>`fn idle_heating_protection_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Idle heating protection support — see [`ModelQuirks::idle_heating_protection_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-pa-calibration-support"></span>`fn pa_calibration_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Per-job flow dynamics (pressure advance) calibration support — see [`ModelQuirks::pa_calibration_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-pa-calibration-auto-support"></span>`fn pa_calibration_auto_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Auto mode for per-job flow dynamics calibration — see [`ModelQuirks::pa_calibration_auto_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-internal-storage-support"></span>`fn internal_storage_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Internal storage (`emmc`) — see [`ModelQuirks::internal_storage_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-external-storage-support"></span>`fn external_storage_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  External storage — see [`ModelQuirks::external_storage_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-internal-model-read-support"></span>`fn internal_model_read_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  File-tunnel reads of internal-storage models — see [`ModelQuirks::internal_model_read_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-pa-mode-support"></span>`fn pa_mode_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Per-job PA profile mode support — see [`ModelQuirks::pa_mode_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-k-profile-selection-support"></span>`fn k_profile_selection_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Stored PA (K-value) profile selection for a loaded filament — see [`ModelQuirks::k_profile_selection_support`](../../quirks/index.md#modelquirks).

- <span id="capabilities-refill-info-support"></span>`fn refill_info_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Whether the printer reports its AMS refill groups as `print.RefillInfo`, with its provenance.

  Reported by `fun2` bit 25 only, BambuStudio's switch to `RefillVersion::RefillInfo`
  (`DeviceManager.cpp`, `parse_new_info`). No model rule exists, so nothing reported means
  `Assumed(false)`, always the case on P1 and A1, which send no `fun2`. Single-source.

- <span id="capabilities-refill-manual-edit-support"></span>`fn refill_manual_edit_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Whether the refill groups may be read through the `refill` command and edited, with its provenance.

  Reported by `fun2` bits 25 and 26 together: BambuStudio's `IsSupportManualEdit` is
  `RefillInfo` version (bit 25) and the manual-edit bit (26), and every `refill` command it
  sends, queries included, sits behind it. Nothing reported means `Assumed(false)`.
  This is what gates [`PrinterClient::refill_query`](../index.md#printerclient)
  and the other `refill_*` methods.

- <span id="capabilities-manual-multi-color-support"></span>`fn manual_multi_color_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Whether the printer takes a slot's colour from `ams_filament_setting`'s `cols`/`ctype`, with its provenance.

  Reported by `fun2` bit 23 only (BambuStudio `is_support_filament_manual_multi_color`,
  bambuddy `manual_multi_color`). Such a printer keeps the slot's old colour when it gets
  `tray_color` alone, so
  [`PrinterClient::set_tray_filament`](../index.md#printerclient) adds
  the two fields when this is supported. Nothing reported means `Assumed(false)`.

- <span id="capabilities-timelapse-memory-support"></span>`fn timelapse_memory_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Whether the printer supports what BambuStudio calls timelapse memory, with its provenance.

  Reported by `fun2` bit 36, else by `flag3` bit 20: BambuStudio reads both into
  `is_support_timelapse_memory`, `fun2` last (`DeviceManager.cpp`). Its send dialog forces
  timelapse off on a bed-slinger (A1, A1 mini, A2L) without this. Nothing reported means
  `Assumed(false)`. Informational: `start_print` sends
  [`PrintJobConfig::timelapse`](../../mqtt/commands/index.md) as given.

- <span id="capabilities-filament-setting-while-printing-support"></span>`fn filament_setting_while_printing_support(&self) -> Support` — [`Support`](../../quirks/index.md#support)

  Whether filament settings can be edited while a print runs, with its provenance.

  Reported by `flag3` bit 3 only, BambuStudio's `is_support_filament_setting_inprinting`
  (`DeviceManager.cpp`). Without it, its material dialog is disabled for every slot, external
  spools included, while a print runs or is paused. No `flag3` reported means
  `Assumed(false)`, BambuStudio's default. Single-source.

  Informational: it doesn't predict the printer's answer for a given slot, and
  [`PrinterClient::set_tray_filament`](../index.md#printerclient)
  doesn't check it. The slot feeding the running print can still refuse a setting when this
  is supported, and `Assumed(false)` doesn't show that a setting would be refused. See
  `reference/05_materials_ams.md` ("When `ams_filament_setting` Is Refused").

- <span id="capabilities-xcam-module-support"></span>`fn xcam_module_support(&self, module: XcamModule) -> Support` — [`XcamModule`](../../types/control/index.md#xcammodule), [`Support`](../../quirks/index.md#support)

  Camera detector support — see [`ModelQuirks::xcam_module_support`](../../quirks/index.md#modelquirks).

#### Trait Implementations

##### `impl Clone for Capabilities<'a>`

- <span id="capabilities-clone"></span>`fn clone(&self) -> Capabilities<'a>` — [`Capabilities`](#capabilities)

##### `impl Copy for Capabilities<'a>`

##### `impl Debug for Capabilities<'_>`

- <span id="capabilities-debug-fmt"></span>`fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result`

