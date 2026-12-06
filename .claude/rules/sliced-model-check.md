---
paths:
  - "src/client/files.rs"
  - "src/client/print.rs"
  - "src/ftps/project.rs"
  - "src/ftps/project/**"
  - "src/mqtt/commands/print_job.rs"
  - "src/quirks/**"
  - "src/bin/bambino-cli/storage.rs"
---

A sliced `.3mf` for another printer model must not reach a printer: its start G-code is written for that model, and an A1 file started on a P1S commanded X -48.2 with soft endstops off and the printer made loud grinding noises; the carriage hitting the frame is inferred (#657, `reference/03_mqtt_telemetry.md`, "Sliced-for-model guard"). The P1S firmware accepted and ran the file.

**One acceptance rule, in the quirks engine.** `ModelQuirks::accepts_sliced_for(printer_model_id)` is the only place that decides; never match on `PrinterModel` or compare ids elsewhere. A row's `sliced_for` holds its own BambuStudio printer type ids plus the `compatible_machine` list from `resources/printers/<id>.json` (`00.00.00.00`). A new model's row gets both, and the `UNKNOWN` row accepts nothing.

**The check runs in three places, all through `accepts_sliced_for`:** `upload_file` and `start_print` share `refuse_unaccepted_model` (`src/client/print.rs`), and the CLI builds its own refusal. `upload_file` (before any transfer; `ModelCheck::Skip` overrides), `start_print` (`PrintJobConfig::sliced_for`; `model_unchecked()` overrides), and the CLI's `files ... map --print` (`--allow-other-model` sets both overrides). A file with no `printer_model_id` is refused like a mismatch.

**This is BambuStudio's blocking rule**, not a warning: `SelectMachineDialog::is_blocking_printing` blocks a send whose file model differs from the printer's and isn't in its compatible list, for a fresh slice and for an on-printer file (whose `printer_model_id` Studio fetches through the file tunnel). bambino refuses where Studio blocks.

**`SlicedFor::NotSupplied` (the default) is looked up on the printer**, in `start_print`'s `sliced_for_from_printer`: through the file tunnel as Studio does, and on a printer whose `file_tunnel_support` isn't supported (P1/A1) over FTPS (owner decision 2026-12-06, #717). Any failure of either lookup is refused (`Error::ModelMismatch` naming the cause and both ways forward, `PrintJobConfig::sliced_for` and `model_unchecked()`); nothing is published; supplying `sliced_for` skips the read.

**The FTPS lookup streams the whole file once and never holds it.** FTPS has no `REST` and the member is near the end, so `read_slice_info_over_ftps` (`src/client/files.rs`) runs `FtpsClient::download_file_each_with` with an `MqttService` hook (`.claude/rules/transfer-keepalive.md`) into `SliceInfoStream` (`src/ftps/project/slice_info/stream.rs`): ZIP local headers parsed as bytes pass, every other member skipped, `slice_info.config` inflated with `miniz_oxide`'s non-wrapping core into a `CappedVec` (grows to the member's real size, capped at `SLICE_INFO_MAX_BYTES`). Memory is the 4 KiB read buffer plus a fixed parser state, the inflater and the member. The cost is a read of the file up to the member (nearly all of it for a file that is mostly G-code), not one request: that is why a caller that knows the id should supply it. Once the member is complete the sink returns a sentinel error, which `download_file_each_with` turns into the RST stop (#629) and the session ends; `is_complete()` maps the sentinel back to success. Don't add a second ZIP parser: skipping a bit-3 entry uses the descriptor test `walk_front` uses (compressed size equals the bytes passed, a ZIP header follows). The path is `/` + `job_filename` (the card root the start command's `ftp://<name>` names); internal storage isn't on FTPS and is refused. `PrinterClient::read_slice_info(file, buf)` is the same stream into a caller's buffer, or the tunnel's `SUB_FILE` for a tunnel file. The timing on a printer is unverified (#717).

**The tunnel lookup** lists `FileKind::Model` (no storage label for `JobFileLocation::Card`, `emmc` for `InternalStorage`, `reference/08_file_service.md` `REQUEST_MEDIA_ABILITY`), matches `job_filename`'s final component against `name` (several matches are refused), then `read_file_member` (`SUB_FILE` sends no `zip`, so the reply is the raw member, `reference/08_file_service.md` `SUB_FILE`) of `Metadata/slice_info.config`, parsed by `parse_sliced_for`. **Unverified on hardware (#637).** The tunnel's other `PrinterClient` uses (routed listing, download, delete, thumbnails, plate images, `job_file`, and `upload_file(Internal)`, #636) live in `src/client/files.rs`; they share the `emmc` label constant (`INTERNAL_STORAGE_LABEL`) with this lookup, and `upload_file` runs its `ModelCheck` before choosing a route.

The id comes from the plate's `printer_model_id` metadata (`read_sliced_for`); two plates that disagree are `ProtocolViolation`, an unsliced project is `InvalidArgument`. `PrinterFile::sliced_for` is `None` from a listing.
