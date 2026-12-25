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

**The check runs in four places, all through `accepts_sliced_for`:** `upload_file` and `start_print` share `refuse_unaccepted_model` (`src/client/print.rs`), and the CLI builds its own refusal. `upload_file` (before any transfer; `ModelCheck::Skip` overrides), `start_print` (`PrintJobConfig::sliced_for`; `model_unchecked()` overrides), and the CLI's `files ... map --print` (`--allow-other-model` sets both overrides) and `files ... tunnel-upload` (no override; `FileTunnel::upload` itself doesn't check). A file with no `printer_model_id` is refused like a mismatch.

**This is BambuStudio's blocking rule**, not a warning: `SelectMachineDialog::is_blocking_printing` blocks a send whose file model differs from the printer's and isn't in its compatible list, for a fresh slice and for an on-printer file (whose `printer_model_id` Studio fetches through the file tunnel). bambino refuses where Studio blocks.

**`SlicedFor::NotSupplied` (the default) is looked up on the printer**, in `start_print`'s `sliced_for_from_printer`: through the file tunnel as Studio does, and on a printer whose `file_tunnel_support` isn't supported (P1/A1) over FTPS (owner decision 2026-12-06, #717). Any failure of either lookup is refused (`Error::ModelMismatch` naming the cause and both ways forward, `PrintJobConfig::sliced_for` and `model_unchecked()`); nothing is published; supplying `sliced_for` skips the read.

**Over FTPS the model comes from the front of the file when it can** (#770). `project_settings.config`'s `printer_model` (`"Bambu Lab P1S"`) is the name `slice_info.config`'s `printer_model_id` is derived from during the same export. Each row's `slicer_models` maps the name to its id, and that id still goes through `accepts_sliced_for`. A name no row carries is never refused: the read goes on to `slice_info.config`, so drift costs time, never the check. A new model's row gets its slicer name with its `sliced_for`.

**The FTPS read never holds the file.** `read_project_over_ftps` streams it into `ProjectStream` (`src/ftps/project/slice_info/stream.rs`) and stops the transfer with the RST (#629) once the wanted parts are settled, which ends the session; reaching `slice_info.config` costs about a whole download, which is why a caller that knows the id should supply it. Don't add a second ZIP parser. The path is `/` + `job_filename` (a `for_file` `/cache/x.3mf` row reads `/cache/x.3mf`, #765); internal storage and a tunnel-listed `DevicePath` aren't on FTPS and are refused. The timing on a printer is unverified (#717, #724).

**The tunnel lookup** lists `FileKind::Model` (no storage label for `JobFileLocation::Card`, `emmc` for `InternalStorage`, `reference/08_file_service.md` `REQUEST_MEDIA_ABILITY`), matches `job_filename`'s final component against `name` (several matches are refused); a `PrintJobConfig::for_file` config (`JobFileLocation::DevicePath(storage)`, `job_filename` the listed absolute path, label from the storage) instead matches the listing's `path` exactly, so same-named files in different folders can't be confused (`find_listed_model`), then reads `Metadata/slice_info.config` through `project_over_tunnel` (`read_file_member`: `SUB_FILE` sends no `zip`, so the reply is the raw member, `reference/08_file_service.md` `SUB_FILE`), parsed by `ProjectRead::sliced_for` (`parse_sliced_for`). **Unverified on hardware (#637).** The tunnel's other `PrinterClient` uses (`tunnel_list_files`, download, delete, thumbnails, plate images, `job_file`, and `upload_file(Internal)`, #636) live in `src/client/files.rs`; they share the `emmc` label constant (`INTERNAL_STORAGE_LABEL`) with this lookup, and `upload_file` runs its `ModelCheck` before choosing a route.

The id comes from the plate's `printer_model_id` metadata (`ProjectRead::sliced_for`, from `PrinterClient::read_project` or the local `ftps::project::read_project`, which `upload_file`'s check uses); two plates that disagree are `InvalidProjectFile`, an unsliced project (no `slice_info.config`, or one listing no plate) is `Error::NotSliced` from every reader (#769). `start_print`'s own lookup still folds it, like every lookup failure, into its `ModelMismatch`. `PrinterFile::sliced_for` is `None` from a listing.
